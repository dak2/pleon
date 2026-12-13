use std::sync::Arc;

use rustc_hash::FxHashSet;
use smallvec::SmallVec;

use super::{
    Args, Dominators, FuncId, Function, Graph, Inst, Repr, SiteId, Value, reverse_postorder,
    strongly_connected,
};

type Slot = (u32, Repr);

// Not more: the gate runs on every call.
const GATE_SLOTS: usize = 64;
// Not a gate of one slot: the extra call and test cost more than the one
// check a short loop saves.
const MIN_GATE: usize = 2;
// Not the reads of a callee that reads more: a loop that calls it on a rare
// branch would test them all on every call.
const CALLEE_SLOTS: usize = 16;
// Not a second optimized body for a big method: it doubled the build of
// optcarrot's main_loop and CPU#run, which run once until the object is set.
const WARM_INSTS: usize = 2000;

// Not a check per read in a loop: a set late ivar is never unset again,
// and most reads sit on branches, so only an entry test covers them.
pub fn settle_ivars(funcs: &mut Vec<Function>, subtrees: &[(u32, u32)]) {
    let n0 = funcs.len();
    let infos: Vec<Option<Info>> = funcs.iter().map(info).collect();
    if !infos.iter().flatten().any(|i| i.looped) {
        return;
    }
    // Not a callee of any class: a subclass method reads slots past the
    // end of an instance of the caller's class.
    let follows = |fi: usize, g: u32| -> bool {
        let (Some(a), Some(b)) = (funcs[fi].self_class, funcs[g as usize].self_class) else {
            return false;
        };
        let (ra, _) = subtrees[a.0 as usize];
        let (rb, end) = subtrees[b.0 as usize];
        infos[g as usize].is_some() && (rb..end).contains(&ra)
    };
    let calls: Vec<SmallVec<[u32; 2]>> = (0..n0)
        .map(|fi| match &infos[fi] {
            Some(i) => (i.calls.iter().copied())
                .filter(|&g| follows(fi, g))
                .collect(),
            None => SmallVec::new(),
        })
        .collect();
    // Not whole-program sweeps until stable: a component is closed once its
    // callees are, and Tarjan numbers callees first.
    let comp = strongly_connected(&calls);
    let ncomp = comp.iter().max().map_or(0, |&c| c as usize + 1);
    let mut start = vec![0usize; ncomp + 1];
    for &c in &comp {
        start[c as usize + 1] += 1;
    }
    for c in 0..ncomp {
        start[c + 1] += start[c];
    }
    let mut members = vec![0usize; n0];
    let mut next = start.clone();
    for (fi, &c) in comp.iter().enumerate() {
        members[next[c as usize]] = fi;
        next[c as usize] += 1;
    }
    let members_of = |c: usize| &members[start[c]..start[c + 1]];
    let comp_of = |g: u32| comp[g as usize] as usize;
    // Not the gate's slots: these are all a settled copy may read, and decide
    // which callees get a copy.
    let mut reads: Vec<FxHashSet<Slot>> = vec![FxHashSet::default(); ncomp];
    for c in 0..ncomp {
        let mut r: FxHashSet<Slot> = FxHashSet::default();
        for &fi in members_of(c) {
            let Some(i) = &infos[fi] else { continue };
            r.extend(i.reads.iter().copied());
            for &g in &calls[fi] {
                if comp_of(g) != c {
                    r.extend(reads[comp_of(g)].iter().copied());
                }
            }
        }
        reads[c] = r;
    }
    let mut gates: Vec<(usize, Vec<Slot>)> = Vec::new();
    for (fi, i) in infos.iter().enumerate() {
        let Some(i) = i else { continue };
        if !i.looped {
            continue;
        }
        let mut gate: Vec<Slot> = sorted(&i.loop_reads);
        let mut rest: FxHashSet<Slot> = FxHashSet::default();
        for &g in &i.loop_calls {
            let r = &reads[comp_of(g)];
            if follows(fi, g) && r.len() <= CALLEE_SLOTS {
                rest.extend(r.iter().copied());
            }
        }
        gate.extend(
            sorted(&rest)
                .into_iter()
                .filter(|s| !i.loop_reads.contains(s)),
        );
        gate.truncate(GATE_SLOTS);
        if gate.len() >= MIN_GATE {
            gates.push((fi, gate));
        }
    }
    // Not a copy per gate: a callee drops only the slots every gate that
    // reaches it tests. Not a walk per gate: callers come before callees.
    let (meet, in_order) = loop {
        let mut meet: Vec<Option<SmallVec<[Slot; 8]>>> = vec![None; ncomp];
        for (root, gate) in &gates {
            let m = &mut meet[comp_of(*root as u32)];
            match m {
                None => *m = Some(gate.iter().copied().collect()),
                Some(t) => t.retain(|s| gate.contains(s)),
            }
        }
        for c in (0..ncomp).rev() {
            let (lower, upper) = meet.split_at_mut(c);
            let Some(t) = &upper[0] else { continue };
            for &fi in members_of(c) {
                for &g in &calls[fi] {
                    match &mut lower.get_mut(comp_of(g)) {
                        Some(None) => lower[comp_of(g)] = Some(t.clone()),
                        Some(Some(u)) => u.retain(|s| t.contains(s)),
                        None => {}
                    }
                }
            }
        }
        let in_order: Vec<bool> = (0..ncomp)
            .map(|c| (meet[c].as_ref()).is_some_and(|t| t.iter().any(|s| reads[c].contains(s))))
            .collect();
        let before = gates.len();
        gates.retain(|&(fi, _)| {
            let c = comp_of(fi as u32);
            in_order[c] && meet[c].as_ref().is_some_and(|t| t.len() >= MIN_GATE)
        });
        if gates.len() == before {
            break (meet, in_order);
        }
    };
    if gates.is_empty() {
        return;
    }
    // Not a copy that rewrites nothing: it would be the original again.
    let mut has_copy = vec![false; ncomp];
    for c in (0..ncomp).filter(|&c| in_order[c]) {
        let t = meet[c].as_deref().expect("a tested component");
        has_copy[c] = members_of(c).iter().any(|&fi| {
            let me = infos[fi].as_ref().expect("an eligible function").me;
            drops_checks(&funcs[fi], me, t)
                || calls[fi]
                    .iter()
                    .any(|&g| comp_of(g) != c && has_copy[comp_of(g)])
        });
    }
    gates.retain(|&(fi, _)| has_copy[comp_of(fi as u32)]);
    if gates.is_empty() {
        return;
    }
    let mut copy_of = vec![u32::MAX; n0];
    let mut copies: Vec<usize> = Vec::new();
    for (fi, &c) in comp.iter().enumerate() {
        if has_copy[c as usize] {
            copy_of[fi] = (n0 + copies.len()) as u32;
            copies.push(fi);
        }
    }
    let mut made: Vec<(usize, usize)> = Vec::new();
    for (k, &fi) in copies.iter().enumerate() {
        let mut c = funcs[fi].clone();
        c.name = format!("_PLEONset${}", c.name.trim_start_matches("_PLEON"));
        let me = infos[fi].as_ref().expect("an eligible function").me;
        let tested = meet[comp_of(fi as u32)]
            .as_deref()
            .expect("a tested function");
        let mut own: Vec<u32> = calls[fi].to_vec();
        own.sort_unstable();
        settle(&mut c, me, tested, &own, &copy_of);
        funcs.push(c);
        made.push((n0 + k, fi));
    }
    for (fi, _) in &gates {
        let tested = meet[comp_of(*fi as u32)].as_deref().expect("a tested root");
        let checked = gate(funcs, *fi, &sorted_slots(tested), FuncId(copy_of[*fi]));
        made.push((checked.0 as usize, *fi));
    }
    let mut quiet = funcs[0].quiet_callees.to_vec();
    quiet.resize(funcs.len(), false);
    for (new, orig) in made {
        quiet[new] = quiet[orig];
    }
    let quiet: Arc<[bool]> = quiet.into();
    for f in funcs.iter_mut() {
        f.quiet_callees = Arc::clone(&quiet);
    }
}

