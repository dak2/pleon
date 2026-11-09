use rustc_hash::FxHashMap;
use smallvec::smallvec;

use super::{
    Args, BitOp, Block, BlockId, CmpOp, Dominators, FuncId, Function, Graph, Inst, RuntimeFn,
    SiteId, Value,
};
use crate::types::Repr;

#[derive(PartialEq)]
enum Op {
    Add,
    Mul,
}

// Not speculated: a function whose loop grows an Integer (`q = q * k`,
// `c = a + b` over two loop-carried values) would leave the raw path for good
// and spend the rest of the loop in unoptimized code.
fn grows(f: &Function, dom: &Dominators) -> bool {
    let defs: FxHashMap<Value, &Inst> = (f.blocks.iter())
        .flat_map(|b| &b.insts)
        .filter_map(|i| Some((i.dst()?, i)))
        .collect();
    let tagged_of = |w: Value| match defs.get(&w) {
        Some(&&Inst::Retag { val, .. }) => Some(val),
        _ => None,
    };
    let even_of = |e: Value| match defs.get(&e) {
        Some(&&Inst::IBit {
            op: BitOp::Xor, a, ..
        }) => tagged_of(a),
        _ => None,
    };
    let op_of = |r: Value| -> Option<(Op, Value, Value)> {
        match *defs.get(&r)? {
            &Inst::IAddOvf { a, b, .. } | &Inst::IAddNsw { a, b, .. } => {
                Some((Op::Add, tagged_of(a)?, even_of(b)?))
            }
            &Inst::IBit {
                op: BitOp::Or, a, ..
            } => match *defs.get(&a)? {
                &Inst::IMulOvf { a: half, b, .. } | &Inst::IMulNsw { a: half, b, .. } => {
                    let x = match *defs.get(&half)? {
                        &Inst::IShift { a, .. } => tagged_of(a)?,
                        _ => return None,
                    };
                    Some((Op::Mul, x, even_of(b)?))
                }
                _ => None,
            },
            _ => None,
        }
    };
    let mut joined: FxHashMap<Value, Vec<Value>> = FxHashMap::default();
    for b in &f.blocks {
        for inst in &b.insts {
            for (t, args) in inst.successors() {
                let params = &f.blocks[t.0 as usize].params;
                for (&p, &a) in params.iter().zip(args) {
                    joined.entry(p).or_default().push(a);
                }
            }
        }
    }
    let from_word = |a: Value| match defs.get(&a) {
        Some(&&Inst::Retag { val, .. }) if f.repr(a) == Repr::Tagged => op_of(val),
        _ => None,
    };
    let int_op = |v: Value| {
        from_word(v).or_else(|| (joined.get(&v).into_iter().flatten()).find_map(|&a| from_word(a)))
    };
    for (i, b) in f.blocks.iter().enumerate() {
        for inst in &b.insts {
            for (h, args) in inst.successors() {
                if !dom.dominates(h.0, i as u32) {
                    continue;
                }
                let params = &f.blocks[h.0 as usize].params;
                for (&p, &a) in params.iter().zip(args) {
                    if f.repr(p) != Repr::Tagged {
                        continue;
                    }
                    match int_op(a) {
                        Some((Op::Mul, x, y)) if x == p || y == p => return true,
                        Some((Op::Add, x, y)) if params.contains(&x) && params.contains(&y) => {
                            return true;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    false
}

// Not every function: a method without a loop-carried Integer gains only
// once LLVM inlines it into a loop, where handing over `self` would make the
// caller's object escape. Top-level code is never inlined, so any loop counts.
fn worth_it(f: &Function, dom: &Dominators) -> bool {
    let unit = f.name.starts_with("_PLEONunit$");
    f.blocks.iter().enumerate().any(|(i, b)| {
        (b.insts.iter().flat_map(|inst| inst.successors())).any(|(h, _)| {
            dom.dominates(h.0, i as u32)
                && (unit
                    || (f.blocks[h.0 as usize].params.iter())
                        .any(|&p| f.repr(p) == Repr::Tagged && !f.fixnums.contains(&p)))
        })
    })
}

fn dummy(f: &mut Function, block: usize, repr: Repr) -> Value {
    let dst = f.new_value(repr);
    f.blocks[block].insts.push(match repr {
        Repr::I64 => Inst::ConstInt { dst, val: 0 },
        Repr::I8 => Inst::ConstBool { dst, val: false },
        Repr::F64 => Inst::ConstFloat { dst, val: 0.0 },
        _ => Inst::ConstNil { dst },
    });
    dst
}

// Not the fast paths too: `f$cont` runs only after an Integer left the
// fixnum range, and its unoptimized fast paths would double its size.
fn slow_only(f: &Function) -> Function {
    let blocks = (f.blocks.iter())
        .map(|b| Block {
            params: b.params.clone(),
            insts: (b.insts.iter())
                .map(|i| match i {
                    Inst::Branch { then_, else_, .. }
                        if f.int_slow.contains(&else_.0)
                            && !f.int_slow.contains(&then_.0)
                            && else_.1.is_empty() =>
                    {
                        Inst::Jump {
                            target: else_.0,
                            args: Args::new(),
                        }
                    }
                    i => i.clone(),
                })
                .collect(),
        })
        .collect();
    Function {
        name: f.name.clone(),
        blocks,
        value_reprs: f.value_reprs.clone(),
        ret: f.ret,
        sites: f.sites.clone(),
        rescue: f.rescue,
        cold: f.cold.clone(),
        quiet_callees: f.quiet_callees.clone(),
        int_slow: f.int_slow.clone(),
        ..Function::default()
    }
}

fn live_blocks(f: &Function) -> Vec<bool> {
    let mut reach = vec![false; f.blocks.len()];
    f.reverse_postorder()
        .into_iter()
        .for_each(|b| reach[b as usize] = true);
    reach
}

fn plain(r: Repr) -> bool {
    matches!(
        r,
        Repr::I64 | Repr::I8 | Repr::F64 | Repr::Ptr | Repr::Tagged
    )
}

// Not a call per slow block: one shared call site keeps a small function
// cheap enough for LLVM to inline (eval_a in spectral_norm).
fn handoff(f: &mut Function, func: FuncId, ins: &[Value]) -> BlockId {
    let block = f.new_block();
    let kv = f.new_value(Repr::I64);
    let mut args: Args = smallvec![kv];
    for &v in ins {
        args.push(f.new_value(f.repr(v)));
    }
    let dst = f.ret.map(|r| f.new_value(r));
    let b = &mut f.blocks[block.0 as usize];
    b.params = args.clone();
    b.insts.extend([
        Inst::SetSite { site: SiteId::NONE },
        Inst::CallStatic { dst, func, args },
        Inst::Return { value: dst },
    ]);
    f.cold.insert(block);
    block
}

fn transfer(
    f: &mut Function,
    s: usize,
    k: usize,
    hand: BlockId,
    ins: &[Value],
    live: &super::ValueSet,
) {
    f.blocks[s] = Block::default();
    let kv = f.new_value(Repr::I64);
    f.blocks[s].insts.push(Inst::ConstInt {
        dst: kv,
        val: k as i64,
    });
    let mut args: Args = smallvec![kv];
    for &v in ins {
        let a = match live.contains(v.0) {
            true => v,
            false => dummy(f, s, f.repr(v)),
        };
        args.push(a);
    }
    f.blocks[s].insts.push(Inst::Jump { target: hand, args });
}

// Not the guards in the body: a recursive call whose args are proven fixnums
// would test them again on every call. The body becomes `_PLEONfix$f`, which
// assumes them; `f` keeps the ABI, tests them and calls it, or `f$cont` at
// its entry when one is a Bignum.
fn specialize(funcs: &mut Vec<Function>, fi: usize, entry: &[Value], guards: &[Value]) {
    let mut body = std::mem::take(&mut funcs[fi]);
    for &v in guards.iter().filter(|v| !entry.contains(v)) {
        guard(&mut body, v);
    }
    let live_b = live_blocks(&body);
    let mut slow: Vec<u32> = (body.int_slow.iter())
        .map(|b| b.0)
        .filter(|&b| live_b[b as usize] && body.blocks[b as usize].params.is_empty())
        .collect();
    slow.sort_unstable();
    let (g, live, mut ins) = hand_over(&body, &slow);
    ins.extend(body.params().iter().copied());
    ins.sort_unstable_by_key(|v| v.0);
    ins.dedup();
    let mut entries = vec![0];
    entries.extend(&slow);
    let cont = match ins.iter().all(|&v| plain(body.repr(v))) {
        true => continuation(&g, &entries, &live, &ins),
        false => None,
    };
    let Some(cont) = cont else {
        funcs[fi] = body;
        return;
    };
    let (fix, cont_id) = (FuncId(funcs.len() as u32), FuncId(funcs.len() as u32 + 1));
    let hand = handoff(&mut body, cont_id, &ins);
    for (k, &s) in slow.iter().enumerate() {
        transfer(&mut body, s as usize, k + 1, hand, &ins, &live[s as usize]);
    }
    let name = body.name.clone();
    body.name = format!("_PLEONfix${}", name.trim_start_matches("_PLEON"));
    body.assume_fixnum = entry.to_vec();
    body.eliminate_checks();
    let params = body.params().to_vec();
    let at: Vec<usize> = (params.iter().enumerate())
        .filter(|(_, p)| entry.contains(p))
        .map(|(i, _)| i)
        .collect();
    for inst in body.blocks.iter_mut().flat_map(|b| &mut b.insts) {
        if let Inst::CallStatic { func, args, .. } = inst
            && func.0 as usize == fi
            && at
                .iter()
                .all(|&i| args.get(i).is_some_and(|a| body.fixnums.contains(a)))
        {
            *func = fix;
        }
    }

    let mut w = Function::new(name);
    w.ret = body.ret;
    w.rescue = body.rescue;
    w.quiet_callees = body.quiet_callees.clone();
    let wp: Vec<Value> = params.iter().map(|&p| w.param(body.repr(p))).collect();
    let fail = w.new_block();
    let mut cur = 0usize;
    for &i in &at {
        let next = w.new_block();
        let word = w.new_value(Repr::I64);
        let one = w.new_value(Repr::I64);
        let low = w.new_value(Repr::I64);
        let zero = w.new_value(Repr::I64);
        let ok = w.new_value(Repr::I8);
        w.blocks[cur].insts.extend([
            Inst::Retag {
                dst: word,
                val: wp[i],
            },
            Inst::ConstInt { dst: one, val: 1 },
            Inst::IBit {
                dst: low,
                op: BitOp::And,
                a: word,
                b: one,
            },
            Inst::ConstInt { dst: zero, val: 0 },
            Inst::ICmp {
                dst: ok,
                op: CmpOp::Ne,
                a: low,
                b: zero,
            },
            Inst::Branch {
                cond: ok,
                then_: Box::new((next, Args::new())),
                else_: Box::new((fail, Args::new())),
            },
        ]);
        cur = next.0 as usize;
    }
    w.cold.insert(fail);
    let ret = |w: &mut Function, block: usize, func: FuncId, args: Args| {
        let dst = w.ret.map(|r| w.new_value(r));
        w.blocks[block].insts.extend([
            Inst::SetSite { site: SiteId::NONE },
            Inst::CallStatic { dst, func, args },
            Inst::Return { value: dst },
        ]);
    };
    ret(&mut w, cur, fix, wp.iter().copied().collect());
    let kv = w.new_value(Repr::I64);
    w.blocks[fail.0 as usize]
        .insts
        .push(Inst::ConstInt { dst: kv, val: 0 });
    let mut args: Args = smallvec![kv];
    for &v in &ins {
        let a = match params.iter().position(|&p| p == v) {
            Some(i) => wp[i],
            None => dummy(&mut w, fail.0 as usize, body.repr(v)),
        };
        args.push(a);
    }
    ret(&mut w, fail.0 as usize, cont_id, args);
    funcs[fi] = w;
    funcs.push(body);
    funcs.push(cont);
}

fn hand_over(f: &Function, slow: &[u32]) -> (Function, Vec<super::ValueSet>, Vec<Value>) {
    let g = slow_only(f);
    let live = g.live_ins();
    let mut ins: Vec<Value> = (slow.iter())
        .flat_map(|&s| live[s as usize].iter().map(Value))
        .collect();
    ins.sort_unstable_by_key(|v| v.0);
    ins.dedup();
    (g, live, ins)
}

// Not every Integer: a param or a recursive call's result tested once where
// it is defined stays a fixnum after, so it needs no root and no test per use.
// A result passed on as a tested param is tested where it is made, so it is
// not rooted across the calls that follow.
// A nil-tested value is left alone: it would leave for `f$cont` on every nil.
fn entry_guards(f: &Function, fi: usize) -> Vec<Value> {
    let defs: FxHashMap<Value, &Inst> = (f.blocks.iter())
        .flat_map(|b| &b.insts)
        .filter_map(|i| Some((i.dst()?, i)))
        .collect();
    let mut tested: Vec<Value> = (f.blocks.iter())
        .filter_map(|b| match b.insts.last() {
            Some(Inst::Branch { cond, .. }) => super::ranges::fixnum_test(&defs, *cond),
            _ => None,
        })
        .flatten()
        .filter(|&v| f.repr(v) == Repr::Tagged)
        .collect();
    tested.sort_unstable_by_key(|v| v.0);
    tested.dedup();
    let nil_tested = |v: Value| {
        (f.blocks.iter())
            .flat_map(|b| &b.insts)
            .any(|i| matches!(i, Inst::IsNil { val, .. } | Inst::Test { val, .. } if *val == v))
    };
    let from_entry = |v: Value| {
        f.params().contains(&v)
            || matches!(defs.get(&v), Some(&&Inst::CallStatic { func, .. }) if func.0 as usize == fi)
    };
    let mut out: Vec<Value> = (tested.into_iter())
        .filter(|&v| from_entry(v) && !nil_tested(v))
        .collect();
    let params = f.params();
    let guarded: Vec<usize> = (params.iter().enumerate())
        .filter(|(_, p)| out.contains(p))
        .map(|(i, _)| i)
        .collect();
    for inst in f.blocks.iter().flat_map(|b| &b.insts) {
        if let Inst::CallStatic { func, args, .. } = inst
            && func.0 as usize == fi
        {
            for &i in &guarded {
                if let Some(&a) = args.get(i)
                    && from_entry(a)
                    && !params.contains(&a)
                    && !out.contains(&a)
                    && !nil_tested(a)
                {
                    out.push(a);
                }
            }
        }
    }
    out
}

fn guard(f: &mut Function, v: Value) {
    let (b, split) = match f.params().contains(&v) {
        true => (0, 0),
        false => {
            let Some(at) = f.blocks.iter().enumerate().find_map(|(b, blk)| {
                let j = blk.insts.iter().position(|i| i.dst() == Some(v))?;
                Some((b, j + 1))
            }) else {
                return;
            };
            at
        }
    };
    let rest = f.blocks[b].insts.split_off(split);
    let (r, slow) = (f.new_block(), f.new_block());
    let word = f.new_value(Repr::I64);
    let one = f.new_value(Repr::I64);
    let low = f.new_value(Repr::I64);
    let zero = f.new_value(Repr::I64);
    let fix = f.new_value(Repr::I8);
    f.blocks[b].insts.extend([
        Inst::Retag { dst: word, val: v },
        Inst::ConstInt { dst: one, val: 1 },
        Inst::IBit {
            dst: low,
            op: BitOp::And,
            a: word,
            b: one,
        },
        Inst::ConstInt { dst: zero, val: 0 },
        Inst::ICmp {
            dst: fix,
            op: CmpOp::Ne,
            a: low,
            b: zero,
        },
        Inst::Branch {
            cond: fix,
            then_: Box::new((r, Args::new())),
            else_: Box::new((slow, Args::new())),
        },
    ]);
    f.blocks[slow.0 as usize].insts.push(Inst::Jump {
        target: r,
        args: Args::new(),
    });
    f.int_slow.insert(slow);
    f.cold.insert(slow);
    let (w, fixnum) = (f.new_value(Repr::I64), f.new_value(Repr::Tagged));
    let mut insts = vec![
        Inst::Retag { dst: w, val: v },
        Inst::Retag {
            dst: fixnum,
            val: w,
        },
    ];
    insts.extend(rest);
    f.blocks[r.0 as usize].insts = insts;
    for (i, blk) in f.blocks.iter_mut().enumerate() {
        let skip = match i {
            _ if i == b => blk.insts.len(),
            _ if i == r.0 as usize => 1,
            _ => 0,
        };
        for inst in blk.insts.iter_mut().skip(skip) {
            inst.for_each_use_mut(|u| {
                if *u == v {
                    *u = fixnum;
                }
            });
        }
    }
}

// Not one continuation per slow block: each would copy the rest of the function.
fn continuation(
    f: &Function,
    slow: &[u32],
    live: &[super::ValueSet],
    ins: &[Value],
) -> Option<Function> {
    let n = f.blocks.len();
    let mut reach = vec![false; n];
    let mut stack: Vec<u32> = slow.to_vec();
    while let Some(b) = stack.pop() {
        if std::mem::replace(&mut reach[b as usize], true) {
            continue;
        }
        for inst in &f.blocks[b as usize].insts {
            stack.extend(inst.successors().map(|(t, _)| t.0));
        }
    }
    let mut c = Function::new(format!(
        "_PLEONcont${}",
        f.name.trim_start_matches("_PLEON")
    ));
    c.ret = f.ret;
    c.sites = f.sites.clone();
    c.rescue = f.rescue;
    c.cont = true;
    c.quiet_callees = f.quiet_callees.clone();
    let id = c.new_value(Repr::I64);
    c.blocks[0].params.push(id);
    let mut entry_env: FxHashMap<Value, Value> = FxHashMap::default();
    for &v in ins {
        let p = c.new_value(f.repr(v));
        c.blocks[0].params.push(p);
        entry_env.insert(v, p);
    }
    let mut preds: Vec<Vec<u32>> = vec![Vec::new(); n];
    for b in (0..n).filter(|&b| reach[b]) {
        for inst in &f.blocks[b].insts {
            for (t, _) in inst.successors() {
                preds[t.0 as usize].push(b as u32);
            }
        }
    }
    // Not params on every block: a block with one predecessor sees its values
    // directly, and live-ins as params on all of them would bloat `f$cont`.
    let inherit = |b: usize| preds[b].len() == 1 && !slow.contains(&(b as u32));
    let mut map = vec![BlockId(u32::MAX); n];
    let mut outer: Vec<Vec<Value>> = vec![Vec::new(); n];
    for b in 0..n {
        if reach[b] {
            map[b] = c.new_block();
            if !inherit(b) {
                outer[b] = live[b].iter().map(Value).collect();
            }
        }
    }
    let mut envs: Vec<Option<FxHashMap<Value, Value>>> = vec![None; n];
    let mut order = Vec::with_capacity(n);
    let mut seen = vec![false; n];
    for &s in slow {
        if std::mem::replace(&mut seen[s as usize], true) {
            continue;
        }
        let mut stack = vec![(s, 0usize)];
        while let Some((b, next)) = stack.last_mut() {
            let b = *b;
            let t = (f.blocks[b as usize].insts.iter())
                .flat_map(|i| i.successors().map(|(t, _)| t.0))
                .nth(*next);
            match t {
                Some(t) => {
                    *next += 1;
                    if !std::mem::replace(&mut seen[t as usize], true) {
                        stack.push((t, 0));
                    }
                }
                None => {
                    order.push(b as usize);
                    stack.pop();
                }
            }
        }
    }
    order.reverse();
    for b in order {
        let block = &f.blocks[b];
        let mut env: FxHashMap<Value, Value> = match inherit(b) {
            true => envs[preds[b][0] as usize].clone()?,
            false => FxHashMap::default(),
        };
        let mut params = Args::new();
        for &p in block.params.iter().chain(&outer[b]) {
            let q = c.new_value(f.repr(p));
            params.push(q);
            env.insert(p, q);
        }
        c.blocks[map[b].0 as usize].params = params;
        let mut insts = Vec::with_capacity(block.insts.len());
        for inst in &block.insts {
            let mut inst = inst.clone();
            let mut missing = false;
            inst.for_each_use_mut(|v| match env.get(v) {
                Some(&w) => *v = w,
                None => missing = true,
            });
            if missing {
                return None;
            }
            if let Some(d) = inst.dst_mut() {
                let w = c.new_value(f.repr(*d));
                env.insert(*d, w);
                *d = w;
            }
            let rename = |vs: &[Value], env: &FxHashMap<Value, Value>| -> Option<Args> {
                vs.iter().map(|v| env.get(v).copied()).collect()
            };
            match &mut inst {
                Inst::Jump { target, args } => {
                    args.extend(rename(&outer[target.0 as usize], &env)?);
                }
                Inst::Branch { then_, else_, .. } => {
                    for e in [&mut **then_, &mut **else_] {
                        e.1.extend(rename(&outer[e.0.0 as usize], &env)?);
                    }
                }
                _ => {}
            }
            if let Some(t) = inst
                .overflow_target()
                .filter(|t| !outer[t.0 as usize].is_empty())
            {
                let args = rename(&outer[t.0 as usize], &env)?;
                let tramp = c.new_block();
                c.blocks[tramp.0 as usize].insts.push(Inst::Jump {
                    target: map[t.0 as usize],
                    args,
                });
                inst.targets_mut(|b| *b = tramp);
            } else {
                inst.targets_mut(|b| *b = map[b.0 as usize]);
            }
            insts.push(inst);
        }
        c.blocks[map[b].0 as usize].insts = insts;
        envs[b] = Some(env);
        if f.cold.contains(&BlockId(b as u32)) {
            c.cold.insert(map[b]);
        }
    }
    let mut at = 0usize;
    for (k, &s) in slow.iter().enumerate() {
        let args: Option<Args> = (f.blocks[s as usize].params.iter())
            .chain(&outer[s as usize])
            .map(|v| entry_env.get(v).copied())
            .collect();
        let args = args?;
        let target = map[s as usize];
        if k + 1 == slow.len() {
            c.blocks[at].insts.push(Inst::Jump { target, args });
            break;
        }
        let kv = c.new_value(Repr::I64);
        let eq = c.new_value(Repr::I8);
        let next = c.new_block();
        c.blocks[at].insts.extend([
            Inst::ConstInt {
                dst: kv,
                val: k as i64,
            },
            Inst::ICmp {
                dst: eq,
                op: CmpOp::Eq,
                a: id,
                b: kv,
            },
            Inst::Branch {
                cond: eq,
                then_: Box::new((target, args)),
                else_: Box::new((next, smallvec![])),
            },
        ]);
        at = next.0 as usize;
    }
    Some(c)
}

// Not inline slow paths: one that joins back into the loop makes every
// Integer in it maybe-Bignum, a GC root and an opaque call. A slow path now
// hands the live values to `f$cont`, which finishes the call in tagged code,
// so the loop LLVM sees is the raise-mode loop with an exit.
pub fn speculate(funcs: &mut Vec<Function>) {
    for fi in 0..funcs.len() {
        let f = &funcs[fi];
        if f.external || f.cont || f.closure_bytes.is_some() || f.block_arg.is_some() {
            continue;
        }
        let order = f.reverse_postorder();
        let mut reach = vec![false; f.blocks.len()];
        order.iter().for_each(|&b| reach[b as usize] = true);
        let mut slow: Vec<u32> = (f.int_slow.iter())
            .map(|b| b.0)
            .filter(|&b| reach[b as usize] && f.blocks[b as usize].params.is_empty())
            .collect();
        if slow.is_empty() {
            continue;
        }
        slow.sort_unstable();
        let edges = f.blocks.iter().enumerate().flat_map(|(i, b)| {
            (b.insts.iter().flat_map(|inst| inst.successors())).map(move |(t, _)| (i as u32, t.0))
        });
        let dom = Dominators::cooper_harvey_kennedy(&Graph::from_edges(f.blocks.len(), edges));
        if grows(f, &dom) {
            continue;
        }
        let (_, _, ins) = hand_over(f, &slow);
        // Not handed over: an object allocated here would escape into the
        // continuation's arguments, and LLVM could no longer remove it or
        // forward its fields.
        let fresh = (f.blocks.iter()).flat_map(|b| &b.insts).any(|i| match i {
            Inst::CallRuntime {
                dst: Some(d),
                func: RuntimeFn::Alloc,
                ..
            } => ins.contains(d),
            _ => false,
        });
        // Not a top-level `def`: its `self` is the main object, and an array
        // it is passed is not one LLVM would have removed anyway.
        let method = !f.name.starts_with("_PLEONObject.");
        let objects = method && ins.iter().any(|&v| f.repr(v) == Repr::Ptr);
        if fresh || !worth_it(f, &dom) && objects {
            continue;
        }
        if !ins.iter().all(|&v| plain(f.repr(v))) {
            continue;
        }
        let guards = entry_guards(&funcs[fi], fi);
        let entry: Vec<Value> = (guards.iter().copied())
            .filter(|v| funcs[fi].params().contains(v))
            .collect();
        let recursive = (funcs[fi].blocks.iter())
            .flat_map(|b| &b.insts)
            .any(|i| matches!(i, Inst::CallStatic { func, .. } if func.0 as usize == fi));
        // Not in a function that is not recursive: once LLVM inlines it, a
        // param test it cannot fold hides constant args from its range proofs.
        if recursive && !entry.is_empty() {
            specialize(funcs, fi, &entry, &guards);
            continue;
        }

        let f = &funcs[fi];
        let live_b = live_blocks(f);
        let mut slow: Vec<u32> = (f.int_slow.iter())
            .map(|b| b.0)
            .filter(|&b| live_b[b as usize] && f.blocks[b as usize].params.is_empty())
            .collect();
        slow.sort_unstable();
        let (g, live, ins) = hand_over(f, &slow);
        if !ins.iter().all(|&v| plain(f.repr(v))) {
            continue;
        }
        let Some(cont) = continuation(&g, &slow, &live, &ins) else {
            continue;
        };
        let func = FuncId(funcs.len() as u32);
        let f = &mut funcs[fi];
        let hand = handoff(f, func, &ins);
        for (k, &s) in slow.iter().enumerate() {
            transfer(f, s as usize, k, hand, &ins, &live[s as usize]);
        }
        f.eliminate_checks();
        funcs.push(cont);
    }
}
