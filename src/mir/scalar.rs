use rustc_hash::{FxHashMap, FxHashSet};

use super::{Args, BlockId, Dominators, Function, Graph, Inst, Repr, RuntimeFn, Test, Value};

#[derive(Clone)]
enum Summary {
    Reader(u32),
    Writer(u32),
    Init(Vec<(u32, Source)>),
}

#[derive(Clone)]
enum Source {
    Param(usize),
    // Not a value of the callee: these instructions are copied into the caller.
    Consts(Vec<Copied>, Value, Repr),
}

#[derive(Clone)]
struct Copied {
    inst: Inst,
    repr: Option<Repr>,
    fixnum: bool,
}

enum Use<'a> {
    Read(u32, Value),
    Drop,
    Write(u32, Value, Option<Value>),
    Init(&'a [(u32, Source)], &'a [Value]),
    Fold,
}

fn classify<'a>(inst: &'a Inst, obj: Value, summaries: &'a [Option<Summary>]) -> Option<Use<'a>> {
    match inst {
        Inst::IvarGet {
            dst,
            obj: o,
            offset,
        } if *o == obj => Some(Use::Read(*offset, *dst)),
        Inst::IvarSet {
            obj: o,
            offset,
            val,
        } if *o == obj && *val != obj => Some(Use::Write(*offset, *val, None)),
        Inst::ClassOf { obj: o, .. } if *o == obj => Some(Use::Fold),
        Inst::IsNil { val, .. } if *val == obj => Some(Use::Fold),
        Inst::Test {
            val,
            test: Test::Class(..) | Test::ObjClass(..) | Test::Truthy,
            ..
        } if *val == obj => Some(Use::Fold),
        Inst::CallStatic { dst, func, args } if args.first() == Some(&obj) => {
            if args.iter().filter(|&&a| a == obj).count() != 1 {
                return None;
            }
            match summaries.get(func.0 as usize)?.as_ref()? {
                Summary::Reader(off) => Some(match dst {
                    Some(d) => Use::Read(*off, *d),
                    None => Use::Drop,
                }),
                Summary::Writer(off) => Some(Use::Write(*off, *args.get(1)?, *dst)),
                Summary::Init(stores)
                    if dst.is_none()
                        && stores.iter().all(|(_, src)| match src {
                            Source::Param(k) => *k < args.len(),
                            Source::Consts(..) => true,
                        }) =>
                {
                    Some(Use::Init(stores, args))
                }
                Summary::Init(_) => None,
            }
        }
        _ => None,
    }
}

fn is_const_def(inst: &Inst) -> bool {
    matches!(
        inst,
        Inst::ConstInt { .. }
            | Inst::ConstBool { .. }
            | Inst::ConstFloat { .. }
            | Inst::ConstNil { .. }
            | Inst::ConstSym { .. }
            | Inst::ConstStr { .. }
            | Inst::Retag { .. }
            | Inst::CallRuntime {
                func: RuntimeFn::StrLit,
                ..
            }
    )
}

fn summarize(f: &Function) -> Option<Summary> {
    let [block] = &f.blocks[..] else {
        return None;
    };
    let this = *block.params.first()?;
    if f.repr(this) != Repr::Ptr {
        return None;
    }
    let param = |v: Value| block.params.iter().position(|&p| p == v);
    match &block.insts[..] {
        [
            Inst::IvarGet { dst, obj, offset },
            Inst::Return { value: Some(r) },
        ] if *obj == this && r == dst => return Some(Summary::Reader(*offset)),
        [Inst::IvarSet { obj, offset, val }, Inst::Return { value }]
            if *obj == this
                && block.params.len() == 2
                && param(*val) == Some(1)
                && value.is_none_or(|r| r == *val) =>
        {
            return Some(Summary::Writer(*offset));
        }
        _ => {}
    }
    let (last, body) = block.insts.split_last()?;
    if !matches!(last, Inst::Return { value: None }) {
        return None;
    }
    let defs: FxHashMap<Value, &Inst> = (body.iter())
        .filter(|i| is_const_def(i))
        .filter_map(|i| Some((i.dst()?, i)))
        .collect();
    let mut stores = Vec::new();
    for inst in body {
        match *inst {
            Inst::IvarSet { obj, offset, val } if obj == this => {
                let src = match param(val) {
                    Some(0) => return None,
                    Some(k) => Source::Param(k),
                    None => {
                        let chain = const_chain(f, &defs, val)?;
                        Source::Consts(chain, val, f.repr(val))
                    }
                };
                stores.push((offset, src));
            }
            Inst::SetSite { .. } => {}
            ref i if is_const_def(i) && !uses_param(i, &block.params) => {}
            _ => return None,
        }
    }
    Some(Summary::Init(stores))
}

