use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

use super::{Dominators, Function, Graph, Inst, Repr, RuntimeFn, Value};

type Edge = (u32, u32, u8);

#[derive(Clone, Copy)]
enum Field {
    Len,
    Data,
    Frozen,
}

impl Field {
    fn repr(self) -> Repr {
        match self {
            Field::Len => Repr::I64,
            Field::Data => Repr::Raw,
            Field::Frozen => Repr::I8,
        }
    }

    fn load(self, dst: Value, arr: Value) -> Inst {
        match self {
            Field::Len => Inst::ArrayLen { dst, arr },
            Field::Data => Inst::ArrayData { dst, arr },
            Field::Frozen => Inst::Frozen { dst, obj: arr },
        }
    }
}

fn cached_fields(inst: &Inst) -> Option<(Value, bool, bool)> {
    match *inst {
        Inst::ArrayLen { arr, .. } | Inst::ArrayIndex { arr, len: None, .. } => {
            Some((arr, true, false))
        }
        Inst::ArrayGet {
            arr, data: None, ..
        }
        | Inst::ArraySet {
            arr, data: None, ..
        } => Some((arr, false, true)),
        Inst::ArrayFetch {
            arr,
            len: None,
            data: None,
            ..
        } => Some((arr, true, true)),
        _ => None,
    }
}

// Not every call: an Integer or Float helper may collect, but the GC never
// moves an object or a live buffer, so only code that can reach an Array
// changes its length or buffer.
fn clobbers(inst: &Inst) -> bool {
    match inst {
        Inst::CallRuntime { func, .. } => inst.may_resize() && !func.keeps_arrays(),
        Inst::ArrayPush { .. } => true,
        _ => inst.may_resize(),
    }
}

// Not every Array: a push, slot or grow resizes only its own.
fn resized(inst: &Inst) -> Option<Value> {
    match *inst {
        Inst::ArrayPush { arr, .. } => Some(arr),
        Inst::CallRuntime {
            func: RuntimeFn::ArraySlot | RuntimeFn::ArrayGrow,
            ref args,
            ..
        } => args.first().copied(),
        _ => None,
    }
}

struct Cfg {
    preds: Vec<SmallVec<[Edge; 2]>>,
    header: Vec<bool>,
    // Not an edge that can carry an argument: an overflow check jumps without one.
    bare: Vec<bool>,
    live: Vec<bool>,
}

#[derive(Default)]
struct Group {
    len: bool,
    data: bool,
    frozen: bool,
    ops: Vec<(u32, u32)>,
}

struct Plan {
    first: u32,
    reprs: Vec<Repr>,
    params: Vec<(u32, Value)>,
    args: Vec<(Edge, Value)>,
    before: Vec<(u32, u32, Inst)>,
    after: Vec<(u32, u32, Inst)>,
}

struct Build<'a> {
    f: &'a Function,
    cfg: &'a Cfg,
    clob: &'a [Vec<(u32, Option<Value>)>],
    // Not reloaded after another fresh Array grows: two allocations are two
    // objects, and a store loop over three would carry six header phis.
    fresh: Option<&'a FxHashSet<Value>>,
    loops_of: &'a [SmallVec<[u32; 4]>],
    head: u32,
    arr: Value,
    field: Field,
    plan: &'a mut Plan,
    entry: FxHashMap<u32, Value>,
    reloads: FxHashMap<(u32, u32), Value>,
    pending: Vec<(u32, Value)>,
    failed: bool,
}

