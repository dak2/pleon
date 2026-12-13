use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use super::{Args, Block, BlockId, Boxed, Dominators, Function, Graph, Inst, Repr, Value};

// Not left to LLVM's tail-recursion pass: its loop re-enters at the entry
// test, and when the call's result check is the latch it can exit, so
// LoopRotate skips it. The entry test and every iteration's test then share
// one branch, and the predictor mixes their patterns (tarai, ack).
pub fn rotate_tail_calls(funcs: &mut [Function]) {
    for (fi, f) in funcs.iter_mut().enumerate() {
        if f.external || f.cont || f.closure_bytes.is_some() || f.block_arg.is_some() {
            continue;
        }
        if rotate(f, fi as u32) {
            debug_assert!(f.validate().is_ok(), "{:?}", f.validate());
        }
    }
}

const MAX_HEADER_INSTS: usize = 64;

struct Site {
    block: usize,
    at: usize,
    args: Args,
}

fn rotate(f: &mut Function, fi: u32) -> bool {
    let sites = tail_sites(f, fi);
    if sites.is_empty() {
        return false;
    }
    let edges = f.blocks.iter().enumerate().flat_map(|(i, b)| {
        (b.insts.iter().flat_map(|inst| inst.successors())).map(move |(t, _)| (i as u32, t.0))
    });
    let graph = Graph::from_edges(f.blocks.len(), edges);
    let dom = Dominators::cooper_harvey_kennedy(&graph);
    let mut preds = vec![0u32; f.blocks.len()];
    for b in (0..f.blocks.len() as u32).filter(|&b| dom.reachable(b)) {
        for &t in graph.edges(b) {
            preds[t as usize] += 1;
        }
    }
    if preds[0] != 0 {
        return false;
    }
    let Some(region) = header(f, &preds) else {
        return false;
    };
    let size: usize = region.iter().map(|&b| f.blocks[b].insts.len()).sum();
    // Not a larger header: every site gets its own copy.
    if size > MAX_HEADER_INSTS {
        return false;
    }
    let runtime = |b: &usize| f.blocks[*b].params.iter().all(|&p| f.repr(p) != Repr::None);
    // Not a header with a param that has no run-time value: sites pass no arg for it.
    if !region.iter().all(runtime) {
        return false;
    }
    let last = *region.last().unwrap();
    let Some(Inst::Branch { then_, else_, .. }) = f.blocks[last].insts.last() else {
        return false;
    };
    let exits: SmallVec<[usize; 2]> = match then_.0 == else_.0 {
        true => SmallVec::from_slice(&[then_.0.0 as usize]),
        false => SmallVec::from_slice(&[then_.0.0 as usize, else_.0.0 as usize]),
    };
    let other_pred = |s: usize| {
        (0..f.blocks.len() as u32)
            .filter(|&b| b as usize != last && dom.reachable(b))
            .any(|b| graph.edges(b).contains(&(s as u32)))
    };
    if exits
        .iter()
        .any(|&s| s == 0 || region.contains(&s) || other_pred(s))
    {
        return false;
    }

    let mut in_region = vec![false; f.value_reprs.len()];
    let mut is_region_block = vec![false; f.blocks.len()];
    for &b in &region {
        is_region_block[b] = true;
        let block = &f.blocks[b];
        for &p in &block.params {
            in_region[p.0 as usize] = true;
        }
        for d in block.insts.iter().filter_map(|i| i.dst()) {
            in_region[d.0 as usize] = true;
        }
    }
    let mut needed: SmallVec<[Vec<Value>; 2]> = exits.iter().map(|_| Vec::new()).collect();
    let mut under = vec![usize::MAX; f.blocks.len()];
    for (b, block) in f.blocks.iter().enumerate() {
        if is_region_block[b] || !dom.reachable(b as u32) {
            continue;
        }
        let Some(k) = exits
            .iter()
            .position(|&s| dom.dominates(s as u32, b as u32))
        else {
            if block
                .insts
                .iter()
                .any(|i| i.uses().any(|u| in_region[u.0 as usize]))
            {
                return false;
            }
            continue;
        };
        under[b] = k;
        for u in block.insts.iter().flat_map(|i| i.uses()) {
            if in_region[u.0 as usize] && !needed[k].contains(&u) {
                needed[k].push(u);
            }
        }
    }
    for n in &mut needed {
        n.sort_unstable_by_key(|v| v.0);
    }
    let params = f.params().to_vec();
    // Not a site whose args drop a fixnum fact the header's values carry.
    let sites: Vec<Site> = (sites.into_iter())
        .filter(|s| under[s.block] != usize::MAX)
        .filter(|s| {
            (params.iter().zip(&s.args)).all(|(&p, &a)| !is_fixnum(f, p) || is_fixnum(f, a))
        })
        .collect();
    if sites.is_empty() {
        return false;
    }

    let snapshot: FxHashMap<usize, Block> =
        region.iter().map(|&b| (b, f.blocks[b].clone())).collect();
    let mut renames: SmallVec<[FxHashMap<Value, Value>; 2]> = SmallVec::new();
    for (k, &s) in exits.iter().enumerate() {
        let mut map = FxHashMap::default();
        for &r in &needed[k] {
            let p = f.new_value(f.repr(r));
            f.push_param(BlockId(s as u32), p);
            if is_fixnum(f, r) {
                f.fixnums.insert(p);
            }
            map.insert(r, p);
        }
        renames.push(map);
    }
    for (b, &k) in under.iter().enumerate() {
        if k == usize::MAX {
            continue;
        }
        let map = &renames[k];
        for inst in &mut f.blocks[b].insts {
            inst.for_each_use_mut(|u| {
                if let Some(&w) = map.get(u) {
                    *u = w;
                }
            });
        }
    }
    // Not given args: a dead block that jumps to an exit would need values it never has.
    for b in (0..f.blocks.len()).filter(|&b| !dom.reachable(b as u32)) {
        if (graph.edges(b as u32).iter()).any(|&t| exits.contains(&(t as usize))) {
            f.blocks[b].insts = vec![Inst::Unreachable];
        }
    }
    let extend = |inst: &mut Inst, env: &dyn Fn(Value) -> Value| {
        if let Inst::Branch { then_, else_, .. } = inst {
            for e in [&mut **then_, &mut **else_] {
                let k = exits.iter().position(|&s| s == e.0.0 as usize).unwrap();
                e.1.extend(needed[k].iter().map(|&v| env(v)));
            }
        }
    };
    extend(f.blocks[last].insts.last_mut().unwrap(), &|v| v);

    for mut site in sites {
        let map = &renames[under[site.block]];
        for a in &mut site.args {
            if let Some(&w) = map.get(a) {
                *a = w;
            }
        }
        let mut env: FxHashMap<Value, Value> = (params.iter().copied())
            .zip(site.args.iter().copied())
            .collect();
        let mut out: Vec<Inst> = f.blocks[site.block].insts[..site.at].to_vec();
        if matches!(out.last(), Some(Inst::SetSite { .. })) {
            out.pop();
        }
        for &b in &region {
            let insts = &snapshot[&b].insts;
            for inst in &insts[..insts.len() - 1] {
                let mut inst = inst.clone();
                inst.for_each_use_mut(|u| *u = env[u]);
                if let Some(d) = inst.dst_mut() {
                    let w = f.new_value(f.repr(*d));
                    for set in [
                        &mut f.fixnums,
                        &mut f.nuw,
                        &mut f.plain_rem,
                        &mut f.below_div,
                        &mut f.nil_safe,
                        &mut f.present,
                        &mut f.sealed_arrays,
                        &mut f.speculated,
                    ] {
                        if set.contains(d) {
                            set.insert(w);
                        }
                    }
                    env.insert(*d, w);
                    *d = w;
                }
                out.push(inst);
            }
            let mut term = insts[insts.len() - 1].clone();
            if let Inst::Jump { target, args } = &term {
                let next = &snapshot[&(target.0 as usize)].params;
                for (&p, a) in next.iter().zip(args) {
                    env.insert(p, env[a]);
                }
                continue;
            }
            term.for_each_use_mut(|u| *u = env[u]);
            extend(&mut term, &|v| env[&v]);
            out.push(term);
        }
        f.blocks[site.block].insts = out;
    }
    true
}