fn uses_param(inst: &Inst, params: &[Value]) -> bool {
    let mut hit = false;
    inst.for_each_use(|u| hit |= params.contains(&u));
    hit
}

fn const_chain(f: &Function, defs: &FxHashMap<Value, &Inst>, v: Value) -> Option<Vec<Copied>> {
    fn walk(
        f: &Function,
        defs: &FxHashMap<Value, &Inst>,
        v: Value,
        seen: &mut FxHashSet<Value>,
        out: &mut Vec<Copied>,
    ) -> Option<()> {
        if !seen.insert(v) {
            return Some(());
        }
        let inst = *defs.get(&v)?;
        let mut ok = true;
        inst.for_each_use(|u| ok &= walk(f, defs, u, seen, out).is_some());
        ok.then_some(())?;
        let dst = inst.dst();
        out.push(Copied {
            inst: inst.clone(),
            repr: dst.map(|d| f.repr(d)),
            fixnum: dst.is_some_and(|d| f.fixnums.contains(&d)),
        });
        Some(())
    }
    let mut out = Vec::new();
    walk(f, defs, v, &mut FxHashSet::default(), &mut out)?;
    Some(out)
}

struct Plan {
    fields: Vec<(u32, Repr)>,
    phis: Vec<(u32, Vec<u32>)>,
}

struct Cx {
    dom: Dominators,
    preds: Vec<Vec<u32>>,
    frontier: Vec<Vec<u32>>,
    users: Vec<Vec<u32>>,
}

impl Cx {
    fn users_of(&mut self, v: Value) -> Vec<u32> {
        let Some(list) = self.users.get_mut(v.0 as usize) else {
            return Vec::new();
        };
        list.sort_unstable();
        list.dedup();
        list.clone()
    }

    fn add_user(&mut self, v: Value, block: u32) {
        if self.users.len() <= v.0 as usize {
            self.users.resize(v.0 as usize + 1, Vec::new());
        }
        self.users[v.0 as usize].push(block);
    }
}

type Fields = FxHashMap<u32, Value>;

// Not left to LLVM: an object live across a second allocation gets a GC
// root, and the root's store into the published frame keeps the object.
pub(super) fn replace_objects(funcs: &mut [Function]) {
    let summaries: Vec<Option<Summary>> = funcs.iter().map(summarize).collect();
    for f in funcs.iter_mut() {
        f.replace_objects(&summaries);
    }
}

impl Function {
    fn candidates(&self) -> Vec<(usize, Value, u32)> {
        let consts: FxHashMap<Value, i64> = (self.blocks.iter())
            .flat_map(|b| &b.insts)
            .filter_map(|i| match *i {
                Inst::ConstInt { dst, val } => Some((dst, val)),
                _ => None,
            })
            .collect();
        let mut cands = Vec::new();
        for (bi, b) in self.blocks.iter().enumerate() {
            for inst in &b.insts {
                if let Inst::CallRuntime {
                    dst: Some(obj),
                    func: RuntimeFn::Alloc,
                    args,
                } = inst
                    && let Some(class) = (args.get(1))
                        .and_then(|a| consts.get(a))
                        .and_then(|&c| u32::try_from(c).ok())
                    && class >= pleon_abi::FIRST_USER_CLASS
                {
                    cands.push((bi, *obj, class));
                }
            }
        }
        cands
    }

    fn context(&self) -> Cx {
        let n = self.blocks.len();
        let edges: Vec<(u32, u32)> = (self.blocks.iter().enumerate())
            .flat_map(|(i, b)| {
                (b.insts.iter().flat_map(|inst| inst.successors()))
                    .map(move |(t, _)| (i as u32, t.0))
            })
            .collect();
        let dom = Dominators::cooper_harvey_kennedy(&Graph::from_edges(n, edges.iter().copied()));
        let mut preds: Vec<Vec<u32>> = vec![Vec::new(); n];
        for &(from, to) in &edges {
            let list = &mut preds[to as usize];
            if dom.reachable(from) && !list.contains(&from) {
                list.push(from);
            }
        }
        let mut frontier: Vec<Vec<u32>> = vec![Vec::new(); n];
        for (b, list) in preds.iter().enumerate() {
            if list.len() < 2 || !dom.reachable(b as u32) {
                continue;
            }
            for &p in list {
                let mut runner = p;
                while runner != dom.idom[b] {
                    if frontier[runner as usize].last() != Some(&(b as u32)) {
                        frontier[runner as usize].push(b as u32);
                    }
                    runner = dom.idom[runner as usize];
                }
            }
        }
        let mut users: Vec<Vec<u32>> = vec![Vec::new(); self.value_reprs.len()];
        for (bi, b) in self.blocks.iter().enumerate() {
            for inst in &b.insts {
                inst.for_each_use(|u| {
                    let list = &mut users[u.0 as usize];
                    if list.last() != Some(&(bi as u32)) {
                        list.push(bi as u32);
                    }
                });
            }
        }
        Cx {
            dom,
            preds,
            frontier,
            users,
        }
    }