fn sorted(set: &FxHashSet<Slot>) -> Vec<Slot> {
    let mut s: Vec<Slot> = set.iter().copied().collect();
    s.sort_unstable_by_key(|&(o, _)| o);
    s
}

fn sorted_slots(slots: &[Slot]) -> Vec<Slot> {
    let mut s = slots.to_vec();
    s.sort_unstable_by_key(|&(o, _)| o);
    s
}

struct Info {
    me: Value,
    reads: FxHashSet<Slot>,
    calls: Vec<u32>,
    loop_reads: FxHashSet<Slot>,
    loop_calls: Vec<u32>,
    looped: bool,
}

// Not a top-level def or the unit: their self is main, whose ivars a class
// body may leave unset for good.
fn info(f: &Function) -> Option<Info> {
    if f.external
        || f.cont
        || f.hole_copy
        || f.body
        || f.closure_bytes.is_some()
        || f.block_arg.is_some()
        || f.name.starts_with(crate::codegen::UNIT_PREFIX)
        || f.name.starts_with(crate::codegen::TOP_LEVEL_DEF_PREFIX)
    {
        return None;
    }
    let &me = f.blocks.first()?.params.first()?;
    if f.repr(me) != Repr::Ptr {
        return None;
    }
    let n = f.blocks.len();
    let edges: Vec<(u32, u32)> = (f.blocks.iter().enumerate())
        .flat_map(|(b, blk)| {
            (blk.insts.iter())
                .flat_map(|i| i.successors())
                .map(move |(t, _)| (b as u32, t.0))
        })
        .collect();
    let graph = Graph::from_edges(n, edges.iter().copied());
    let order = reverse_postorder(&graph);
    let mut at = vec![u32::MAX; n];
    for (i, &b) in order.iter().enumerate() {
        at[b as usize] = i as u32;
    }
    // Not dominators for every function: only an edge back in reverse
    // postorder can close a loop.
    let retreats = edges.iter().any(|&(p, h)| {
        at[p as usize] != u32::MAX && at[h as usize] != u32::MAX && at[h as usize] <= at[p as usize]
    });
    let mut in_loop = vec![false; if retreats { n } else { 0 }];
    let mut looped = false;
    if retreats {
        let dom = Dominators::cooper_harvey_kennedy(&graph);
        let mut latches: Vec<(u32, u32)> = (edges.iter())
            .filter(|&&(p, h)| dom.dominates(h, p))
            .map(|&(p, h)| (h, p))
            .collect();
        latches.sort_unstable();
        looped = !latches.is_empty();
        let preds = Graph::from_edges(n, edges.iter().map(|&(p, t)| (t, p)));
        let mut in_body = vec![false; n];
        let (mut body, mut work): (Vec<u32>, Vec<u32>) = (Vec::new(), Vec::new());
        for run in latches.chunk_by(|a, b| a.0 == b.0) {
            let h = run[0].0;
            in_body[h as usize] = true;
            body.push(h);
            work.extend(run.iter().map(|&(_, l)| l));
            while let Some(b) = work.pop() {
                if !std::mem::replace(&mut in_body[b as usize], true) {
                    body.push(b);
                    work.extend(preds.edges(b));
                }
            }
            for b in body.drain(..) {
                in_body[b as usize] = false;
                in_loop[b as usize] = true;
            }
        }
    }
    // Not the block of the check: an integer's check may sit in the
    // operator's slow path, while the load runs on every iteration.
    let mut checked = vec![false; f.value_reprs.len()];
    for inst in f.blocks.iter().flat_map(|b| &b.insts) {
        if let Inst::IsUnset { val, .. } = inst {
            checked[val.0 as usize] = true;
        }
    }
    let mut info = Info {
        me,
        reads: FxHashSet::default(),
        calls: Vec::new(),
        loop_reads: FxHashSet::default(),
        loop_calls: Vec::new(),
        looped,
    };
    for (b, blk) in f.blocks.iter().enumerate() {
        if at[b] == u32::MAX {
            continue;
        }
        let looping = in_loop.get(b).copied().unwrap_or(false);
        for inst in &blk.insts {
            match inst {
                Inst::IvarGet { dst, obj, offset } if *obj == me && checked[dst.0 as usize] => {
                    let slot = (*offset, f.repr(*dst));
                    info.reads.insert(slot);
                    if looping {
                        info.loop_reads.insert(slot);
                    }
                }
                Inst::CallStatic { func, args, .. } if args.first() == Some(&me) => {
                    info.calls.push(func.0);
                    if looping {
                        info.loop_calls.push(func.0);
                    }
                }
                _ => {}
            }
        }
    }
    for list in [&mut info.calls, &mut info.loop_calls] {
        list.sort_unstable();
        list.dedup();
    }
    Some(info)
}

