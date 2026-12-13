use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::{SmallVec, smallvec};

use super::{
    Args, BitOp, Block, BlockId, CmpOp, Dominators, FuncId, Function, Graph, Inst, RuntimeFn,
    SiteId, SlowCheck, Value,
};
use crate::types::Repr;

#[derive(PartialEq)]
enum Op {
    Add,
    Mul,
}

// Not speculated: a function whose loop grows an Integer (`q = q * k`,
// `c = a + b` over two loop-carried values) would leave the raw path for good
// and spend the rest of the loop in `f$cont`.
fn grows(f: &Function, dom: &Dominators) -> bool {
    let mut defs: Vec<Option<&Inst>> = vec![None; f.value_reprs.len()];
    for inst in f.blocks.iter().flat_map(|b| &b.insts) {
        if let Some(d) = inst.dst() {
            defs[d.0 as usize] = Some(inst);
        }
    }
    let def = |w: Value| defs[w.0 as usize];
    let tagged_of = |w: Value| match def(w) {
        Some(&Inst::Retag { val, .. }) => Some(val),
        _ => None,
    };
    let even_of = |e: Value| match def(e) {
        Some(&Inst::IBit {
            op: BitOp::Xor, a, ..
        }) => tagged_of(a),
        _ => None,
    };
    let op_of = |r: Value| -> Option<(Op, Value, Value)> {
        match def(r)? {
            &Inst::IAddOvf { a, b, .. } | &Inst::IAddNsw { a, b, .. } => {
                Some((Op::Add, tagged_of(a)?, even_of(b)?))
            }
            &Inst::IBit {
                op: BitOp::Or, a, ..
            } => match def(a)? {
                &Inst::IMulOvf { a: half, b, .. } | &Inst::IMulNsw { a: half, b, .. } => {
                    let x = match def(half)? {
                        &Inst::IBit {
                            op: BitOp::Sar, a, ..
                        } => tagged_of(a)?,
                        _ => return None,
                    };
                    Some((Op::Mul, x, even_of(b)?))
                }
                _ => None,
            },
            _ => None,
        }
    };
    let mut joined: Vec<SmallVec<[Value; 2]>> = vec![SmallVec::new(); f.value_reprs.len()];
    for b in &f.blocks {
        for inst in &b.insts {
            for (t, args) in inst.successors() {
                let params = &f.blocks[t.0 as usize].params;
                for (&p, &a) in params.iter().zip(args) {
                    joined[p.0 as usize].push(a);
                }
            }
        }
    }
    let from_word = |a: Value| match def(a) {
        Some(&Inst::Retag { val, .. }) if f.repr(a) == Repr::Tagged => op_of(val),
        _ => None,
    };
    let int_op =
        |v: Value| from_word(v).or_else(|| joined[v.0 as usize].iter().find_map(|&a| from_word(a)));
    // Not every header param grows: one each back edge passes back unchanged is invariant.
    let mut varies = vec![false; f.value_reprs.len()];
    for (i, b) in f.blocks.iter().enumerate() {
        for inst in &b.insts {
            for (h, args) in inst.successors() {
                if dom.dominates(h.0, i as u32) {
                    for (&p, &a) in f.blocks[h.0 as usize].params.iter().zip(args) {
                        varies[p.0 as usize] |= a != p;
                    }
                }
            }
        }
    }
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
                        Some((Op::Add, x, y))
                            if params.contains(&x)
                                && params.contains(&y)
                                && varies[x.0 as usize]
                                && varies[y.0 as usize] =>
                        {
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
    let unit = unit(f);
    f.blocks.iter().enumerate().any(|(i, b)| {
        (b.insts.iter().flat_map(|inst| inst.successors())).any(|(h, _)| {
            dom.dominates(h.0, i as u32)
                && (unit
                    || (f.blocks[h.0 as usize].params.iter())
                        .any(|&p| f.repr(p) == Repr::Tagged && !f.fixnums.contains(&p)))
        })
    })
}

fn unit(f: &Function) -> bool {
    f.name.starts_with(crate::codegen::UNIT_PREFIX)
}

// Not only loops' slow paths: a top-level `def` hands any pointer to `f$cont`,
// which the slow path already roots in its GC frame, so speculating costs no
// escape; and a loopless `cell_get` is inlined into its caller's loop, where
// its slow path would merge back.
fn top_level_def(f: &Function) -> bool {
    f.name.starts_with(crate::codegen::TOP_LEVEL_DEF_PREFIX)
}

fn dummy(f: &mut Function, block: usize, repr: Repr) -> Value {
    let (dst, inst) = dummy_inst(f, repr);
    f.blocks[block].insts.push(inst);
    dst
}

// Not only a dummy: a value that every path holds as one constant keeps that
// constant at each hand-off, or IPSCCP sees the dummy at one call and no
// constant parameter.
fn const_of(defs: &FxHashMap<Value, &Inst>, v: Value) -> Option<i64> {
    match *defs.get(&v)? {
        Inst::ConstInt { val, .. } => Some(*val),
        Inst::Retag { val, .. } => const_of(defs, *val),
        _ => None,
    }
}

fn filler(f: &mut Function, repr: Repr, constant: Option<i64>, out: &mut Vec<Inst>) -> Value {
    match (constant, repr) {
        (Some(val), Repr::I64) => {
            let dst = f.new_value(repr);
            out.push(Inst::ConstInt { dst, val });
            dst
        }
        (Some(val), Repr::Tagged) => {
            let word = f.new_value(Repr::I64);
            let dst = f.new_value(repr);
            out.push(Inst::ConstInt { dst: word, val });
            out.push(Inst::Retag { dst, val: word });
            dst
        }
        _ => {
            let (dst, inst) = dummy_inst(f, repr);
            out.push(inst);
            dst
        }
    }
}

fn dummy_inst(f: &mut Function, repr: Repr) -> (Value, Inst) {
    let dst = f.new_value(repr);
    let inst = match repr {
        Repr::I64 => Inst::ConstInt { dst, val: 0 },
        Repr::I8 => Inst::ConstBool { dst, val: false },
        Repr::F64 => Inst::ConstFloat { dst, val: 0.0 },
        _ => Inst::ConstNil { dst },
    };
    (dst, inst)
}

fn entry_args(f: &mut Function, entry: &Entry, args: &[Value]) -> (Args, Vec<Inst>) {
    let kv = f.new_value(Repr::I64);
    let mut pre = vec![Inst::ConstInt { dst: kv, val: 0 }];
    let mut out = Args::with_capacity(entry.len() + 1);
    out.push(kv);
    for &(p, r, c) in entry {
        out.push(match p {
            Some(i) => args[i],
            None => filler(f, r, c, &mut pre),
        });
    }
    (out, pre)
}

fn branch_on_holes(f: &mut Function, then_: BlockId, else_: BlockId) -> [Inst; 2] {
    let seen = f.new_value(Repr::I8);
    [
        Inst::HolesSeen { dst: seen },
        Inst::Branch {
            cond: seen,
            then_: Box::new((then_, Args::new())),
            else_: Box::new((else_, Args::new())),
        },
    ]
}

fn holes_name(name: &str) -> String {
    format!("_PLEONholes${}", name.trim_start_matches("_PLEON"))
}

fn graph_of(f: &Function) -> Graph {
    let edges = f.blocks.iter().enumerate().flat_map(|(i, b)| {
        (b.insts.iter().flat_map(|inst| inst.successors())).map(move |(t, _)| (i as u32, t.0))
    });
    Graph::from_edges(f.blocks.len(), edges)
}

fn reachable_slow(f: &Function, order: &[u32]) -> Vec<u32> {
    let mut reach = vec![false; f.blocks.len()];
    order.iter().for_each(|&b| reach[b as usize] = true);
    let mut slow: Vec<u32> = (f.int_slow.iter())
        .map(|b| b.0)
        .filter(|&b| reach[b as usize] && f.blocks[b as usize].params.is_empty())
        .collect();
    slow.sort_unstable();
    slow
}

fn has_slow_path(f: &Function) -> bool {
    f.reverse_postorder().into_iter().any(|b| {
        f.int_slow.contains(&BlockId(b))
            || (f.blocks[b as usize].insts.iter())
                .any(|i| i.overflow_target().is_some() || matches!(i, Inst::SlowMark))
    })
}

fn plain(r: Repr) -> bool {
    matches!(
        r,
        Repr::I64 | Repr::I8 | Repr::F64 | Repr::Ptr | Repr::Tagged
    )
}

pub(super) fn emit_fixnum_test(f: &mut Function, v: Value) -> ([Inst; 5], Value) {
    let word = f.new_value(Repr::I64);
    let one = f.new_value(Repr::I64);
    let low = f.new_value(Repr::I64);
    let zero = f.new_value(Repr::I64);
    let fix = f.new_value(Repr::I8);
    let insts = [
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
    ];
    (insts, fix)
}

// Not a call per slow block: with two or more past the first, one shared call
// site keeps the function's call count down. Not for the first, the loop
// condition's: once inlined, a phi-fed counter hides its induction variable
// from SCEV. Not for specialize: its self-recursive body
// gains nothing from inlining and the phis cost registers.
#[derive(Clone, Copy)]
enum Handoff {
    Shared(BlockId),
    Call(FuncId),
}

fn handoff(f: &mut Function, func: FuncId, ins: &[Value]) -> BlockId {
    let block = f.new_block();
    let kv = f.new_value(Repr::I64);
    let mut args = Args::with_capacity(ins.len() + 1);
    args.push(kv);
    for &v in ins {
        args.push(f.new_value(f.repr(v)));
    }
    let dst = f.ret.map(|r| f.new_value(r));
    let b = &mut f.blocks[block.0 as usize];
    b.params = args.clone();
    b.insts.extend([
        Inst::SetSite { site: SiteId::NONE },
        Inst::CallStatic { dst, func, args },
        Inst::SlowMark,
        Inst::Return { value: dst },
    ]);
    f.cold.insert(block);
    f.handoff_blocks.insert(block);
    block
}

fn transfer(
    f: &mut Function,
    s: usize,
    k: usize,
    to: Handoff,
    ins: &[Value],
    live: &super::ValueSet,
) {
    f.blocks[s] = Block::default();
    let kv = f.new_value(Repr::I64);
    f.blocks[s].insts.push(Inst::ConstInt {
        dst: kv,
        val: k as i64,
    });
    let mut args = Args::with_capacity(ins.len() + 1);
    args.push(kv);
    for &v in ins {
        let a = match live.contains(v.0) {
            true => v,
            false => dummy(f, s, f.repr(v)),
        };
        args.push(a);
    }
    match to {
        Handoff::Shared(target) => f.blocks[s].insts.push(Inst::Jump { target, args }),
        Handoff::Call(func) => {
            let dst = f.ret.map(|r| f.new_value(r));
            f.blocks[s].insts.extend([
                Inst::SetSite { site: SiteId::NONE },
                Inst::CallStatic { dst, func, args },
                Inst::SlowMark,
                Inst::Return { value: dst },
            ]);
        }
    }
}

// Not the guards in the body: a recursive call whose args are proven fixnums
// would test them again on every call.
fn specialize(
    funcs: &mut Vec<Function>,
    fi: usize,
    entry: &[Value],
    guards: &[Value],
) -> Option<FuncId> {
    let mut body = std::mem::take(&mut funcs[fi]);
    for &v in guards.iter().filter(|v| !entry.contains(v)) {
        guard(&mut body, v);
    }
    let graph = graph_of(&body);
    let order = super::reverse_postorder(&graph);
    let slow = reachable_slow(&body, &order);
    let live = body.live_in_sets(&order);
    let remat = rematerialised(&body);
    let mut ins = hand_over(&body, &remat, &live, &slow);
    ins.extend(body.params().iter().copied());
    ins.sort_unstable_by_key(|v| v.0);
    ins.dedup();
    let mut entries = vec![0];
    entries.extend(&slow);
    let cont = match ins.iter().all(|&v| plain(body.repr(v))) {
        true => continuation(&body, &graph, &entries, &live, &ins, &remat),
        false => None,
    };
    let Some(cont) = cont else {
        funcs[fi] = body;
        return None;
    };
    let (fix, cont_id) = (FuncId(funcs.len() as u32), FuncId(funcs.len() as u32 + 1));
    body.handoff = Some(cont_id);
    for (k, &s) in slow.iter().enumerate() {
        let to = Handoff::Call(cont_id);
        transfer(&mut body, s as usize, k + 1, to, &ins, &live[s as usize]);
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
        let (test, ok) = emit_fixnum_test(&mut w, wp[i]);
        w.blocks[cur].insts.extend(test);
        w.blocks[cur].insts.push(Inst::Branch {
            cond: ok,
            then_: Box::new((next, Args::new())),
            else_: Box::new((fail, Args::new())),
        });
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
    let mut args = Args::with_capacity(ins.len() + 1);
    args.push(kv);
    for &v in &ins {
        let a = match params.iter().position(|&p| p == v) {
            Some(i) => wp[i],
            None => dummy(&mut w, fail.0 as usize, body.repr(v)),
        };
        args.push(a);
    }
    ret(&mut w, fail.0 as usize, cont_id, args);
    let at = w.blocks[fail.0 as usize].insts.len() - 1;
    w.blocks[fail.0 as usize].insts.insert(at, Inst::SlowMark);
    debug_assert!(w.validate().is_ok() && body.validate().is_ok() && cont.validate().is_ok());
    funcs[fi] = w;
    funcs.push(body);
    funcs.push(cont);
    Some(cont_id)
}

// Not handed over: a constant is made again in `f$cont`, since an argument would
// make it a GC root there.
fn hand_over(
    f: &Function,
    remat: &[(Value, &Inst)],
    live: &[super::ValueSet],
    slow: &[u32],
) -> Vec<Value> {
    let mut remade = super::ValueSet::new(f.value_reprs.len());
    for &(v, _) in remat {
        remade.insert(v.0);
    }
    let mut ins: Vec<Value> = (slow.iter())
        .flat_map(|&s| live[s as usize].iter().map(Value))
        .filter(|v| !remade.contains(v.0))
        .collect();
    ins.sort_unstable_by_key(|v| v.0);
    ins.dedup();
    ins
}

fn rematerialised(f: &Function) -> Vec<(Value, &Inst)> {
    let mut remat: Vec<_> = (f.blocks.iter())
        .flat_map(|b| &b.insts)
        .filter(|i| {
            matches!(
                i,
                Inst::ConstMeta { .. }
                    | Inst::ConstStr { .. }
                    | Inst::ConstSym { .. }
                    | Inst::ConstGet { .. }
            )
        })
        .filter_map(|i| Some((i.dst()?, i)))
        .collect();
    remat.sort_unstable_by_key(|(v, _)| v.0);
    remat
}

// Not every Integer: only a param or recursive result that feeds Integer ops.
// Not a nil-tested value: it would leave for `f$cont` on every nil.
fn entry_guards(f: &Function, fi: usize) -> Vec<Value> {
    let defs: FxHashMap<Value, &Inst> = (f.blocks.iter())
        .flat_map(|b| &b.insts)
        .filter_map(|i| Some((i.dst()?, i)))
        .collect();
    let mut tested: Vec<Value> = (f.blocks.iter())
        .filter_map(|b| match b.insts.last() {
            Some(Inst::Branch { cond, .. }) => super::ranges::fixnum_test(&defs, *cond, None),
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
    let (test, fix) = emit_fixnum_test(f, v);
    f.blocks[b].insts.extend(test);
    f.blocks[b].insts.push(Inst::Branch {
        cond: fix,
        then_: Box::new((r, Args::new())),
        else_: Box::new((slow, Args::new())),
    });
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
    graph: &Graph,
    slow: &[u32],
    live: &[super::ValueSet],
    ins: &[Value],
    remat: &[(Value, &Inst)],
) -> Option<Function> {
    let n = f.blocks.len();
    let mut reach = vec![false; n];
    let mut stack: Vec<u32> = slow.to_vec();
    while let Some(b) = stack.pop() {
        if std::mem::replace(&mut reach[b as usize], true) {
            continue;
        }
        stack.extend_from_slice(graph.edges(b));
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
    for &(v, inst) in remat {
        if !slow.iter().any(|&s| live[s as usize].contains(v.0)) {
            continue;
        }
        let mut inst = inst.clone();
        let q = c.new_value(f.repr(v));
        *inst.dst_mut().expect("a constant has a result") = q;
        c.blocks[0].insts.push(inst);
        entry_env.insert(v, q);
    }
    let mut preds = vec![(0u32, 0u32); n];
    for b in (0..n).filter(|&b| reach[b]) {
        for &t in graph.edges(b as u32) {
            let p = &mut preds[t as usize];
            if p.0 == 0 {
                p.1 = b as u32;
            }
            p.0 += 1;
        }
    }
    let mut is_slow = vec![false; n];
    for &s in slow {
        is_slow[s as usize] = true;
    }
    // Not params on every block: a block with one predecessor sees its values
    // directly, and live-ins as params on all of them would bloat `f$cont`.
    let inherit = |b: usize| preds[b].0 == 1 && !is_slow[b];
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
            match graph.edges(b).get(*next) {
                Some(&t) => {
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
    let mut heirs = vec![0u32; n];
    for &b in &order {
        if inherit(b) {
            heirs[preds[b].1 as usize] += 1;
        }
    }
    for b in order {
        let block = &f.blocks[b];
        let mut env: FxHashMap<Value, Value> = match inherit(b) {
            true => {
                let p = preds[b].1 as usize;
                heirs[p] -= 1;
                match heirs[p] {
                    0 => envs[p].take()?,
                    _ => envs[p].clone()?,
                }
            }
            false => FxHashMap::default(),
        };
        for &p in block.params.iter().chain(&outer[b]) {
            let q = c.new_value(f.repr(p));
            c.push_param(map[b], q);
            env.insert(p, q);
        }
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
    strip_checks(&mut c, |_| false);
    Some(c)
}

// Not outside a loop: nothing there needs the raw loop, and the rest of the
// function would run in `f$cont`.
fn cyclic_blocks(graph: &Graph) -> Vec<bool> {
    let n = graph.len();
    let mut index = vec![u32::MAX; n];
    let mut low = vec![0u32; n];
    let mut on_stack = vec![false; n];
    let mut cyclic = vec![false; n];
    let mut members: Vec<u32> = Vec::new();
    let mut calls: Vec<(u32, usize)> = Vec::new();
    let mut counter = 0u32;
    for root in 0..n as u32 {
        if index[root as usize] != u32::MAX {
            continue;
        }
        calls.push((root, 0));
        while let Some(&(v, next)) = calls.last() {
            let vi = v as usize;
            if next == 0 && index[vi] == u32::MAX {
                index[vi] = counter;
                low[vi] = counter;
                counter += 1;
                members.push(v);
                on_stack[vi] = true;
            }
            match graph.edges(v).get(next) {
                Some(&w) => {
                    calls.last_mut().unwrap().1 += 1;
                    let wi = w as usize;
                    if w == v {
                        cyclic[vi] = true;
                    }
                    if index[wi] == u32::MAX {
                        calls.push((w, 0));
                    } else if on_stack[wi] {
                        low[vi] = low[vi].min(index[wi]);
                    }
                }
                None => {
                    calls.pop();
                    if low[vi] == index[vi] {
                        let start = members.iter().rposition(|&m| m == v).unwrap();
                        let scc = &members[start..];
                        for &m in scc {
                            on_stack[m as usize] = false;
                            cyclic[m as usize] |= scc.len() > 1;
                        }
                        members.truncate(start);
                    }
                    if let Some(&(parent, _)) = calls.last() {
                        low[parent as usize] = low[parent as usize].min(low[vi]);
                    }
                }
            }
        }
    }
    cyclic
}

// Not inline slow paths: one that joins back into the loop makes every
// Integer in it maybe-Bignum, a GC root and an opaque call. A slow path now
// hands the live values to `f$cont`, which finishes the call in tagged code,
// so the loop LLVM sees is the raise-mode loop with an exit.
pub fn speculate(funcs: &mut Vec<Function>, exported: &FxHashSet<String>) {
    let mut flaggers: FxHashSet<u32> = FxHashSet::default();
    let mut quiet: FxHashSet<u32> = FxHashSet::default();
    let mut heapy: FxHashSet<u32> = FxHashSet::default();
    let no_flaggers: FxHashSet<u32> = FxHashSet::default();
    for fi in callees_first(funcs) {
        let touches = touches_heap(&funcs[fi], &heapy);
        if touches {
            heapy.insert(fi as u32);
        }
        let mut cont = None;
        let watched = if touches { &flaggers } else { &no_flaggers };
        if let Some(checked) = with_checks(&funcs[fi], watched) {
            let plain = std::mem::replace(&mut funcs[fi], checked);
            cont = speculate_one(funcs, fi);
            match cont {
                Some(c) => {
                    hoist_flag_save(&mut funcs[fi], &flaggers, &quiet);
                    debug_assert!(funcs[fi].validate().is_ok());
                    funcs[c.0 as usize].cont_loop = true;
                }
                None => funcs[fi] = plain,
            }
        }
        if cont.is_none() {
            cont = speculate_one(funcs, fi);
        }
        if cont.is_some() || calls_any(&funcs[fi], &flaggers) {
            flaggers.insert(fi as u32);
        } else if raises_nothing(&funcs[fi], &quiet) {
            quiet.insert(fi as u32);
        }
    }
    slow_copies(funcs, exported);
}

fn speculate_one(funcs: &mut Vec<Function>, fi: usize) -> Option<FuncId> {
    let f = &funcs[fi];
    if f.external || f.cont || f.hole_copy || f.closure_bytes.is_some() || f.block_arg.is_some() {
        return None;
    }
    let top_level = top_level_def(f);
    let graph = graph_of(f);
    let order = super::reverse_postorder(&graph);
    let mut slow = reachable_slow(f, &order);
    if slow.is_empty() {
        return None;
    }
    let dom = Dominators::cooper_harvey_kennedy(&graph);
    if grows(f, &dom) {
        return None;
    }
    let cyclic = cyclic_blocks(&graph);
    let recursive = (f.blocks.iter())
        .flat_map(|b| &b.insts)
        .any(|i| matches!(i, Inst::CallStatic { func, .. } if func.0 as usize == fi));
    let guards = match recursive {
        true => entry_guards(f, fi),
        false => Vec::new(),
    };
    let entry: Vec<Value> = (guards.iter().copied())
        .filter(|v| f.params().contains(v))
        .collect();
    // Not in a function that is not recursive: once LLVM inlines it, a
    // param test it cannot fold hides constant args from its range proofs.
    let entered = recursive && !entry.is_empty();
    if !entered && !top_level {
        slow.retain(|&b| cyclic[b as usize]);
        if slow.is_empty() {
            return None;
        }
    }
    let live = f.live_in_sets(&order);
    let remat = rematerialised(f);
    let ins = hand_over(f, &remat, &live, &slow);
    // Not handed over: an object allocated here would escape into the
    // continuation's arguments, and LLVM could no longer remove it or
    // forward its fields. Not every allocation: one made once, before this
    // function's loop, costs nothing to keep.
    let loops = cyclic.contains(&true);
    let fresh = (f.blocks.iter().enumerate()).any(|(b, block)| {
        block.insts.iter().any(|i| match i {
            Inst::CallRuntime {
                dst: Some(d),
                func: RuntimeFn::Alloc,
                ..
            } => ins.binary_search_by_key(&d.0, |v| v.0).is_ok() && (cyclic[b] || !loops),
            _ => false,
        })
    });
    let objects = !top_level && ins.iter().any(|&v| f.repr(v) == Repr::Ptr);
    if fresh || !worth_it(f, &dom) && (objects || recursive && !entered) {
        return None;
    }
    if !ins.iter().all(|&v| plain(f.repr(v))) {
        return None;
    }
    if entered {
        return specialize(funcs, fi, &entry, &guards);
    }
    let cont = continuation(f, &graph, &slow, &live, &ins, &remat)?;
    let func = FuncId(funcs.len() as u32);
    let f = &mut funcs[fi];
    f.handoff = Some(func);
    // Not shared past a size: every slow path then feeds every handed-over
    // value into one block, and LLVM's register allocator slows down with the
    // product (optcarrot's PPU loop: 208 paths, 60 values, 40 s).
    const SHARED_LIMIT: usize = 2000;
    let shared = match slow.len() {
        0..=2 => None,
        n if n * ins.len() > SHARED_LIMIT => None,
        _ => Some(Handoff::Shared(handoff(f, func, &ins))),
    };
    for (k, &s) in slow.iter().enumerate() {
        let to = match (k, shared) {
            (0, _) | (_, None) => Handoff::Call(func),
            (_, Some(to)) => to,
        };
        transfer(f, s as usize, k, to, &ins, &live[s as usize]);
    }
    strip_checks(f, |s| slow.contains(&s.0));
    f.eliminate_checks();
    debug_assert!(f.validate().is_ok() && cont.validate().is_ok());
    funcs.push(cont);
    Some(func)
}

// Not a callee that reaches an external, dynamic or not yet seen function:
// the flag may be raised there.
fn raises_nothing(f: &Function, quiet: &FxHashSet<u32>) -> bool {
    !f.external
        && (f.blocks.iter()).flat_map(|b| &b.insts).all(|i| match i {
            Inst::CallVtable { .. } | Inst::CallIndirect { .. } => false,
            Inst::CallStatic { func, .. } => quiet.contains(&func.0) || f.handoff == Some(*func),
            _ => true,
        })
}

fn calls_any(f: &Function, set: &FxHashSet<u32>) -> bool {
    (f.blocks.iter())
        .flat_map(|b| &b.insts)
        .any(|i| matches!(i, Inst::CallStatic { func, .. } if set.contains(&func.0)))
}

fn static_callees(f: &Function, n: usize) -> Vec<usize> {
    (f.blocks.iter())
        .flat_map(|b| &b.insts)
        .filter_map(|i| match i {
            Inst::CallStatic { func, .. } if (func.0 as usize) < n => Some(func.0 as usize),
            _ => None,
        })
        .collect()
}

// Not index order: a caller tests the flag only after callees known to set it.
fn callees_first(funcs: &[Function]) -> Vec<usize> {
    let n = funcs.len();
    let mut seen = vec![false; n];
    let mut out = Vec::with_capacity(n);
    for root in 0..n {
        if std::mem::replace(&mut seen[root], true) {
            continue;
        }
        let mut stack = vec![(root, static_callees(&funcs[root], n), 0usize)];
        while let Some((f, callees, next)) = stack.last_mut() {
            match callees.get(*next).copied() {
                Some(g) => {
                    *next += 1;
                    if !std::mem::replace(&mut seen[g], true) {
                        stack.push((g, static_callees(&funcs[g], n), 0));
                    }
                }
                None => {
                    out.push(*f);
                    stack.pop();
                }
            }
        }
    }
    out
}

// Not a loop that only calls arithmetic: it gains nothing from leaving and
// would spend the rest of its iterations in `f$cont` after one overflow.
fn touches_heap(f: &Function, heapy: &FxHashSet<u32>) -> bool {
    (f.blocks.iter()).flat_map(|b| &b.insts).any(|i| match i {
        Inst::IvarGet { .. } | Inst::IvarSet { .. } => true,
        Inst::CallStatic { func, .. } => heapy.contains(&func.0),
        _ => false,
    })
}

// Not left to return into this loop: a callee whose continuation ran may have
// written any field, so a call on that path would keep LLVM from forwarding
// stores across the loop.
// Not a bare clear: it would erase a mark an outer caller still needs, so the
// flag is put back when the call did not raise it.
fn with_checks(f: &Function, flaggers: &FxHashSet<u32>) -> Option<Function> {
    if f.external || f.cont || f.hole_copy || f.closure_bytes.is_some() || f.block_arg.is_some() {
        return None;
    }
    if flaggers.is_empty() {
        return None;
    }
    let mut cyclic = cyclic_blocks(&graph_of(f));
    let is_flagger =
        |i: &Inst| matches!(i, Inst::CallStatic { func, .. } if flaggers.contains(&func.0));
    let any = (f.blocks.iter().enumerate()).any(|(b, blk)| {
        cyclic[b]
            && blk
                .insts
                .iter()
                .position(is_flagger)
                .is_some_and(|j| j + 1 < blk.insts.len())
    });
    if !any {
        return None;
    }
    let mut g = f.clone();
    let mut added = false;
    let mut b = 0;
    while b < g.blocks.len() {
        let at = g.blocks[b].insts.iter().position(is_flagger);
        let Some(j) = at.filter(|&j| cyclic[b] && j + 1 < g.blocks[b].insts.len()) else {
            b += 1;
            continue;
        };
        let rest_insts = g.blocks[b].insts.split_off(j + 1);
        let (rest, slow, fast) = (g.new_block(), g.new_block(), g.new_block());
        cyclic.extend([cyclic[b], false, false]);
        g.blocks[rest.0 as usize].insts = rest_insts;
        let (saved, ran, not) = (
            g.new_value(Repr::I8),
            g.new_value(Repr::I8),
            g.new_value(Repr::I8),
        );
        g.blocks[b]
            .insts
            .splice(j..j, [Inst::SlowRan { dst: saved }, Inst::SlowClear]);
        g.blocks[b].insts.extend([
            Inst::SlowRan { dst: ran },
            Inst::BNot { dst: not, a: ran },
            Inst::Branch {
                cond: not,
                then_: Box::new((fast, Args::new())),
                else_: Box::new((slow, Args::new())),
            },
        ]);
        // Not a branch on `saved`: the fast path is reached only when the call
        // left the flag clear, so `saved` is what it held before.
        g.blocks[fast.0 as usize].insts = vec![
            Inst::SlowSet { value: saved },
            Inst::Jump {
                target: rest,
                args: Args::new(),
            },
        ];
        g.blocks[slow.0 as usize].insts = vec![Inst::Jump {
            target: rest,
            args: Args::new(),
        }];
        g.int_slow.insert(slow);
        g.slow_checks.push(SlowCheck {
            block: BlockId(b as u32),
            fast,
            slow,
            saved,
            cond: not,
        });
        g.cold.insert(slow);
        if g.cold.contains(&BlockId(b as u32)) {
            g.cold.insert(rest);
        }
        added = true;
        b += 1;
    }
    added.then_some(g)
}

fn strip_checks(f: &mut Function, keep: impl Fn(BlockId) -> bool) {
    for c in std::mem::take(&mut f.slow_checks) {
        if keep(c.slow) {
            f.slow_checks.push(c);
            continue;
        }
        f.blocks[c.fast.0 as usize]
            .insts
            .retain(|i| !matches!(i, Inst::SlowSet { .. }));
        let insts = &mut f.blocks[c.block.0 as usize].insts;
        insts.retain(|i| {
            !matches!(i, Inst::SlowRan { .. } | Inst::SlowClear)
                && !matches!(i, Inst::BNot { dst, .. } if *dst == c.cond)
        });
        *insts.last_mut().unwrap() = Inst::Jump {
            target: c.fast,
            args: Args::new(),
        };
        f.int_slow.remove(&c.slow);
    }
}

// Not a save and clear per call: it leaves a store in every iteration, since a
// runtime call may read the flag. Not hoisted when any other call could raise
// it unseen: that mark would be dropped or read by a later check.
fn hoist_flag_save(f: &mut Function, flaggers: &FxHashSet<u32>, quiet: &FxHashSet<u32>) {
    if f.slow_checks.is_empty() {
        return;
    }
    let graph = graph_of(f);
    if (0..graph.len() as u32).any(|b| graph.edges(b).contains(&0)) {
        return;
    }
    let mut checked = vec![false; f.blocks.len()];
    for c in &f.slow_checks {
        checked[c.block.0 as usize] = true;
    }
    for (b, block) in f.blocks.iter().enumerate() {
        let mut flagged = 0;
        for inst in &block.insts {
            match inst {
                Inst::CallVtable { .. } | Inst::CallIndirect { .. } => return,
                Inst::CallStatic { func, .. } if flaggers.contains(&func.0) => flagged += 1,
                Inst::CallStatic { func, .. }
                    if !quiet.contains(&func.0) && f.handoff != Some(*func) =>
                {
                    return;
                }
                _ => {}
            }
        }
        if flagged != checked[b] as usize {
            return;
        }
    }
    let saved = f.new_value(Repr::I8);
    for c in std::mem::take(&mut f.slow_checks) {
        f.blocks[c.block.0 as usize].insts.retain(|i| {
            !matches!(i, Inst::SlowRan { dst } if *dst == c.saved) && !matches!(i, Inst::SlowClear)
        });
        f.blocks[c.fast.0 as usize]
            .insts
            .retain(|i| !matches!(i, Inst::SlowSet { .. }));
    }
    for block in &mut f.blocks {
        let hands_off = block.insts.iter().any(|i| matches!(i, Inst::SlowMark));
        if let (false, Some(last)) = (hands_off, block.insts.len().checked_sub(1)) {
            if matches!(block.insts[last], Inst::Return { .. }) {
                block.insts.insert(last, Inst::SlowSet { value: saved });
            }
        }
    }
    f.blocks[0]
        .insts
        .splice(0..0, [Inst::SlowRan { dst: saved }, Inst::SlowClear]);
}

// Not calls from slow code into the fast functions: a second caller costs a
// callee LLVM's single-caller inline bonus, so `f$cont` calling `g` kept `g`
// out of `f` (life's cell_get).
fn slow_copies(funcs: &mut Vec<Function>, exported: &FxHashSet<String>) {
    let mut work: Vec<usize> = (0..funcs.len()).filter(|&i| funcs[i].cont).collect();
    if work.is_empty() {
        return;
    }
    let n0 = funcs.len();
    let mut fast_calls = vec![0u32; n0];
    let mut self_recursive = vec![false; funcs.len()];
    for (fi, f) in (funcs.iter().enumerate()).filter(|(_, f)| !f.cont && !f.hole_wrapper) {
        for inst in f.blocks.iter().flat_map(|b| &b.insts) {
            let Inst::CallStatic { func, .. } = inst else {
                continue;
            };
            if func.0 as usize == fi {
                self_recursive[fi] = true;
            } else if let Some(n) = fast_calls.get_mut(func.0 as usize) {
                *n += 1;
            }
        }
    }
    let mut slow_of: Vec<Option<FuncId>> = vec![None; n0];
    let mut slow_path: Vec<Option<bool>> = vec![None; n0];
    let mut callees: Vec<u32> = Vec::new();
    while let Some(i) = work.pop() {
        callees.clear();
        callees.extend((funcs[i].blocks.iter()).flat_map(|b| &b.insts).filter_map(
            |inst| match inst {
                Inst::CallStatic { func, .. } if (func.0 as usize) < n0 => Some(func.0),
                _ => None,
            },
        ));
        for &g in &callees {
            let g = g as usize;
            // Not a copy of a callee with no slow path: it would equal the original.
            // Not copies of self-recursive or exported callees: LLVM never inlines the
            // first, and the last-call-to-static bonus needs local linkage.
            if funcs[g].external
                || funcs[g].cont
                || funcs[g].hole_copy
                || fast_calls[g] != 1
                || self_recursive[g]
                || slow_of[g].is_some()
                || exported.contains(&funcs[g].name)
                || funcs[g].handoff.is_none()
                    && funcs[g].slow_checks.is_empty()
                    && !*slow_path[g].get_or_insert_with(|| has_slow_path(&funcs[g]))
            {
                continue;
            }
            let name = format!("_PLEONslow${}", funcs[g].name.trim_start_matches("_PLEON"));
            let mut c = funcs[g].clone();
            c.name = name;
            c.cont = false;
            debug_assert!(c.validate().is_ok());
            slow_of[g] = Some(FuncId(funcs.len() as u32));
            work.push(funcs.len());
            funcs.push(c);
        }
        for inst in funcs[i].blocks.iter_mut().flat_map(|b| &mut b.insts) {
            if let Inst::CallStatic { func, .. } = inst
                && let Some(s) = slow_of.get(func.0 as usize).copied().flatten()
            {
                *func = s;
            }
        }
    }
    if funcs.len() == n0 {
        return;
    }
    // Not the original table alone: it stops at n0, and a missing entry reads as
    // "may collect", rooting values in slow copies of quiet callees.
    let mut quiet = funcs[0].quiet_callees.to_vec();
    quiet.resize(funcs.len(), false);
    for (g, s) in slow_of.iter().enumerate() {
        if let Some(s) = s {
            quiet[s.0 as usize] = quiet[g];
        }
    }
    let quiet: Arc<[bool]> = quiet.into();
    for f in funcs.iter_mut() {
        f.quiet_callees = Arc::clone(&quiet);
    }
}

// Not a pad point: a callee in this unit that never pads, or a store into an
// array whose elements hold nil, which pads with nil itself.
fn pads(inst: &Inst, may_pad: &[bool], consts: &FxHashMap<Value, i64>) -> bool {
    match inst {
        Inst::CallRuntime {
            func: RuntimeFn::ArraySlot,
            args,
            ..
        } => args
            .get(2)
            .and_then(|p| consts.get(p))
            .is_none_or(|&p| p == 0),
        Inst::CallRuntime { func, .. } if func.may_pad() => true,
        // Not only padding: `[nil] * n` raises the flag too, and a body inlined
        // after it would otherwise keep the entry's answer.
        Inst::HolesMark => true,
        Inst::CallStatic { func, .. } => may_pad.get(func.0 as usize).is_none_or(|&p| p),
        Inst::CallVtable { .. } | Inst::CallIndirect { .. } => true,
        _ => false,
    }
}

fn int_consts(f: &Function) -> FxHashMap<Value, i64> {
    (f.blocks.iter())
        .flat_map(|b| &b.insts)
        .filter_map(|i| match *i {
            Inst::ConstInt { dst, val } => Some((dst, val)),
            _ => None,
        })
        .collect()
}

fn may_pad(funcs: &[Function]) -> Vec<bool> {
    let n = funcs.len();
    let consts: Vec<_> = funcs.iter().map(int_consts).collect();
    let mut may = vec![false; n];
    let order = callees_first(funcs);
    let mut changed = true;
    while changed {
        changed = false;
        for &fi in &order {
            if may[fi] {
                continue;
            }
            let f = &funcs[fi];
            let p = f.external
                || (f.blocks.iter())
                    .flat_map(|b| &b.insts)
                    .any(|i| pads(i, &may, &consts[fi]));
            if p {
                may[fi] = true;
                changed = true;
            }
        }
    }
    may
}

fn split(f: &mut Function, b: usize, at: usize) -> BlockId {
    let nb = f.new_block();
    let tail = f.blocks[b].insts.split_off(at);
    f.blocks[nb.0 as usize].insts = tail;
    f.blocks[b].insts.push(Inst::Jump {
        target: nb,
        args: Args::new(),
    });
    if f.cold.contains(&BlockId(b as u32)) {
        f.cold.insert(nb);
    }
    nb
}

// Not a hole test on every read: no slot holds a hole word until a store first pads a typed array.
pub fn version_holes(funcs: &mut Vec<Function>, exported: &FxHashSet<String>) {
    let n0 = funcs.len();
    let may = may_pad(funcs);
    let made: Vec<Option<Versioned>> = (0..n0).map(|fi| version_one(funcs, fi, &may)).collect();
    if made.iter().all(Option::is_none) {
        return;
    }
    let holes_of: Vec<Option<(FuncId, Entry)>> = (made.iter())
        .map(|m| m.as_ref().map(|m| (m.holes, m.entry.clone())))
        .collect();
    let mut copies: Vec<(usize, FuncId)> = Vec::new();
    let mut fast: Vec<usize> = Vec::new();
    for (fi, m) in made.iter().enumerate() {
        match m {
            Some(m) => {
                copies.push((fi, m.holes));
                match m.body {
                    Some(b) => {
                        copies.push((fi, b));
                        fast.push(b.0 as usize);
                    }
                    None => fast.push(fi),
                }
            }
            None => fast.push(fi),
        }
    }
    // Not through the wrapper from a fast body: the flag is down there, and the
    // wrapper's test, once inlined into a loop, stays in it (life's cell_get).
    for &fi in fast
        .iter()
        .filter(|&&fi| made.get(fi).is_none_or(Option::is_some))
    {
        for inst in funcs[fi].blocks.iter_mut().flat_map(|b| &mut b.insts) {
            if let Inst::CallStatic { func, .. } = inst
                && let Some(Some(Versioned { body: Some(b), .. })) = made.get(func.0 as usize)
            {
                *func = *b;
            }
        }
    }
    for fi in 0..n0 {
        if made[fi].is_none() && !funcs[fi].external {
            test_at_calls(&mut funcs[fi], &made);
        }
    }
    let callers: Vec<usize> = (0..n0)
        .chain(fast.iter().copied().filter(|&f| f >= n0))
        .collect();
    let hole_copies: Vec<FuncId> = made.iter().flatten().map(|m| m.holes).collect();
    copies.extend(holes_callees(
        funcs,
        n0,
        &callers,
        &holes_of,
        &hole_copies,
        exported,
    ));
    // Not the original table alone: it stops at n0, and a missing entry reads as
    // "may collect", rooting values in the copies.
    let mut quiet = funcs[0].quiet_callees.to_vec();
    quiet.resize(funcs.len(), false);
    for &(g, c) in &copies {
        quiet[c.0 as usize] = quiet.get(g).copied().unwrap_or(false);
    }
    let quiet: Arc<[bool]> = quiet.into();
    for f in funcs.iter_mut() {
        f.quiet_callees = Arc::clone(&quiet);
    }
}

// Not a call to the wrapper from code that does not track the flag: the
// wrapper inlined at two call sites (the top level and its `f$cont`) leaves the
// body two callers, so it loses the single-caller inline bonus and gets no slow
// copy. The test goes at the call site instead.
fn test_at_calls(f: &mut Function, made: &[Option<Versioned>]) {
    let wrapped = |i: &Inst| match i {
        Inst::CallStatic { func, .. } => match made.get(func.0 as usize) {
            Some(Some(m)) => m.body.is_some(),
            _ => false,
        },
        _ => false,
    };
    let mut b = 0;
    while b < f.blocks.len() {
        let Some(j) = f.blocks[b].insts.iter().position(wrapped) else {
            b += 1;
            continue;
        };
        let Inst::CallStatic { dst, func, args } = f.blocks[b].insts[j].clone() else {
            unreachable!("matched a call")
        };
        let m = made[func.0 as usize].as_ref().expect("matched a version");
        let join = split(f, b, j + 1);
        f.blocks[b].insts.truncate(j);
        if let Some(d) = dst {
            f.push_param(join, d);
        }
        let (hole, fast) = (f.new_block(), f.new_block());
        f.cold.insert(hole);
        let test = branch_on_holes(f, hole, fast);
        f.blocks[b].insts.extend(test);
        let call = |f: &mut Function, block: BlockId, func: FuncId, args: Args| {
            let d = dst.map(|d| f.new_value(f.repr(d)));
            f.blocks[block.0 as usize].insts.extend([
                Inst::CallStatic { dst: d, func, args },
                Inst::Jump {
                    target: join,
                    args: d.into_iter().collect(),
                },
            ]);
        };
        call(f, fast, m.body.expect("wrapped"), args.clone());
        let (entry, pre) = entry_args(f, &m.entry, &args);
        f.blocks[hole.0 as usize].insts.extend(pre);
        call(f, hole, m.holes, entry);
    }
}

struct Versioned {
    holes: FuncId,
    entry: Entry,
    body: Option<FuncId>,
}

type Entry = Vec<(Option<usize>, Repr, Option<i64>)>;

// Not calls from `f$holes` into the fast functions: the flag is up there, so a
// versioned callee would only test it again, and a second caller costs a callee
// LLVM's single-caller inline bonus (matmul stopped inlining into the top level).
fn holes_callees(
    funcs: &mut Vec<Function>,
    n0: usize,
    callers: &[usize],
    holes_of: &[Option<(FuncId, Entry)>],
    copies: &[FuncId],
    exported: &FxHashSet<String>,
) -> Vec<(usize, FuncId)> {
    let mut fast_calls = vec![0u32; n0];
    let mut self_recursive = vec![false; funcs.len()];
    for &fi in callers {
        for inst in funcs[fi].blocks.iter().flat_map(|b| &b.insts) {
            if let Inst::CallStatic { func, .. } = inst {
                match func.0 as usize {
                    g if g == fi => self_recursive[fi] = true,
                    g if g < n0 => fast_calls[g] += 1,
                    _ => {}
                }
            }
        }
    }
    let mut clone_of: Vec<Option<FuncId>> = vec![None; n0];
    let mut clones = Vec::new();
    let mut work: Vec<usize> = copies.iter().map(|c| c.0 as usize).collect();
    while let Some(i) = work.pop() {
        for b in 0..funcs[i].blocks.len() {
            let mut j = 0;
            while j < funcs[i].blocks[b].insts.len() {
                let Inst::CallStatic { func, .. } = funcs[i].blocks[b].insts[j] else {
                    j += 1;
                    continue;
                };
                let g = func.0 as usize;
                if g >= n0 {
                    j += 1;
                    continue;
                }
                if let Some((h, entry)) = &holes_of[g] {
                    let f = &mut funcs[i];
                    let Inst::CallStatic { args, .. } = &f.blocks[b].insts[j] else {
                        unreachable!()
                    };
                    let old = args.clone();
                    let (new, pre) = entry_args(f, entry, &old);
                    if let Inst::CallStatic { func, args, .. } = &mut f.blocks[b].insts[j] {
                        *func = *h;
                        *args = new;
                    }
                    let n = pre.len();
                    f.blocks[b].insts.splice(j..j, pre);
                    j += n + 1;
                    continue;
                }
                let eligible = {
                    let f = &funcs[g];
                    !f.external
                        && !f.cont
                        && f.closure_bytes.is_none()
                        && f.block_arg.is_none()
                        && fast_calls[g] == 1
                        && !self_recursive[g]
                        && !exported.contains(&f.name)
                };
                if eligible {
                    let c = match clone_of[g] {
                        Some(c) => c,
                        None => {
                            let mut c = funcs[g].clone();
                            c.name = holes_name(&c.name);
                            c.hole_copy = true;
                            let id = FuncId(funcs.len() as u32);
                            funcs.push(c);
                            clone_of[g] = Some(id);
                            clones.push((g, id));
                            work.push(id.0 as usize);
                            id
                        }
                    };
                    if let Inst::CallStatic { func, .. } = &mut funcs[i].blocks[b].insts[j] {
                        *func = c;
                    }
                }
                j += 1;
            }
        }
    }
    clones
}

// Not skipping blocks and methods that take one, unlike `f$cont`: the prelude's
// `sum_by` reads its Array in the loop LLVM inlines it into (life +9%).
fn version_one(funcs: &mut Vec<Function>, fi: usize, may: &[bool]) -> Option<Versioned> {
    let f = &funcs[fi];
    if f.external || f.cont {
        return None;
    }
    if !(f.blocks.iter())
        .flat_map(|b| &b.insts)
        .any(|i| matches!(i, Inst::IsHole { .. }))
    {
        return None;
    }
    let tests = |f: &Function, b: usize| {
        (f.blocks[b].insts.iter()).any(|i| matches!(i, Inst::IsHole { .. }))
    };
    // Not the tests as built: a read of an array that never pads folds its test away, and a copy for it only costs time.
    let mut folded = f.clone();
    folded.eliminate_checks();
    let used: FxHashSet<Value> = (folded.blocks.iter())
        .flat_map(|b| &b.insts)
        .flat_map(|i| i.uses())
        .collect();
    let live_test = (folded.blocks.iter())
        .flat_map(|b| &b.insts)
        .any(|i| matches!(i, Inst::IsHole { dst, .. } if used.contains(dst)));
    if !live_test {
        return None;
    }
    let consts = int_consts(&folded);
    let mut s = folded;
    let entry = split(&mut s, 0, 0);
    let first = entry;
    let mut points: Vec<(usize, BlockId, BlockId, Option<Inst>)> = Vec::new();
    for b in 0..s.blocks.len() {
        let mut cur = b;
        let mut from = 0;
        loop {
            let insts = &s.blocks[cur].insts;
            let Some(j) = (from..insts.len()).find(|&j| pads(&insts[j], may, &consts)) else {
                break;
            };
            let slot = match insts[j] {
                Inst::CallRuntime {
                    func: RuntimeFn::ArraySlot,
                    dst: Some(d),
                    ..
                } => Some(d),
                _ => None,
            };
            // Not the test after the store: the store would then end a block of
            // its own, and LLVM could no longer sink it with the in-bounds store
            // into their join (nqueens +14%).
            if let Some(d) = slot
                && let Some(set @ Inst::SlotSet { slot, .. }) = insts.get(j + 1)
                && *slot == d
            {
                let set = set.clone();
                let next = split(&mut s, cur, j + 1);
                let resume = split(&mut s, next.0 as usize, 1);
                points.push((cur, next, resume, Some(set)));
                cur = resume.0 as usize;
                from = 0;
                continue;
            }
            // Not right after `array_slot`: its slot pointer is live until the store.
            let at = match slot {
                Some(d) => (insts[j..].iter())
                    .position(|i| matches!(*i, Inst::SlotSet { slot, .. } if slot == d))
                    .map_or(j + 1, |k| j + k + 1),
                None => j + 1,
            };
            let nb = split(&mut s, cur, at);
            points.push((cur, nb, nb, None));
            cur = nb.0 as usize;
            from = 0;
        }
    }
    let graph = graph_of(&s);
    // Not a check after the last pad point: no hole test follows it.
    let n = s.blocks.len();
    let mut reads = vec![false; n];
    let order = super::reverse_postorder(&graph);
    loop {
        let mut changed = false;
        for &b in order.iter().rev() {
            let r = tests(&s, b as usize) || graph.edges(b).iter().any(|&t| reads[t as usize]);
            if r && !reads[b as usize] {
                reads[b as usize] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    points.retain(|p| reads[p.2.0 as usize]);
    points.insert(0, (0, entry, entry, None));
    let slow: Vec<u32> = points.iter().map(|p| p.2.0).collect();
    let live = s.live_in_sets(&order);
    let remat = rematerialised(&s);
    let ins = hand_over(&s, &remat, &live, &slow);
    if !ins.iter().all(|&v| plain(s.repr(v))) {
        return None;
    }
    let mut c = continuation(&s, &graph, &slow, &live, &ins, &remat)?;
    let defs: FxHashMap<Value, &Inst> = (s.blocks.iter())
        .flat_map(|b| &b.insts)
        .filter_map(|i| match *i {
            Inst::ConstInt { dst, .. } | Inst::Retag { dst, .. } => Some((dst, i)),
            _ => None,
        })
        .collect();
    let consts: Vec<Option<i64>> = ins.iter().map(|&v| const_of(&defs, v)).collect();
    drop(defs);
    let entry: Entry = (ins.iter().zip(&consts))
        .map(|(&v, &c)| (s.params().iter().position(|&p| p == v), s.repr(v), c))
        .collect();
    c.name = holes_name(&s.name);
    c.hole_copy = true;
    c.cont = false;
    c.cont_loop = false;
    let func = FuncId(funcs.len() as u32);
    for (k, (b, next, resume, set)) in points.into_iter().enumerate() {
        let nb = resume.0;
        let h = s.new_block();
        s.cold.insert(h);
        s.blocks[h.0 as usize].insts.extend(set);
        let kv = s.new_value(Repr::I64);
        s.blocks[h.0 as usize].insts.push(Inst::ConstInt {
            dst: kv,
            val: k as i64,
        });
        let mut args = Args::with_capacity(ins.len() + 1);
        args.push(kv);
        for (&v, &c) in ins.iter().zip(&consts) {
            let a = match live[nb as usize].contains(v.0) {
                true => v,
                false => {
                    let r = s.repr(v);
                    let mut insts = Vec::new();
                    let a = filler(&mut s, r, c, &mut insts);
                    s.blocks[h.0 as usize].insts.extend(insts);
                    a
                }
            };
            args.push(a);
        }
        let dst = s.ret.map(|r| s.new_value(r));
        s.blocks[h.0 as usize].insts.extend([
            Inst::SetSite { site: SiteId::NONE },
            Inst::CallStatic { dst, func, args },
            Inst::Return { value: dst },
        ]);
        let test = branch_on_holes(&mut s, h, next);
        let insts = &mut s.blocks[b].insts;
        let last = insts.pop();
        debug_assert!(matches!(last, Some(Inst::Jump { target, .. }) if target == next));
        insts.extend(test);
    }
    for inst in s.blocks.iter_mut().flat_map(|b| &mut b.insts) {
        if let Inst::IsHole { dst, val } = *inst {
            s.present.insert(val);
            *inst = Inst::ConstBool { dst, val: false };
        }
    }
    s.holes = Some(func);
    s.eliminate_checks();
    c.eliminate_checks();
    debug_assert!(s.validate().is_ok() && c.validate().is_ok());
    // Not a wrapper for a block or the top level: their callers are not calls
    // by FuncId from a fast body.
    if s.closure_bytes.is_some() || s.block_arg.is_some() || unit(&s) {
        funcs[fi] = s;
        funcs.push(c);
        return Some(Versioned {
            holes: func,
            entry,
            body: None,
        });
    }
    let body_id = FuncId(func.0 + 1);
    let name = std::mem::take(&mut s.name);
    // Not a prefix: passes tell a top-level `def` by its name's start.
    s.name = format!("{name}$fast");
    s.blocks[0].insts = vec![Inst::Jump {
        target: first,
        args: Args::new(),
    }];
    let mut w = Function::new(name);
    w.ret = s.ret;
    w.rescue = s.rescue;
    w.quiet_callees = s.quiet_callees.clone();
    w.holes = Some(func);
    w.hole_wrapper = true;
    let params = s.params().to_vec();
    let wp: Vec<Value> = params.iter().map(|&p| w.param(s.repr(p))).collect();
    let (hole, fast) = (w.new_block(), w.new_block());
    w.cold.insert(hole);
    let test = branch_on_holes(&mut w, hole, fast);
    w.blocks[0].insts.extend(test);
    let ret = |w: &mut Function, block: BlockId, func: FuncId, args: Args| {
        let dst = w.ret.map(|r| w.new_value(r));
        w.blocks[block.0 as usize].insts.extend([
            Inst::SetSite { site: SiteId::NONE },
            Inst::CallStatic { dst, func, args },
            Inst::Return { value: dst },
        ]);
    };
    ret(&mut w, fast, body_id, wp.iter().copied().collect());
    let (args, pre) = entry_args(&mut w, &entry, &wp);
    w.blocks[hole.0 as usize].insts.extend(pre);
    ret(&mut w, hole, func, args);
    debug_assert!(w.validate().is_ok());
    funcs[fi] = w;
    funcs.push(c);
    funcs.push(s);
    Some(Versioned {
        holes: func,
        entry,
        body: Some(body_id),
    })
}