fn is_fixnum(f: &Function, v: Value) -> bool {
    f.fixnums.contains(&v) || f.assume_fixnum.contains(&v)
}

fn header(f: &Function, preds: &[u32]) -> Option<Vec<usize>> {
    let mut region = vec![0usize];
    loop {
        let b = *region.last().unwrap();
        let insts = &f.blocks[b].insts;
        let (term, body) = insts.split_last()?;
        if !body.iter().all(pure) {
            return None;
        }
        match term {
            Inst::Branch { .. } => return Some(region),
            Inst::Jump { target, .. }
                if target.0 != 0
                    && preds[target.0 as usize] == 1
                    && !region.contains(&(target.0 as usize)) =>
            {
                region.push(target.0 as usize)
            }
            _ => return None,
        }
    }
}

// Not anything that reads memory, calls or can leave: the copy runs it again.
fn pure(inst: &Inst) -> bool {
    matches!(
        inst,
        Inst::ConstInt { .. }
            | Inst::ConstBool { .. }
            | Inst::ConstNil { .. }
            | Inst::ConstFloat { .. }
            | Inst::Retag { .. }
            | Inst::Unbox { to: Boxed::Int, .. }
            | Inst::IBit { .. }
            | Inst::ICmp { .. }
            | Inst::BNot { .. }
            | Inst::IsNil { .. }
            | Inst::Select { .. }
            | Inst::IAddNsw { .. }
            | Inst::ISubNsw { .. }
            | Inst::FCmp { .. }
            | Inst::SetSite { .. }
    )
}

fn tail_sites(f: &Function, fi: u32) -> Vec<Site> {
    let mut out = Vec::new();
    for (b, block) in f.blocks.iter().enumerate() {
        let [.., Inst::CallStatic { dst, func, args }, term] = block.insts.as_slice() else {
            continue;
        };
        if func.0 != fi || args.len() != f.params().len() {
            continue;
        }
        if returns(f, term, *dst) {
            out.push(Site {
                block: b,
                at: block.insts.len() - 2,
                args: args.clone(),
            });
        }
    }
    out
}

fn returns(f: &Function, term: &Inst, mut val: Option<Value>) -> bool {
    let mut term = term;
    for _ in 0..f.blocks.len() {
        match term {
            Inst::Return { value } => return *value == val,
            Inst::Jump { target, args } => {
                let next = &f.blocks[target.0 as usize];
                if next.insts.len() != 1 {
                    return false;
                }
                if let Some(v) = val {
                    val = match args.iter().position(|&a| a == v) {
                        Some(i) => Some(next.params[i]),
                        None if args.is_empty() => Some(v),
                        None => return false,
                    };
                }
                term = &next.insts[0];
            }
            _ => return false,
        }
    }
    false
}
