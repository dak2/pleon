use rustc_hash::FxHashMap;
use smallvec::{SmallVec, smallvec};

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

// Not every function: without a loop-carried Integer the gain is only once
// LLVM inlines it into a loop, where handing over `self` would make the
// caller's object escape, and recursion is left to raw entries.
fn carries_int(f: &Function, dom: &Dominators) -> bool {
    f.blocks.iter().enumerate().any(|(i, b)| {
        (b.insts.iter().flat_map(|inst| inst.successors())).any(|(h, _)| {
            dom.dominates(h.0, i as u32)
                && f.blocks[h.0 as usize]
                    .params
                    .iter()
                    .any(|&p| f.repr(p) == Repr::Tagged && !f.fixnums.contains(&p))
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

// Not one continuation per slow block: each would copy the rest of the function.
fn continuation(
    f: &Function,
    graph: &Graph,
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
        let args: Option<Args> = (outer[s as usize].iter())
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
pub fn speculate(funcs: &mut Vec<Function>) {
    for fi in 0..funcs.len() {
        let f = &funcs[fi];
        if f.external || f.cont || f.closure_bytes.is_some() || f.block_arg.is_some() {
            continue;
        }
        let edges = f.blocks.iter().enumerate().flat_map(|(i, b)| {
            (b.insts.iter().flat_map(|inst| inst.successors())).map(move |(t, _)| (i as u32, t.0))
        });
        let graph = Graph::from_edges(f.blocks.len(), edges);
        let order = super::reverse_postorder(&graph);
        let cyclic = cyclic_blocks(&graph);
        let mut reach = vec![false; f.blocks.len()];
        order.iter().for_each(|&b| reach[b as usize] = true);
        let mut slow: Vec<u32> = (f.int_slow.iter())
            .map(|b| b.0)
            .filter(|&b| {
                reach[b as usize] && f.blocks[b as usize].params.is_empty() && cyclic[b as usize]
            })
            .collect();
        if slow.is_empty() {
            continue;
        }
        slow.sort_unstable();
        let dom = Dominators::cooper_harvey_kennedy(&graph);
        if grows(f, &dom) {
            continue;
        }
        let live = f.live_in_sets(&order);
        let mut ins: Vec<Value> = slow
            .iter()
            .flat_map(|&s| live[s as usize].iter().map(Value))
            .collect();
        ins.sort_unstable_by_key(|v| v.0);
        ins.dedup();
        // Not handed over: an object allocated here would escape into the
        // continuation's arguments, and LLVM could no longer remove it.
        let fresh = (f.blocks.iter()).flat_map(|b| &b.insts).any(|i| match i {
            Inst::CallRuntime {
                dst: Some(d),
                func: RuntimeFn::Alloc,
                ..
            } => ins.binary_search_by_key(&d.0, |v| v.0).is_ok(),
            _ => false,
        });
        let objects = ins.iter().any(|&v| f.repr(v) == Repr::Ptr);
        let recursive = (f.blocks.iter())
            .flat_map(|b| &b.insts)
            .any(|i| matches!(i, Inst::CallStatic { func, .. } if func.0 as usize == fi));
        if fresh || !carries_int(f, &dom) && (objects || recursive) {
            continue;
        }
        let plain = |r: Repr| {
            matches!(
                r,
                Repr::I64 | Repr::I8 | Repr::F64 | Repr::Ptr | Repr::Tagged
            )
        };
        if !ins.iter().all(|&v| plain(f.repr(v))) {
            continue;
        }
        let Some(cont) = continuation(f, &graph, &slow, &live, &ins) else {
            continue;
        };
        let func = FuncId(funcs.len() as u32);
        let f = &mut funcs[fi];
        let ret = f.ret;
        for (k, &s) in slow.iter().enumerate() {
            let s = s as usize;
            f.blocks[s] = Block::default();
            let kv = f.new_value(Repr::I64);
            f.blocks[s].insts.push(Inst::ConstInt {
                dst: kv,
                val: k as i64,
            });
            let mut args: Args = smallvec![kv];
            for &v in &ins {
                let a = match live[s].contains(v.0) {
                    true => v,
                    false => dummy(f, s, f.repr(v)),
                };
                args.push(a);
            }
            let dst = ret.map(|r| f.new_value(r));
            f.blocks[s].insts.extend([
                Inst::SetSite { site: SiteId::NONE },
                Inst::CallStatic { dst, func, args },
                Inst::Return { value: dst },
            ]);
        }
        f.eliminate_checks();
        debug_assert!(f.validate().is_ok() && cont.validate().is_ok());
        funcs.push(cont);
    }
}