impl Build<'_> {
    fn fresh(&mut self) -> Value {
        let v = Value(self.plan.first + self.plan.reprs.len() as u32);
        self.plan.reprs.push(self.field.repr());
        v
    }

    fn kills(&self, &(_, t): &(u32, Option<Value>)) -> bool {
        let disjoint = |f: &FxHashSet<Value>| t.is_some_and(|t| t != self.arr && f.contains(&t));
        !self.fresh.is_some_and(disjoint)
    }

    fn read_at(&mut self, b: u32, j: u32) -> Value {
        let clob = &self.clob[b as usize];
        let last = clob[..clob.partition_point(|&(c, _)| c < j)]
            .iter()
            .rev()
            .find(|c| self.kills(c));
        match last.map(|&(c, _)| c) {
            Some(c) => {
                if let Some(&v) = self.reloads.get(&(b, c)) {
                    return v;
                }
                let v = self.fresh();
                self.reloads.insert((b, c), v);
                self.plan.after.push((b, c, self.field.load(v, self.arr)));
                v
            }
            None => self.read_entry(b),
        }
    }

    fn param(&mut self, b: u32) -> Value {
        let v = self.fresh();
        self.plan.params.push((b, v));
        self.entry.insert(b, v);
        self.pending.push((b, v));
        v
    }

    // Not recursive: a long loop body is a long chain of blocks. Each block's
    // predecessors are settled first, so `compute_entry` only hits the memo.
    fn read_entry(&mut self, b: u32) -> Value {
        let mut stack = vec![b];
        let mut open: FxHashSet<u32> = FxHashSet::default();
        while let Some(&top) = stack.last() {
            if self.entry.contains_key(&top) {
                stack.pop();
                continue;
            }
            let waiting = self.waiting_on(top);
            if waiting.is_empty() || !open.insert(top) {
                if !waiting.is_empty() {
                    self.failed = true;
                }
                stack.pop();
                self.compute_entry(top);
                continue;
            }
            stack.extend(waiting);
        }
        self.entry[&b]
    }

    fn in_region(&self, b: u32) -> bool {
        self.loops_of[b as usize].contains(&self.head)
    }

    fn waiting_on(&self, b: u32) -> SmallVec<[u32; 2]> {
        if b == self.head || self.cfg.header[b as usize] {
            return SmallVec::new();
        }
        let cfg = self.cfg;
        (cfg.preds[b as usize].iter())
            .filter(|p| cfg.live[p.0 as usize] && self.in_region(p.0))
            .filter(|p| {
                let first = self.clob[p.0 as usize].iter().find(|c| self.kills(c));
                first.is_none_or(|&(c, _)| c >= p.1)
            })
            .map(|p| p.0)
            .filter(|p| !self.entry.contains_key(p))
            .collect()
    }

    fn compute_entry(&mut self, b: u32) -> Value {
        if let Some(&v) = self.entry.get(&b) {
            return v;
        }
        if b == self.head || self.cfg.header[b as usize] {
            return self.param(b);
        }
        let live = &self.cfg.live;
        let (preds, dead): (SmallVec<[Edge; 2]>, SmallVec<[Edge; 2]>) =
            (self.cfg.preds[b as usize].iter().copied()).partition(|p| live[p.0 as usize]);
        if preds.iter().any(|p| !self.in_region(p.0)) {
            self.failed = true;
            return self.param(b);
        }
        let vals: SmallVec<[Value; 2]> = preds.iter().map(|p| self.read_at(p.0, p.1)).collect();
        let v = match vals.first() {
            Some(&v) if vals.iter().all(|&x| x == v) => v,
            None => {
                self.failed = true;
                self.fresh()
            }
            Some(_) => {
                if preds.iter().any(|p| self.bare(*p)) {
                    self.failed = true;
                }
                let v = self.fresh();
                self.plan.params.push((b, v));
                self.plan.args.extend(preds.iter().copied().zip(vals));
                self.plan.args.extend(dead.iter().map(|&p| (p, v)));
                v
            }
        };
        self.entry.insert(b, v);
        v
    }

    fn bare(&self, (b, j, _): Edge) -> bool {
        self.cfg.bare[b as usize]
            && self.f.blocks[b as usize].insts[j as usize]
                .overflow_target()
                .is_some()
    }

    fn finish(&mut self) {
        while let Some((b, v)) = self.pending.pop() {
            let cfg = self.cfg;
            for &p in &cfg.preds[b as usize] {
                if !self.cfg.live[p.0 as usize] {
                    self.plan.args.push((p, v));
                    continue;
                }
                if self.bare(p) {
                    self.failed = true;
                    return;
                }
                let arg = match (self.in_region(p.0), b == self.head) {
                    (true, _) => self.read_at(p.0, p.1),
                    (false, true) => {
                        let l = self.fresh();
                        self.plan
                            .before
                            .push((p.0, p.1, self.field.load(l, self.arr)));
                        l
                    }
                    (false, false) => {
                        self.failed = true;
                        return;
                    }
                };
                self.plan.args.push((p, arg));
            }
        }
    }
}