// Not the loads of any slot: the checks that go are those of a word loaded
// from a tested slot of self.
fn tested_loads(f: &Function, me: Value, tested: &[Slot]) -> Vec<bool> {
    let mut hit = vec![false; f.value_reprs.len()];
    for inst in f.blocks.iter().flat_map(|b| &b.insts) {
        if let Inst::IvarGet { dst, obj, offset } = inst
            && *obj == me
            && tested.contains(&(*offset, f.repr(*dst)))
        {
            hit[dst.0 as usize] = true;
        }
    }
    hit
}

fn drops_checks(f: &Function, me: Value, tested: &[Slot]) -> bool {
    let hit = tested_loads(f, me, tested);
    (f.blocks.iter().flat_map(|b| &b.insts))
        .any(|i| matches!(i, Inst::IsUnset { val, .. } if hit[val.0 as usize]))
}

// Not a drop of every self ivar check: the gate tested only these slots, and
// a slot it did not test may still be unset. Not a range that admits the
// hole word for a tested slot: it is set, and LLVM may drop a test for 0.
fn settle(f: &mut Function, me: Value, tested: &[Slot], calls: &[u32], copy_of: &[u32]) {
    let hit = tested_loads(f, me, tested);
    for (v, _) in hit.iter().enumerate().filter(|&(_, &h)| h) {
        f.holey.remove(&Value(v as u32));
    }
    for inst in f.blocks.iter_mut().flat_map(|b| &mut b.insts) {
        match inst {
            Inst::IsUnset { dst, val } if hit[val.0 as usize] => {
                *inst = Inst::ConstBool {
                    dst: *dst,
                    val: false,
                };
            }
            Inst::CallStatic { func, args, .. }
                if args.first() == Some(&me)
                    && calls.binary_search(&func.0).is_ok()
                    && copy_of[func.0 as usize] != u32::MAX =>
            {
                *func = FuncId(copy_of[func.0 as usize]);
            }
            _ => {}
        }
    }
}