    fn replace_objects(&mut self, summaries: &[Option<Summary>]) {
        let cands = self.candidates();
        if cands.is_empty() {
            return;
        }
        let mut cx = self.context();
        let mut replaced = false;
        for (block, obj, class) in cands {
            let Some(at) = (self.blocks[block].insts.iter()).position(|i| i.dst() == Some(obj))
            else {
                continue;
            };
            let Some(plan) = self.stays_local(&mut cx, block, at, obj, summaries) else {
                continue;
            };
            let mut renames = FxHashMap::default();
            self.replace(
                &mut cx,
                block,
                at,
                obj,
                class,
                &plan,
                summaries,
                &mut renames,
            );
            // Not batched: a value stored into this object's field is now used
            // only through these renames, and the next candidate must see them.
            self.rename(&mut cx, &renames);
            replaced = true;
        }
        debug_assert!(
            !replaced || self.validate().is_ok(),
            "{:?}",
            self.validate()
        );
    }

    fn rename(&mut self, cx: &mut Cx, renames: &FxHashMap<Value, Value>) {
        if renames.is_empty() {
            return;
        }
        let resolve = |mut v: Value| {
            while let Some(&r) = renames.get(&v) {
                v = r;
            }
            v
        };
        let mut touched: Vec<u32> = renames
            .keys()
            .flat_map(|k| cx.users.get(k.0 as usize).into_iter().flatten().copied())
            .collect();
        touched.sort_unstable();
        touched.dedup();
        for bi in touched {
            for inst in &mut self.blocks[bi as usize].insts {
                inst.for_each_use_mut(|v| *v = resolve(*v));
            }
        }
        for &from in renames.keys() {
            let moved = std::mem::take(&mut cx.users[from.0 as usize]);
            let to = resolve(from);
            for bi in moved {
                cx.add_user(to, bi);
            }
        }
    }