impl Function {
    fn edges(&self) -> (Vec<SmallVec<[Edge; 2]>>, Vec<bool>) {
        let n = self.blocks.len();
        let mut preds: Vec<SmallVec<[Edge; 2]>> = vec![SmallVec::new(); n];
        let mut bare = vec![false; n];
        for (i, b) in self.blocks.iter().enumerate() {
            for (j, inst) in b.insts.iter().enumerate() {
                bare[i] |= inst.overflow_target().is_some();
                for (k, (t, _)) in inst.successors().enumerate() {
                    preds[t.0 as usize].push((i as u32, j as u32, k as u8));
                }
            }
        }
        (preds, bare)
    }

    // Not left to LLVM: the read sits after the loop's first exit, so LICM
    // must speculate it and drops `!dereferenceable`, and the Array's length
    // and buffer behind it stay in the loop. Not another object's ivar: one
    // of a union type may be a smaller class until a test inside the loop.
    fn hoist_self_ivars(
        &mut self,
        preds: &[SmallVec<[Edge; 2]>],
        dom: &Dominators,
        loops_of: &[SmallVec<[u32; 4]>],
    ) -> bool {
        if self.self_class.is_none()
            || self.cont
            || self.closure_bytes.is_some()
            || self.block_arg.is_some()
        {
            return false;
        }
        let Some(&me) = self.blocks.first().and_then(|b| b.params.first()) else {
            return false;
        };
        if self.repr(me) != Repr::Ptr {
            return false;
        }
        let n = self.blocks.len();
        // Not a header field: a runtime call may set the frozen flag.
        let first = size_of::<pleon_abi::Header>() as u32;
        let mut calls = vec![false; n];
        let mut written: Vec<SmallVec<[u32; 2]>> = vec![SmallVec::new(); n];
        let mut any = false;
        for (i, b) in self.blocks.iter().enumerate() {
            if loops_of[i].is_empty() {
                continue;
            }
            for inst in &b.insts {
                match *inst {
                    Inst::IvarSet { offset, .. } => {
                        for &h in &loops_of[i] {
                            written[h as usize].push(offset);
                        }
                    }
                    Inst::CallStatic { .. }
                    | Inst::CallVtable { .. }
                    | Inst::CallIndirect { .. } => {
                        for &h in &loops_of[i] {
                            calls[h as usize] = true;
                        }
                    }
                    // Not every runtime call: a fiber switch or an inspect runs Ruby code.
                    Inst::CallRuntime { func, .. } if !func.keeps_ivars() => {
                        for &h in &loops_of[i] {
                            calls[h as usize] = true;
                        }
                    }
                    Inst::IvarGet { obj, offset, .. } if obj == me && offset >= first => any = true,
                    _ => {}
                }
            }
        }
        if !any {
            return false;
        }
        // Not a header entered from two blocks: the read would need a param.
        let entry = |h: u32| -> Option<u32> {
            let mut outside = (preds[h as usize].iter())
                .map(|p| p.0)
                .filter(|&p| dom.reachable(p) && !loops_of[p as usize].contains(&h));
            let p = outside.next()?;
            outside.all(|q| q == p).then_some(p)
        };
        let mut moves: Vec<(u32, u32, u32)> = Vec::new();
        for (i, b) in self.blocks.iter().enumerate() {
            if loops_of[i].is_empty() || !dom.reachable(i as u32) {
                continue;
            }
            for (j, inst) in b.insts.iter().enumerate() {
                let Inst::IvarGet { obj, offset, .. } = *inst else {
                    continue;
                };
                if obj != me || offset < first {
                    continue;
                }
                let to = (loops_of[i].iter().copied())
                    .filter(|&h| !calls[h as usize] && !written[h as usize].contains(&offset))
                    .filter_map(|h| Some((h, entry(h)?)))
                    .min_by_key(|&(h, _)| dom.enter(h));
                if let Some((_, p)) = to {
                    moves.push((i as u32, j as u32, p));
                }
            }
        }
        if moves.is_empty() {
            return false;
        }
        let mut into: Vec<Vec<Inst>> = vec![Vec::new(); n];
        for &(i, j, p) in moves.iter().rev() {
            let inst = self.blocks[i as usize].insts.remove(j as usize);
            if let Some(d) = inst.dst() {
                self.speculated.insert(d);
            }
            into[p as usize].push(inst);
        }
        for (p, mut hoisted) in into.into_iter().enumerate() {
            if hoisted.is_empty() {
                continue;
            }
            hoisted.reverse();
            let insts = &mut self.blocks[p].insts;
            let at = insts.len() - 1;
            insts.splice(at..at, hoisted);
        }
        true
    }