// Not a cold checked body for a small method: a never-set slot read on a
// rare branch would send every call there.
fn gate(funcs: &mut Vec<Function>, fi: usize, slots: &[Slot], settled: FuncId) -> FuncId {
    let checked = FuncId(funcs.len() as u32);
    let f = &funcs[fi];
    let warm = f.blocks.iter().map(|b| b.insts.len()).sum::<usize>() <= WARM_INSTS;
    let mut w = Function::new(f.name.clone());
    w.ret = f.ret;
    w.rescue = f.rescue;
    w.quiet_callees = f.quiet_callees.clone();
    let params: Vec<Value> = f.params().iter().map(|&p| w.param(f.repr(p))).collect();
    let me = params[0];
    let call = |w: &mut Function, func: FuncId| {
        let dst = w.ret.map(|r| w.new_value(r));
        vec![
            Inst::SetSite { site: SiteId::NONE },
            Inst::CallStatic {
                dst,
                func,
                args: params.iter().copied().collect(),
            },
            Inst::Return { value: dst },
        ]
    };
    let unset = w.new_block();
    if !warm {
        w.cold.insert(unset);
    }
    w.blocks[unset.0 as usize].insts = call(&mut w, checked);
    let mut cur = 0usize;
    for &(offset, repr) in slots {
        let (v, h) = (w.new_value(repr), w.new_value(Repr::I8));
        let next = w.new_block();
        w.blocks[cur].insts.extend([
            Inst::IvarGet {
                dst: v,
                obj: me,
                offset,
            },
            Inst::IsUnset { dst: h, val: v },
            Inst::Branch {
                cond: h,
                then_: Box::new((unset, Args::new())),
                else_: Box::new((next, Args::new())),
            },
        ]);
        cur = next.0 as usize;
    }
    w.blocks[cur].insts = call(&mut w, settled);
    debug_assert!(w.validate().is_ok());
    let mut c = std::mem::replace(&mut funcs[fi], w);
    c.name = format!("_PLEONunset${}", c.name.trim_start_matches("_PLEON"));
    if !warm {
        c.cont = true;
        c.cont_loop = true;
        c.optsize = true;
    }
    funcs.push(c);
    checked
}