    // Not every use: only the ones a fresh object can answer without its
    // memory, and writes only before a block's first exit into the region,
    // where other blocks read what the block's end holds.
    fn stays_local(
        &self,
        cx: &mut Cx,
        block: usize,
        at: usize,
        obj: Value,
        summaries: &[Option<Summary>],
    ) -> Option<Plan> {
        let home = block as u32;
        let users = cx.users_of(obj);
        let mut fields: Vec<(u32, Repr)> = Vec::new();
        let mut field = |off: u32, r: Repr| -> bool {
            if matches!(r, Repr::Tuple(_)) {
                return false;
            }
            match fields.iter().find(|(o, _)| *o == off) {
                Some(&(_, known)) => known == r,
                None => {
                    fields.push((off, r));
                    true
                }
            }
        };
        let mut read: FxHashSet<u32> = FxHashSet::default();
        let mut written: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
        for &bi in &users {
            if !cx.dom.dominates(home, bi) {
                return None;
            }
            let insts = &self.blocks[bi as usize].insts;
            let first = if bi == home { at + 1 } else { 0 };
            let exit = (insts.iter().enumerate().skip(first))
                .find(|(_, i)| {
                    (i.overflow_target())
                        .is_some_and(|t| t.0 != home && cx.dom.dominates(home, t.0))
                })
                .map_or(usize::MAX, |(j, _)| j);
            for (j, inst) in insts.iter().enumerate() {
                let mut uses = 0;
                inst.for_each_use(|u| uses += usize::from(u == obj));
                if uses == 0 {
                    continue;
                }
                let writes_here = j >= first && j < exit;
                let mut note = |off: u32| {
                    let list = written.entry(off).or_default();
                    if list.last() != Some(&bi) {
                        list.push(bi);
                    }
                };
                let ok = match classify(inst, obj, summaries) {
                    Some(Use::Read(off, dst)) => {
                        read.insert(off);
                        field(off, self.repr(dst))
                    }
                    Some(Use::Write(off, val, _)) => {
                        let ok = writes_here && field(off, self.repr(val));
                        note(off);
                        ok
                    }
                    Some(Use::Init(stores, args)) => {
                        stores.iter().for_each(|(off, _)| note(*off));
                        writes_here
                            && stores.iter().all(|(off, src)| match src {
                                Source::Param(k) => field(*off, self.repr(args[*k])),
                                Source::Consts(_, _, r) => field(*off, *r),
                            })
                    }
                    Some(Use::Drop | Use::Fold) => true,
                    None => false,
                };
                if !ok {
                    return None;
                }
            }
        }
        let mut phis: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
        for (&off, blocks) in &written {
            if !read.contains(&off) {
                continue;
            }
            let mut work: Vec<u32> = blocks.iter().copied().filter(|&b| b != home).collect();
            let mut placed: FxHashSet<u32> = FxHashSet::default();
            while let Some(x) = work.pop() {
                for &y in &cx.frontier[x as usize] {
                    if y != home && cx.dom.dominates(home, y) && placed.insert(y) {
                        phis.entry(y).or_default().push(off);
                        work.push(y);
                    }
                }
            }
        }
        for (&t, offs) in phis.iter_mut() {
            offs.sort_unstable();
            let target = BlockId(t);
            // Not an edge that can carry arguments: an overflow exit has none.
            if (cx.preds[t as usize].iter()).any(|&p| {
                self.blocks[p as usize]
                    .insts
                    .iter()
                    .any(|i| i.overflow_target() == Some(target))
            }) {
                return None;
            }
        }
        let mut phis: Vec<(u32, Vec<u32>)> = phis.into_iter().collect();
        phis.sort_unstable();
        Some(Plan { fields, phis })
    }

    fn zero(&mut self, repr: Repr) -> (Value, Inst) {
        let dst = self.new_value(repr);
        let inst = match repr {
            Repr::Tagged | Repr::Ptr => Inst::ConstNil { dst },
            Repr::F64 => Inst::ConstFloat { dst, val: 0.0 },
            Repr::I8 => Inst::ConstBool { dst, val: false },
            _ => Inst::ConstInt { dst, val: 0 },
        };
        (dst, inst)
    }

    fn copy_consts(
        &mut self,
        chain: &[Copied],
        result: Value,
        map: &mut FxHashMap<Value, Value>,
        out: &mut Vec<Inst>,
    ) -> Value {
        for c in chain {
            if c.inst.dst().is_some_and(|d| map.contains_key(&d)) {
                continue;
            }
            let mut inst = c.inst.clone();
            inst.for_each_use_mut(|v| *v = map[v]);
            if let (Some(d), Some(repr)) = (inst.dst_mut(), c.repr) {
                let new = self.new_value(repr);
                map.insert(*d, new);
                *d = new;
                if c.fixnum {
                    self.fixnums.insert(new);
                }
            }
            out.push(inst);
        }
        map[&result]
    }