    // Not only the loads: a block param that every edge feeds a sealed Array holds one too.
    // Not pessimistic: a loop-carried param feeds itself, and starting from none would never prove it.
    fn sealed_values(&self) -> FxHashSet<Value> {
        let mut sealed = self.sealed_arrays.clone();
        if sealed.is_empty() {
            return sealed;
        }
        // Not the entry's params (its callers pass them), nor a param no sealed value reaches.
        let mut feeds: Vec<(Value, Value)> = Vec::new();
        let mut bad: Vec<Value> = Vec::new();
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            for (t, args) in inst.successors() {
                if t.0 == 0 {
                    continue;
                }
                let params = &self.blocks[t.0 as usize].params;
                if params.len() != args.len() {
                    bad.extend(params.iter().copied());
                } else {
                    feeds.extend(params.iter().copied().zip(args.iter().copied()));
                }
            }
        }
        let mut alive: FxHashSet<Value> = (feeds.iter())
            .filter(|(_, a)| sealed.contains(a))
            .map(|&(p, _)| p)
            .collect();
        let mut users: FxHashMap<Value, Vec<Value>> = FxHashMap::default();
        for &(p, a) in &feeds {
            if sealed.contains(&a) {
                continue;
            }
            if alive.contains(&a) {
                users.entry(a).or_default().push(p);
            } else {
                bad.push(p);
            }
        }
        while let Some(p) = bad.pop() {
            if alive.remove(&p) {
                bad.extend(users.get(&p).into_iter().flatten().copied());
            }
        }
        sealed.extend(alive);
        sealed
    }

    // Not left to LLVM: a store slow path in the loop calls the runtime, and the
    // append path writes `len`, so LICM keeps reloading `len` and the buffer
    // before every element access. Ruby code alone decides when they change.
    // The same holds for the frozen bit and a Hash insert.
    pub fn cache_array_headers(&mut self) {
        let n = self.blocks.len();
        let (mut preds, mut bare) = self.edges();
        let succ = Graph::from_edges(
            n,
            (preds.iter().enumerate()).flat_map(|(t, ps)| ps.iter().map(move |p| (p.0, t as u32))),
        );
        let dom = Dominators::cooper_harvey_kennedy(&succ);
        let mut header = vec![false; n];
        let mut loops_of: Vec<SmallVec<[u32; 4]>> = vec![SmallVec::new(); n];
        let mut seen = vec![u32::MAX; n];
        let mut work: Vec<u32> = Vec::new();
        let mut any_loop = false;
        for h in 0..n as u32 {
            let latches: SmallVec<[u32; 2]> = (preds[h as usize].iter())
                .map(|p| p.0)
                .filter(|&p| dom.dominates(h, p))
                .collect();
            if latches.is_empty() {
                continue;
            }
            any_loop = true;
            header[h as usize] = true;
            seen[h as usize] = h;
            loops_of[h as usize].push(h);
            work.clear();
            work.extend(latches);
            while let Some(b) = work.pop() {
                if std::mem::replace(&mut seen[b as usize], h) == h {
                    continue;
                }
                loops_of[b as usize].push(h);
                work.extend(
                    preds[b as usize]
                        .iter()
                        .map(|p| p.0)
                        .filter(|&p| dom.reachable(p)),
                );
            }
        }
        if !any_loop {
            return;
        }
        if self.hoist_self_ivars(&preds, &dom, &loops_of) {
            (preds, bare) = self.edges();
        }
        let mut def = vec![u32::MAX; self.value_reprs.len()];
        for (i, b) in self.blocks.iter().enumerate() {
            for p in &b.params {
                def[p.0 as usize] = i as u32;
            }
            for inst in &b.insts {
                if let Some(d) = inst.dst() {
                    def[d.0 as usize] = i as u32;
                }
            }
        }
        // Not reloaded after a freezing call, as the array fields are: a loop
        // with one keeps testing the header.
        let mut freezes = vec![false; n];
        for (i, b) in self.blocks.iter().enumerate() {
            if b.insts.iter().any(Inst::may_freeze) {
                for &h in &loops_of[i] {
                    freezes[h as usize] = true;
                }
            }
        }
        // Not the innermost loop: an outer header that already holds the
        // array lets the inner header take it from a register, not memory.
        let mut groups: FxHashMap<(Value, u32), Group> = FxHashMap::default();
        for (i, b) in self.blocks.iter().enumerate() {
            if !dom.reachable(i as u32) {
                continue;
            }
            for (j, inst) in b.insts.iter().enumerate() {
                let (arr, len, data, frozen) = match *inst {
                    Inst::Frozen { obj, .. } => (obj, false, false, true),
                    _ => match cached_fields(inst) {
                        Some((arr, len, data)) => (arr, len, data, false),
                        None => continue,
                    },
                };
                let d = def[arr.0 as usize];
                if d == u32::MAX {
                    continue;
                }
                let outer = (loops_of[i].iter().copied())
                    .filter(|&h| h != d && dom.dominates(d, h))
                    .filter(|&h| !(frozen && freezes[h as usize]))
                    .min_by_key(|&h| dom.enter(h));
                if let Some(h) = outer {
                    let g = groups.entry((arr, h)).or_default();
                    g.len |= len;
                    g.data |= data;
                    g.frozen |= frozen;
                    g.ops.push((i as u32, j as u32));
                }
            }
        }
        if groups.is_empty() {
            return;
        }
        // Not for an object this function allocated: it is never nil.
        let fresh: FxHashSet<Value> = (self.blocks.iter().flat_map(|b| &b.insts))
            .filter_map(|inst| match inst {
                Inst::CallRuntime {
                    dst: Some(dst),
                    func:
                        RuntimeFn::ArrayNew
                        | RuntimeFn::ArrayWithCapacity
                        | RuntimeFn::HashNew
                        | RuntimeFn::HashDup,
                    ..
                } => Some(*dst),
                _ => None,
            })
            .collect();
        let clobs: Vec<Vec<(u32, Option<Value>)>> = (self.blocks.iter())
            .map(|b| {
                (b.insts.iter().enumerate())
                    .filter(|(_, inst)| clobbers(inst))
                    .map(|(j, inst)| (j as u32, resized(inst)))
                    .collect()
            })
            .collect();
        // A loop whose frozen bit is cached holds nothing that changes it.
        let unchanged: Vec<Vec<(u32, Option<Value>)>> = vec![Vec::new(); n];
        let sealed = self.sealed_values();
        let cfg = Cfg {
            preds,
            header,
            bare,
            live: (0..n as u32).map(|b| dom.reachable(b)).collect(),
        };
        let mut groups: Vec<_> = groups.into_iter().collect();
        groups.sort_unstable_by_key(|((arr, h), _)| (*h, arr.0));
        let mut rewrites: Vec<(u32, u32, [Option<Value>; 3])> = Vec::new();
        let mut renames: FxHashMap<Value, Value> = FxHashMap::default();
        let mut params: Vec<(u32, Value)> = Vec::new();
        let mut args: Vec<(Edge, Value)> = Vec::new();
        let mut before: Vec<(u32, u32, Inst)> = Vec::new();
        let mut after: Vec<(u32, u32, Inst)> = Vec::new();
        for ((arr, h), group) in groups {
            let Group {
                len,
                data,
                frozen,
                ops,
            } = group;
            let mut plan = Plan {
                first: self.value_reprs.len() as u32,
                reprs: Vec::new(),
                params: Vec::new(),
                args: Vec::new(),
                before: Vec::new(),
                after: Vec::new(),
            };
            let mut reads: Vec<[Option<Value>; 3]> = vec![[None; 3]; ops.len()];
            let mut failed = false;
            let fields = [
                (Field::Len, len),
                (Field::Data, data),
                (Field::Frozen, frozen),
            ];
            for (slot, (field, wanted)) in fields.into_iter().enumerate() {
                if !wanted || failed {
                    continue;
                }
                let mut b = Build {
                    f: self,
                    cfg: &cfg,
                    clob: match field {
                        Field::Len | Field::Data if !sealed.contains(&arr) => &clobs,
                        _ => &unchanged,
                    },
                    // Not a per-array copy of the table: rebuilding it per loop is quadratic.
                    fresh: fresh.contains(&arr).then_some(&fresh),
                    loops_of: &loops_of,
                    head: h,
                    arr,
                    field,
                    plan: &mut plan,
                    entry: FxHashMap::default(),
                    reloads: FxHashMap::default(),
                    pending: Vec::new(),
                    failed: false,
                };
                for (k, &(i, j)) in ops.iter().enumerate() {
                    reads[k][slot] = Some(b.read_at(i, j));
                    b.finish();
                }
                failed |= b.failed;
            }
            if failed {
                continue;
            }
            for r in plan.reprs {
                self.new_value(r);
            }
            params.extend(plan.params);
            args.extend(plan.args);
            before.extend(plan.before);
            after.extend(plan.after);
            for (&(i, j), read) in ops.iter().zip(reads) {
                rewrites.push((i, j, read));
            }
        }
        if rewrites.is_empty() {
            return;
        }
        for (i, j, [len, data, frozen]) in rewrites {
            let inst = &mut self.blocks[i as usize].insts[j as usize];
            match inst {
                Inst::ArrayLen { dst, .. } => {
                    renames.insert(*dst, len.expect("a group names the fields its ops read"));
                    continue;
                }
                Inst::Frozen { dst, .. } => {
                    renames.insert(*dst, frozen.expect("a group names the fields its ops read"));
                    continue;
                }
                Inst::ArrayIndex { len: slot, .. } | Inst::ArrayFetch { len: slot, .. } => {
                    debug_assert!(len.is_some(), "a group names the fields its ops read");
                    *slot = len;
                }
                _ => {}
            }
            match inst {
                Inst::ArrayGet { data: slot, .. }
                | Inst::ArraySet { data: slot, .. }
                | Inst::ArrayFetch { data: slot, .. } => {
                    debug_assert!(data.is_some(), "a group names the fields its ops read");
                    *slot = data;
                }
                _ => {}
            }
        }
        let loads = (before.iter().chain(&after)).filter_map(|(_, _, inst)| match *inst {
            Inst::ArrayLen { dst, arr }
            | Inst::ArrayData { dst, arr }
            | Inst::Frozen { dst, obj: arr }
                if !fresh.contains(&arr) =>
            {
                Some(dst)
            }
            _ => None,
        });
        self.nil_safe.extend(loads);
        for (b, v) in params {
            self.push_param(super::BlockId(b), v);
        }
        for ((b, j, k), v) in args {
            let inst = &mut self.blocks[b as usize].insts[j as usize];
            let mut edges = inst.edges_mut();
            edges[k as usize].1.push(v);
        }
        let mut before_at: Vec<Vec<(u32, Inst)>> = vec![Vec::new(); n];
        let mut after_at: Vec<Vec<(u32, Inst)>> = vec![Vec::new(); n];
        for (b, j, inst) in before {
            before_at[b as usize].push((j, inst));
        }
        for (b, j, inst) in after {
            after_at[b as usize].push((j, inst));
        }
        for (i, block) in self.blocks.iter_mut().enumerate() {
            if before_at[i].is_empty() && after_at[i].is_empty() {
                continue;
            }
            before_at[i].sort_by_key(|&(j, _)| j);
            after_at[i].sort_by_key(|&(j, _)| j);
            let mut pre = std::mem::take(&mut before_at[i]).into_iter().peekable();
            let mut post = std::mem::take(&mut after_at[i]).into_iter().peekable();
            let old = std::mem::take(&mut block.insts);
            let mut out = Vec::with_capacity(old.len() + pre.len() + post.len());
            for (j, inst) in old.into_iter().enumerate() {
                let j = j as u32;
                while let Some((_, x)) = pre.next_if(|(x, _)| *x == j) {
                    out.push(x);
                }
                out.push(inst);
                while let Some((_, x)) = post.next_if(|(x, _)| *x == j) {
                    out.push(x);
                }
            }
            block.insts = out;
        }
        if !renames.is_empty() {
            for block in &mut self.blocks {
                block.insts.retain(|inst| {
                    !matches!(inst, Inst::ArrayLen { dst, .. } | Inst::Frozen { dst, .. }
                        if renames.contains_key(dst))
                });
                for inst in &mut block.insts {
                    inst.for_each_use_mut(|v| {
                        if let Some(&r) = renames.get(v) {
                            *v = r;
                        }
                    });
                }
            }
        }
        debug_assert!(self.validate().is_ok());
    }
}