    // Not an answer for a read whose object is gone: it is the field's word.
    fn folded(inst: &Inst, class: u32) -> Option<Inst> {
        let constant = |dst, val: bool| Some(Inst::ConstBool { dst, val });
        match *inst {
            Inst::ClassOf { dst, .. } => Some(Inst::ConstInt {
                dst,
                val: i64::from(class),
            }),
            Inst::IsNil { dst, .. } => constant(dst, false),
            Inst::Test {
                dst,
                test: Test::Class(lo, hi) | Test::ObjClass(lo, hi),
                ..
            } => constant(dst, (lo..hi).contains(&class)),
            Inst::Test { dst, .. } => constant(dst, true),
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rewrite(
        &mut self,
        insts: impl Iterator<Item = Inst>,
        obj: Value,
        class: u32,
        cur: &mut Fields,
        summaries: &[Option<Summary>],
        renames: &mut FxHashMap<Value, Value>,
        out: &mut Vec<Inst>,
    ) {
        // Not kept: a summarized callee cannot raise, so its check has no cause.
        let mut consumed = false;
        for inst in insts {
            let call = matches!(inst, Inst::CallStatic { .. });
            match classify(&inst, obj, summaries) {
                Some(Use::Read(off, dst)) => {
                    renames.insert(dst, cur[&off]);
                    consumed = call;
                }
                Some(Use::Drop) => consumed = call,
                Some(Use::Write(off, val, dst)) => {
                    cur.insert(off, val);
                    if let Some(d) = dst {
                        renames.insert(d, val);
                    }
                    consumed = call;
                }
                Some(Use::Init(stores, args)) => {
                    let mut copied = FxHashMap::default();
                    for (off, src) in stores {
                        let v = match src {
                            Source::Param(k) => args[*k],
                            Source::Consts(chain, result, _) => {
                                self.copy_consts(chain, *result, &mut copied, out)
                            }
                        };
                        cur.insert(*off, v);
                    }
                    consumed = true;
                }
                Some(Use::Fold) => {
                    out.extend(Self::folded(&inst, class));
                    consumed = false;
                }
                None => match inst {
                    Inst::ExcPending { dst } if consumed => {
                        out.push(Inst::ConstBool { dst, val: false });
                        consumed = false;
                    }
                    Inst::SetSite { .. } => out.push(inst),
                    _ => {
                        consumed = false;
                        out.push(inst);
                    }
                },
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn replace(
        &mut self,
        cx: &mut Cx,
        block: usize,
        at: usize,
        obj: Value,
        class: u32,
        plan: &Plan,
        summaries: &[Option<Summary>],
        renames: &mut FxHashMap<Value, Value>,
    ) {
        let home = block as u32;
        let mut params: FxHashMap<u32, Vec<(u32, Value)>> = FxHashMap::default();
        for (t, offs) in &plan.phis {
            for &off in offs {
                let repr = plan
                    .fields
                    .iter()
                    .find(|(o, _)| *o == off)
                    .expect("a field")
                    .1;
                let v = self.new_value(repr);
                self.push_param(BlockId(*t), v);
                params.entry(*t).or_default().push((off, v));
            }
        }
        let mut order: Vec<u32> = cx.users_of(obj);
        order.push(home);
        for (t, _) in &plan.phis {
            order.push(*t);
            order.extend(&cx.preds[*t as usize]);
        }
        order.sort_unstable_by_key(|&b| cx.dom.enter[b as usize]);
        order.dedup();
        let mut exits: FxHashMap<u32, Fields> = FxHashMap::default();
        for bi in order {
            let mut cur: Fields = if bi == home {
                FxHashMap::default()
            } else {
                let mut up = cx.dom.idom[bi as usize];
                while !exits.contains_key(&up) {
                    up = cx.dom.idom[up as usize];
                }
                exits[&up].clone()
            };
            for &(off, v) in params.get(&bi).into_iter().flatten() {
                cur.insert(off, v);
            }
            let old = std::mem::take(&mut self.blocks[bi as usize].insts);
            if bi == home {
                let mut out = Vec::with_capacity(old.len() + plan.fields.len());
                let mut old = old.into_iter();
                out.extend(old.by_ref().take(at));
                old.next();
                for &(off, repr) in &plan.fields {
                    let (v, inst) = self.zero(repr);
                    out.push(inst);
                    cur.insert(off, v);
                }
                self.rewrite(old, obj, class, &mut cur, summaries, renames, &mut out);
                self.blocks[bi as usize].insts = out;
            } else if cx.users[obj.0 as usize].contains(&bi) {
                let mut out = Vec::with_capacity(old.len());
                self.rewrite(
                    old.into_iter(),
                    obj,
                    class,
                    &mut cur,
                    summaries,
                    renames,
                    &mut out,
                );
                self.blocks[bi as usize].insts = out;
            } else {
                self.blocks[bi as usize].insts = old;
            }
            exits.insert(bi, cur);
        }
        let mut added: Vec<(Value, u32)> = Vec::new();
        for (t, vals) in &params {
            for &p in &cx.preds[*t as usize] {
                let exit = &exits[&p];
                let mut pushed = Vec::new();
                let mut feed = |args: &mut Args| {
                    for (off, _) in vals {
                        args.push(exit[off]);
                        pushed.push(exit[off]);
                    }
                };
                match self.blocks[p as usize].insts.last_mut() {
                    Some(Inst::Jump { target, args }) if target.0 == *t => feed(args),
                    Some(Inst::Branch { then_, else_, .. }) => {
                        if then_.0.0 == *t {
                            feed(&mut then_.1);
                        }
                        if else_.0.0 == *t {
                            feed(&mut else_.1);
                        }
                    }
                    _ => {}
                }
                added.extend(pushed.into_iter().map(|v| (v, p)));
            }
        }
        for (v, p) in added {
            cx.add_user(v, p);
        }
    }
}
