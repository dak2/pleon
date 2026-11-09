use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::{SmallVec, smallvec};

use pleon_abi::ELEM_TAGGED;

use super::{BitOp, Boxed, CmpOp, Dominators, Function, Graph, Inst, RuntimeFn, Value};
use crate::types::Repr;

// Not the full i64 range: a length counts bytes or slots in a 48-bit address space.
const MAX_LEN: i64 = (1 << 48) - 1;
const FIX_MIN: i64 = -(1 << 62);
const FIX_MAX: i64 = (1 << 62) - 1;

// Not a range bound: a tagged word's low bit is what makes it a fixnum.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Parity {
    Unreached,
    Even,
    Odd,
    Any,
}

impl Parity {
    fn of(n: i64) -> Self {
        if n & 1 == 0 {
            Parity::Even
        } else {
            Parity::Odd
        }
    }

    fn join(self, o: Parity) -> Parity {
        match (self, o) {
            (Parity::Unreached, x) | (x, Parity::Unreached) => x,
            (a, b) if a == b => a,
            _ => Parity::Any,
        }
    }

    fn known(self) -> Option<bool> {
        match self {
            Parity::Even => Some(false),
            Parity::Odd => Some(true),
            _ => None,
        }
    }

    fn from_bit(odd: Option<bool>) -> Self {
        match odd {
            Some(true) => Parity::Odd,
            Some(false) => Parity::Even,
            None => Parity::Any,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Range {
    lo: i64,
    hi: i64,
}

impl Range {
    const EMPTY: Range = Range {
        lo: i64::MAX,
        hi: i64::MIN,
    };
    const FULL: Range = Range {
        lo: i64::MIN,
        hi: i64::MAX,
    };

    fn new(lo: i64, hi: i64) -> Self {
        Range { lo, hi }
    }

    fn is_empty(self) -> bool {
        self.lo > self.hi
    }

    fn join(self, o: Range) -> Range {
        Range::new(self.lo.min(o.lo), self.hi.max(o.hi))
    }

    fn meet(self, o: Range) -> Range {
        Range::new(self.lo.max(o.lo), self.hi.min(o.hi))
    }

    fn nonneg(self) -> bool {
        self.lo >= 0
    }

    fn fixnum(self) -> bool {
        !self.is_empty() && self.lo >= FIX_MIN && self.hi <= FIX_MAX
    }

    fn truth(self) -> (bool, bool) {
        if self.is_empty() {
            return (false, false);
        }
        (self.lo != 0 || self.hi != 0, self.lo <= 0 && 0 <= self.hi)
    }

    fn clamp(wide: Option<(i128, i128)>) -> Range {
        match wide {
            None => Range::EMPTY,
            Some((lo, hi)) => Range::new(
                lo.clamp(i64::MIN as i128, i64::MAX as i128) as i64,
                hi.clamp(i64::MIN as i128, i64::MAX as i128) as i64,
            ),
        }
    }

    fn corners(a: Range, b: Range, f: impl Fn(i128, i128) -> i128) -> Option<(i128, i128)> {
        if a.is_empty() || b.is_empty() {
            return None;
        }
        let xs = [
            f(a.lo as i128, b.lo as i128),
            f(a.lo as i128, b.hi as i128),
            f(a.hi as i128, b.lo as i128),
            f(a.hi as i128, b.hi as i128),
        ];
        Some((*xs.iter().min()?, *xs.iter().max()?))
    }
}

fn fits(wide: Option<(i128, i128)>) -> bool {
    wide.is_none_or(|(lo, hi)| lo >= i64::MIN as i128 && hi <= i64::MAX as i128)
}

fn floor_div(a: i128, b: i128) -> i128 {
    a.div_euclid(b) - i128::from(b < 0 && a.rem_euclid(b) != 0)
}

fn magnitude(r: Range) -> i128 {
    (r.lo as i128).abs().max((r.hi as i128).abs())
}

fn below_pow2(hi: i64) -> i64 {
    u64::MAX
        .checked_shr((hi as u64).leading_zeros())
        .unwrap_or(0) as i64
}

#[derive(Clone, Copy)]
struct Guard {
    target: u32,
    op: CmpOp,
    a: Value,
    b: Value,
    // Not always the branch's own compare: a fast/slow join passes it as a
    // block param, and it holds only while that edge is the one feasible entry.
    via: Option<(u32, Edge)>,
}

type Edge = (u32, u32, u8);
type Cmp = (CmpOp, Value, Value);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Int(Value),
    Word(Value),
}

fn negate(op: CmpOp) -> Option<CmpOp> {
    Some(match op {
        CmpOp::Eq => CmpOp::Ne,
        CmpOp::Ne => CmpOp::Eq,
        CmpOp::Lt => CmpOp::Ge,
        CmpOp::Le => CmpOp::Gt,
        CmpOp::Gt => CmpOp::Le,
        CmpOp::Ge => CmpOp::Lt,
        CmpOp::Ult => return None,
    })
}

fn compare(op: CmpOp, a: Range, b: Range) -> Range {
    if a.is_empty() || b.is_empty() {
        return Range::EMPTY;
    }
    let decided = match op {
        CmpOp::Lt => (a.hi < b.lo, a.lo >= b.hi),
        CmpOp::Le => (a.hi <= b.lo, a.lo > b.hi),
        CmpOp::Gt => (a.lo > b.hi, a.hi <= b.lo),
        CmpOp::Ge => (a.lo >= b.hi, a.hi < b.lo),
        CmpOp::Eq => (a.lo == a.hi && a == b, a.hi < b.lo || b.hi < a.lo),
        CmpOp::Ne => (a.hi < b.lo || b.hi < a.lo, a.lo == a.hi && a == b),
        CmpOp::Ult if a.nonneg() && b.nonneg() => (a.hi < b.lo, a.lo >= b.hi),
        CmpOp::Ult => (false, false),
    };
    match decided {
        (true, _) => Range::new(1, 1),
        (_, true) => Range::new(0, 0),
        _ => Range::new(0, 1),
    }
}

fn arith_parity(a: Parity, b: Parity) -> Parity {
    match (a.known(), b.known()) {
        _ if a == Parity::Unreached || b == Parity::Unreached => Parity::Unreached,
        (Some(x), Some(y)) => Parity::from_bit(Some(x ^ y)),
        _ => Parity::Any,
    }
}

fn test_chain(defs: &FxHashMap<Value, &Inst>, cond: Value) -> Vec<Value> {
    let Some(&&Inst::ICmp { a, .. }) = defs.get(&cond) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut stack = vec![a];
    while let Some(x) = stack.pop() {
        if let Some(&&Inst::IBit {
            op: BitOp::And,
            a,
            b,
            ..
        }) = defs.get(&x)
        {
            out.push(x);
            stack.extend([a, b]);
        }
    }
    out
}

pub(super) fn fixnum_test(defs: &FxHashMap<Value, &Inst>, cond: Value) -> Option<Vec<Value>> {
    let &&Inst::ICmp {
        op: CmpOp::Ne,
        a,
        b,
        ..
    } = defs.get(&cond)?
    else {
        return None;
    };
    if !matches!(defs.get(&b), Some(&&Inst::ConstInt { val: 0, .. })) {
        return None;
    }
    let mut out = Vec::new();
    let mut stack = vec![a];
    let mut one = false;
    while let Some(x) = stack.pop() {
        match **defs.get(&x)? {
            Inst::IBit {
                op: BitOp::And,
                a,
                b,
                ..
            } => stack.extend([a, b]),
            Inst::ConstInt { val: 1, .. } => one = true,
            Inst::Retag { val, .. } => out.push(val),
            _ => return None,
        }
    }
    (one && !out.is_empty()).then_some(out)
}

// Not every Integer array: one this function allocates and only indexes,
// stores into and grows holds what it stored, so a load from it is a
// fixnum when every store is. Passed anywhere else, a callee may store a
// Bignum.
fn fixnum_arrays(f: &Function) -> (FxHashSet<Value>, Vec<(Value, u32, Value)>) {
    let consts: FxHashMap<Value, i64> = (f.blocks.iter())
        .flat_map(|b| &b.insts)
        .filter_map(|i| match *i {
            Inst::ConstInt { dst, val } => Some((dst, val)),
            _ => None,
        })
        .collect();
    let mut cands: FxHashSet<Value> = (f.blocks.iter())
        .flat_map(|b| &b.insts)
        .filter_map(|i| match i {
            Inst::CallRuntime {
                dst: Some(d),
                func: RuntimeFn::ArrayNew | RuntimeFn::ArrayWithCapacity,
                args,
            } if args.get(1).and_then(|k| consts.get(k)) == Some(&i64::from(ELEM_TAGGED)) => {
                Some(*d)
            }
            _ => None,
        })
        .collect();
    if cands.is_empty() {
        return (cands, Vec::new());
    }
    let mut via: FxHashMap<Value, Value> = FxHashMap::default();
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        match *i {
            Inst::ArrayData { dst, arr } => {
                via.insert(dst, arr);
            }
            Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::ArraySlot,
                ref args,
            } => {
                if let Some(&arr) = args.first() {
                    via.insert(dst, arr);
                }
            }
            _ => {}
        }
    }
    let owner = |v: Value| via.get(&v).copied().unwrap_or(v);
    let mut stores = Vec::new();
    let mut escaped = Vec::new();
    for (b, block) in f.blocks.iter().enumerate() {
        for inst in &block.insts {
            let (held, stored): (SmallVec<[Value; 2]>, Option<(Value, Value)>) = match *inst {
                Inst::ArrayLen { arr, .. }
                | Inst::ArrayGet { arr, .. }
                | Inst::ArrayFetch { arr, .. }
                | Inst::ArrayIndex { arr, .. }
                | Inst::ArrayData { arr, .. }
                | Inst::ArraySetLen { arr, .. } => (smallvec![arr], None),
                Inst::ArraySet { arr, val, .. }
                | Inst::ArrayPush { arr, val }
                | Inst::ArrayInit { arr, val, .. } => (smallvec![arr], Some((arr, val))),
                Inst::DataSet { data, val, .. } => (smallvec![data], Some((data, val))),
                Inst::SlotSet { slot, val } => (smallvec![slot], Some((slot, val))),
                Inst::CallRuntime {
                    func: RuntimeFn::ArraySlot | RuntimeFn::ArrayGrow,
                    ref args,
                    ..
                } => (args.iter().take(1).copied().collect(), None),
                _ => (SmallVec::new(), None),
            };
            if let Some((at, val)) = stored {
                stores.push((owner(at), b as u32, val));
            }
            // Not an escape: the hand-off to `f$cont` never comes back here.
            let handoff = matches!(inst, Inst::Jump { target, .. }
                if matches!(f.blocks[target.0 as usize].insts.first(),
                    Some(Inst::SetSite { site }) if *site == super::SiteId::NONE));
            for u in inst.uses() {
                if !handoff && !held.contains(&u) && cands.contains(&owner(u)) {
                    escaped.push(owner(u));
                }
            }
        }
    }
    for arr in escaped {
        cands.remove(&arr);
    }
    (cands, stores)
}

struct Analysis<'f> {
    f: &'f Function,
    dom: Dominators,
    ranges: Vec<Range>,
    parity: Vec<Parity>,
    reach: Vec<bool>,
    incoming: Vec<Vec<Edge>>,
    guards: Vec<Guard>,
    by_key: FxHashMap<Key, Vec<u32>>,
    keys: FxHashMap<Value, Key>,
    fixed: FxHashMap<Value, Vec<u32>>,
    boxed: FxHashMap<Value, Value>,
    fix_arrays: FxHashSet<Value>,
    thresholds: Vec<i64>,
    bytes: FxHashSet<Value>,
}

impl Analysis<'_> {
    fn tracked(&self, v: Value) -> bool {
        matches!(self.f.repr(v), Repr::I64 | Repr::I8 | Repr::Tagged)
    }

    // Not each `unbox.int` or tag word alone: a local unboxes once per use, and a
    // guard on one use must reach the others.
    fn key(&self, v: Value) -> Key {
        self.keys.get(&v).copied().unwrap_or(Key::Int(v))
    }

    fn range(&self, v: Value) -> Range {
        if self.tracked(v) {
            self.ranges[v.0 as usize]
        } else {
            Range::FULL
        }
    }

    fn par(&self, v: Value) -> Parity {
        if self.tracked(v) {
            self.parity[v.0 as usize]
        } else {
            Parity::Any
        }
    }

    fn feasible(&self, (src, j, k): Edge) -> bool {
        if !self.reach[src as usize] {
            return false;
        }
        let inst = &self.f.blocks[src as usize].insts[j as usize];
        let at = |v| self.at(src, v);
        match *inst {
            Inst::Branch { cond, .. } => {
                let (may_true, may_false) = at(cond).truth();
                if k == 0 { may_true } else { may_false }
            }
            Inst::IAddOvf { a, b, .. } => !fits(Range::corners(at(a), at(b), |x, y| x + y)),
            Inst::ISubOvf { a, b, .. } => !fits(Range::corners(at(a), at(b), |x, y| x - y)),
            Inst::IMulOvf { a, b, .. } => !fits(Range::corners(at(a), at(b), |x, y| x * y)),
            _ => true,
        }
    }

    fn active(&self, g: &Guard) -> bool {
        let Some((block, edge)) = g.via else {
            return true;
        };
        let mut live = self.incoming[block as usize]
            .iter()
            .filter(|&&e| self.feasible(e));
        live.next() == Some(&edge) && live.next().is_none()
    }

    // Not the other operand refined too: one level keeps `at` linear in the guards on `v`.
    fn at(&self, block: u32, v: Value) -> Range {
        let mut r = self.range(v);
        let k = self.key(v);
        if let Key::Int(src) = k
            && let Some(ts) = self.fixed.get(&src)
            && ts.iter().any(|&t| self.dom.dominates(t, block))
        {
            r = r.meet(Range::new(FIX_MIN, FIX_MAX));
        }
        let Some(gs) = self.by_key.get(&k) else {
            return r;
        };
        // Not only the operand itself: a raw counter boxed for the loop test
        // is compared as its tag word `2x + 1`.
        let side = |o: Value| match self.key(o) {
            ko if ko == k => Some(false),
            Key::Word(t) if self.boxed.get(&t).is_some_and(|&x| Key::Int(x) == k) => Some(true),
            _ => None,
        };
        let unword = |c: Range| {
            let lo = (c.lo as i128 - 1).div_euclid(2)
                + i128::from((c.lo as i128 - 1).rem_euclid(2) != 0);
            let hi = (c.hi as i128 - 1).div_euclid(2);
            Range::clamp(Some((lo, hi)))
        };
        for &g in gs {
            let g = &self.guards[g as usize];
            if !self.dom.dominates(g.target, block) || !self.active(g) {
                continue;
            }
            let (ra, rb) = (self.range(g.a), self.range(g.b));
            if let Some(word) = side(g.a) {
                let c = match g.op {
                    CmpOp::Lt => Range::new(i64::MIN, rb.hi.saturating_sub(1)),
                    CmpOp::Le => Range::new(i64::MIN, rb.hi),
                    CmpOp::Gt => Range::new(rb.lo.saturating_add(1), i64::MAX),
                    CmpOp::Ge => Range::new(rb.lo, i64::MAX),
                    CmpOp::Eq => rb,
                    CmpOp::Ult if rb.nonneg() => Range::new(0, rb.hi.saturating_sub(1)),
                    CmpOp::Ne | CmpOp::Ult => Range::FULL,
                };
                r = r.meet(if word { unword(c) } else { c });
            }
            if let Some(word) = side(g.b) {
                let c = match g.op {
                    CmpOp::Lt => Range::new(ra.lo.saturating_add(1), i64::MAX),
                    CmpOp::Le => Range::new(ra.lo, i64::MAX),
                    CmpOp::Gt => Range::new(i64::MIN, ra.hi.saturating_sub(1)),
                    CmpOp::Ge => Range::new(i64::MIN, ra.hi),
                    CmpOp::Eq => ra,
                    CmpOp::Ne | CmpOp::Ult => Range::FULL,
                };
                r = r.meet(if word { unword(c) } else { c });
            }
        }
        r
    }

    fn eval(&self, block: u32, inst: &Inst) -> (Range, Parity) {
        let at = |v| self.at(block, v);
        let any = |r: Range| {
            let p = if r.is_empty() {
                Parity::Unreached
            } else if r.lo == r.hi {
                Parity::of(r.lo)
            } else {
                Parity::Any
            };
            (r, p)
        };
        match *inst {
            Inst::ConstInt { val, .. } => any(Range::new(val, val)),
            Inst::ConstBool { val, .. } => any(Range::new(val as i64, val as i64)),
            Inst::IAddNsw { a, b, .. } | Inst::IAddOvf { a, b, .. } => (
                Range::clamp(Range::corners(at(a), at(b), |x, y| x + y)),
                arith_parity(self.par(a), self.par(b)),
            ),
            Inst::ISubNsw { a, b, .. } | Inst::ISubOvf { a, b, .. } => (
                Range::clamp(Range::corners(at(a), at(b), |x, y| x - y)),
                arith_parity(self.par(a), self.par(b)),
            ),
            Inst::IMulNsw { a, b, .. } | Inst::IMulOvf { a, b, .. } => {
                let (pa, pb) = (self.par(a), self.par(b));
                let p = match (pa.known(), pb.known()) {
                    _ if pa == Parity::Unreached || pb == Parity::Unreached => Parity::Unreached,
                    (Some(false), _) | (_, Some(false)) => Parity::Even,
                    (Some(true), Some(true)) => Parity::Odd,
                    _ => Parity::Any,
                };
                (Range::clamp(Range::corners(at(a), at(b), |x, y| x * y)), p)
            }
            Inst::IDivOvf { a, b, .. } => {
                let (ra, rb) = (at(a), at(b));
                any(if rb.lo > 0 || rb.hi < 0 {
                    Range::clamp(Range::corners(ra, rb, floor_div))
                } else if ra.is_empty() || rb.is_empty() {
                    Range::EMPTY
                } else {
                    let m = magnitude(ra);
                    Range::clamp(Some((-m, m)))
                })
            }
            Inst::IMod { a, b, .. } => {
                let (ra, rb) = (at(a), at(b));
                any(if ra.is_empty() || rb.is_empty() {
                    Range::EMPTY
                } else if rb.lo > 0 {
                    let hi = rb.hi - 1;
                    Range::new(0, if ra.nonneg() { hi.min(ra.hi) } else { hi })
                } else if rb.hi < 0 {
                    let lo = rb.lo + 1;
                    Range::new(if ra.hi <= 0 { lo.max(ra.lo) } else { lo }, 0)
                } else {
                    let m = magnitude(rb) - 1;
                    Range::clamp(Some((-m, m)))
                })
            }
            Inst::IBit { op, a, b, .. } => {
                let (ra, rb) = (at(a), at(b));
                if ra.is_empty() || rb.is_empty() {
                    return (Range::EMPTY, Parity::Unreached);
                }
                let (pa, pb) = (self.par(a).known(), self.par(b).known());
                let one = Range::new(1, 1);
                let r = match op {
                    BitOp::And if ra == one && pb.is_some() || rb == one && pa.is_some() => {
                        let odd = if ra == one { pb } else { pa };
                        let bit = i64::from(odd == Some(true));
                        Range::new(bit, bit)
                    }
                    BitOp::And if ra.nonneg() && rb.nonneg() => Range::new(0, ra.hi.min(rb.hi)),
                    BitOp::And if ra.nonneg() => Range::new(0, ra.hi),
                    BitOp::And if rb.nonneg() => Range::new(0, rb.hi),
                    BitOp::Or | BitOp::Xor if ra.nonneg() && rb.nonneg() => {
                        Range::new(0, below_pow2(ra.hi.max(rb.hi)))
                    }
                    _ => Range::FULL,
                };
                let p = match op {
                    BitOp::And => match (pa, pb) {
                        (Some(false), _) | (_, Some(false)) => Some(false),
                        (Some(true), Some(true)) => Some(true),
                        _ => None,
                    },
                    BitOp::Or => match (pa, pb) {
                        (Some(true), _) | (_, Some(true)) => Some(true),
                        (Some(false), Some(false)) => Some(false),
                        _ => None,
                    },
                    BitOp::Xor => pa.zip(pb).map(|(x, y)| x ^ y),
                };
                (r, Parity::from_bit(p))
            }
            Inst::IShift {
                left: false, a, b, ..
            } => {
                let (ra, rb) = (at(a), at(b));
                any(match rb {
                    _ if ra.is_empty() || rb.is_empty() => Range::EMPTY,
                    Range { lo, hi } if lo == hi && (0..64).contains(&lo) => {
                        Range::new(ra.lo >> lo, ra.hi >> lo)
                    }
                    _ => Range::FULL,
                })
            }
            Inst::ICmp { op, a, b, .. } => any(compare(op, at(a), at(b))),
            Inst::BNot { a, .. } => {
                let r = at(a);
                any(if r.is_empty() {
                    r
                } else {
                    Range::new(1 - r.hi.min(1), 1 - r.lo.max(0))
                })
            }
            Inst::Select { a, b, .. } => (at(a).join(at(b)), self.par(a).join(self.par(b))),
            Inst::Retag { dst, val } => {
                let (to, from) = (self.f.repr(dst), self.f.repr(val));
                let r = at(val);
                match (to, from, self.par(val)) {
                    _ if r.is_empty() => (Range::EMPTY, Parity::Unreached),
                    (Repr::I64, Repr::Tagged, _) if r.fixnum() => {
                        (Range::new(2 * r.lo + 1, 2 * r.hi + 1), Parity::Odd)
                    }
                    (Repr::Tagged, Repr::I64, Parity::Odd) => any(Range::new(
                        r.lo.saturating_sub(1) >> 1,
                        r.hi.saturating_sub(1) >> 1,
                    )),
                    _ => (Range::FULL, Parity::Any),
                }
            }
            Inst::Box {
                val,
                from: Boxed::Int,
                ..
            } => any(at(val)),
            Inst::Unbox {
                val,
                to: Boxed::Int,
                ..
            } if self.bytes.contains(&val) => any(Range::new(0, 255)),
            Inst::Unbox {
                val,
                to: Boxed::Int,
                ..
            } => any(at(val)),
            Inst::ArrayGet { arr, .. } | Inst::ArrayFetch { arr, .. }
                if self.fix_arrays.contains(&arr) =>
            {
                (Range::new(FIX_MIN, FIX_MAX), Parity::Any)
            }
            Inst::ArrayLen { .. } | Inst::HashLen { .. } => any(Range::new(0, MAX_LEN)),
            Inst::CallRuntime { func, .. } => any(match func {
                RuntimeFn::StrLength | RuntimeFn::StrBytesize => Range::new(0, MAX_LEN),
                RuntimeFn::StrGetbyteFetch => Range::new(0, 255),
                _ => Range::FULL,
            }),
            _ => (Range::FULL, Parity::Any),
        }
    }

    fn widen(&self, old: Range, new: Range) -> Range {
        if old.is_empty() {
            return new;
        }
        let lo = if new.lo < old.lo {
            let i = self.thresholds.partition_point(|&t| t <= new.lo);
            self.thresholds[i.saturating_sub(1)]
        } else {
            old.lo
        };
        let hi = if new.hi > old.hi {
            let i = self.thresholds.partition_point(|&t| t < new.hi);
            self.thresholds[i.min(self.thresholds.len() - 1)]
        } else {
            old.hi
        };
        Range::new(lo, hi)
    }

    fn param_in(&self, b: u32, i: usize) -> (Range, Parity) {
        let mut acc = (Range::EMPTY, Parity::Unreached);
        for &(src, j, k) in &self.incoming[b as usize] {
            if !self.feasible((src, j, k)) {
                continue;
            }
            let inst = &self.f.blocks[src as usize].insts[j as usize];
            if let Some(&arg) = inst
                .successors()
                .nth(k as usize)
                .and_then(|(_, a)| a.get(i))
            {
                acc = (acc.0.join(self.at(src, arg)), acc.1.join(self.par(arg)));
            }
        }
        acc
    }

    fn pass(&mut self, order: &[u32], header: &[bool], widen: bool) -> bool {
        let mut changed = false;
        for &b in order {
            if b != 0 && !self.reach[b as usize] {
                let entered = self.incoming[b as usize].iter().any(|&e| self.feasible(e));
                if !entered {
                    continue;
                }
                self.reach[b as usize] = true;
                changed = true;
            }
            let f = self.f;
            let block = &f.blocks[b as usize];
            if b != 0 {
                for (i, &p) in block.params.iter().enumerate() {
                    if !self.tracked(p) {
                        continue;
                    }
                    let (new, par) = self.param_in(b, i);
                    let (old, old_par) = (self.ranges[p.0 as usize], self.parity[p.0 as usize]);
                    let next = if widen && header[b as usize] {
                        self.widen(old, old.join(new))
                    } else if widen {
                        old.join(new)
                    } else {
                        new
                    };
                    let par = if widen { old_par.join(par) } else { par };
                    changed |= next != old || par != old_par;
                    self.ranges[p.0 as usize] = next;
                    self.parity[p.0 as usize] = par;
                }
            }
            for inst in &block.insts {
                let Some(dst) = inst.dst().filter(|&d| self.tracked(d)) else {
                    continue;
                };
                let (new, par) = self.eval(b, inst);
                let (old, old_par) = (self.ranges[dst.0 as usize], self.parity[dst.0 as usize]);
                let next = if widen { old.join(new) } else { new };
                let par = if widen { old_par.join(par) } else { par };
                changed |= next != old || par != old_par;
                self.ranges[dst.0 as usize] = next;
                self.parity[dst.0 as usize] = par;
            }
        }
        changed
    }
}

impl Function {
    // Not LLVM's job: it cannot see that a loop bound is a length or that `% n`
    // bounds an accumulator, so an `ovf` op it keeps also blocks vectorizing,
    // and a fixnum test it keeps leaves a collecting call in the loop.
    pub(super) fn eliminate_checks(&mut self) {
        let n = self.blocks.len();
        let edges = || {
            self.blocks.iter().enumerate().flat_map(|(i, b)| {
                (b.insts.iter().flat_map(|inst| inst.successors()))
                    .map(move |(t, _)| (i as u32, t.0))
            })
        };
        let checks = |i: &Inst| {
            matches!(
                i,
                Inst::IAddOvf { .. } | Inst::ISubOvf { .. } | Inst::IMulOvf { .. }
            ) || matches!(i, Inst::Retag { dst, .. } if self.repr(*dst) == Repr::Tagged)
        };
        if !self.blocks.iter().flat_map(|b| &b.insts).any(checks) {
            return;
        }
        let succ = Graph::from_edges(n, edges());
        let order = super::reverse_postorder(&succ);
        let dom = Dominators::cooper_harvey_kennedy(&succ);
        let mut entries = vec![0u32; n];
        for (_, t) in edges() {
            entries[t as usize] += 1;
        }
        let mut incoming: Vec<Vec<Edge>> = vec![Vec::new(); n];
        let mut header = vec![false; n];
        for (i, b) in self.blocks.iter().enumerate() {
            for (j, inst) in b.insts.iter().enumerate() {
                for (k, (t, _)) in inst.successors().enumerate() {
                    incoming[t.0 as usize].push((i as u32, j as u32, k as u8));
                    header[t.0 as usize] |= dom.dominates(t.0, i as u32);
                }
            }
        }
        let defs: FxHashMap<Value, Cmp> = (self.blocks.iter())
            .flat_map(|b| &b.insts)
            .filter_map(|inst| match *inst {
                Inst::ICmp { dst, op, a, b } if self.repr(a) == Repr::I64 => {
                    Some((dst, (op, a, b)))
                }
                _ => None,
            })
            .collect();
        let all: FxHashMap<Value, &Inst> = (self.blocks.iter())
            .flat_map(|b| &b.insts)
            .filter_map(|i| Some((i.dst()?, i)))
            .collect();
        let mut foldable: FxHashSet<Value> = FxHashSet::default();
        let mut fixed: FxHashMap<Value, Vec<u32>> = FxHashMap::default();
        for b in &self.blocks {
            if let Some(Inst::Branch { cond, then_, else_ }) = b.insts.last()
                && then_.0 != else_.0
                && entries[then_.0.0 as usize] == 1
                && let Some(vs) = fixnum_test(&all, *cond)
            {
                // Not every tested value: refining params, array loads and
                // arithmetic too reshapes code LLVM had already proven
                // (fannkuch +7%, matmul keeps its slow paths once inlined).
                let entering = |v: Value| {
                    matches!(
                        all.get(&v),
                        Some(
                            Inst::CallStatic { .. }
                                | Inst::CallVtable { .. }
                                | Inst::IvarGet { .. }
                        )
                    )
                };
                let loaded = |v: &Value| {
                    matches!(
                        all.get(v),
                        Some(
                            Inst::IvarGet { .. }
                                | Inst::CallStatic { .. }
                                | Inst::CallVtable { .. }
                        )
                    )
                };
                if vs.iter().any(loaded) {
                    foldable.extend(test_chain(&all, *cond));
                }
                for v in vs
                    .into_iter()
                    .filter(|&v| self.repr(v) == Repr::Tagged && entering(v))
                {
                    fixed.entry(v).or_default().push(then_.0.0);
                }
            }
        }
        let mut guards = Vec::new();
        for (p, b) in self.blocks.iter().enumerate() {
            let Some(Inst::Branch { cond, then_, else_ }) = b.insts.last() else {
                continue;
            };
            if then_.0 == else_.0 {
                continue;
            }
            let mut cmps: Vec<(Cmp, Option<(u32, Edge)>)> = Vec::new();
            if let Some(&c) = defs.get(cond) {
                cmps.push((c, None));
            } else if let Some(i) = b.params.iter().position(|v| v == cond) {
                for &e in &incoming[p] {
                    let inst = &self.blocks[e.0 as usize].insts[e.1 as usize];
                    let arg = inst
                        .successors()
                        .nth(e.2 as usize)
                        .and_then(|(_, a)| a.get(i));
                    if let Some(&c) = arg.and_then(|a| defs.get(a)) {
                        cmps.push((c, Some((p as u32, e))));
                    }
                }
            }
            for ((op, a, b), via) in cmps {
                for (target, op) in [(then_.0, Some(op)), (else_.0, negate(op))] {
                    if let Some(op) = op
                        && entries[target.0 as usize] == 1
                    {
                        guards.push(Guard {
                            target: target.0,
                            op,
                            a,
                            b,
                            via,
                        });
                    }
                }
            }
        }
        let keys: FxHashMap<Value, Key> = (self.blocks.iter())
            .flat_map(|b| &b.insts)
            .filter_map(|inst| match *inst {
                Inst::Unbox {
                    dst,
                    val,
                    to: Boxed::Int,
                } => Some((dst, Key::Int(val))),
                Inst::Retag { dst, val }
                    if self.repr(dst) == Repr::I64 && self.repr(val) == Repr::Tagged =>
                {
                    Some((dst, Key::Word(val)))
                }
                _ => None,
            })
            .collect();
        let key = |v: Value| keys.get(&v).copied().unwrap_or(Key::Int(v));
        let boxed: FxHashMap<Value, Value> = match crate::types::int_promote() {
            true => (self.blocks.iter())
                .flat_map(|b| &b.insts)
                .filter_map(|inst| match *inst {
                    Inst::Box {
                        dst,
                        val,
                        from: Boxed::Int,
                    } => Some((dst, val)),
                    _ => None,
                })
                .collect(),
            false => FxHashMap::default(),
        };
        let mut by_key: FxHashMap<Key, Vec<u32>> = FxHashMap::default();
        for (i, g) in guards.iter().enumerate() {
            let mut ks = vec![key(g.a), key(g.b)];
            for k in [key(g.a), key(g.b)] {
                if let Key::Word(t) = k
                    && let Some(&x) = boxed.get(&t)
                {
                    ks.push(Key::Int(x));
                }
            }
            ks.dedup();
            for k in ks {
                let list = by_key.entry(k).or_default();
                if list.last() != Some(&(i as u32)) {
                    list.push(i as u32);
                }
            }
        }
        let mut thresholds: Vec<i64> = (self.blocks.iter())
            .flat_map(|b| &b.insts)
            .filter_map(|inst| match *inst {
                Inst::ConstInt { val, .. } => Some(val),
                _ => None,
            })
            .chain([
                i64::MIN,
                FIX_MIN,
                -(1 << 31),
                -1,
                0,
                1,
                (1 << 31) - 1,
                MAX_LEN,
                FIX_MAX,
                i64::MAX,
            ])
            .collect();
        thresholds.sort_unstable();
        thresholds.dedup();

        let bytes = (self.blocks.iter())
            .flat_map(|b| &b.insts)
            .filter_map(|inst| match *inst {
                Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrGetbyte,
                    ..
                } => Some(dst),
                _ => None,
            })
            .collect();
        let (fix_arrays, stores) = fixnum_arrays(self);
        let values = self.value_reprs.len();
        let mut reach = vec![false; n];
        reach[0] = true;
        let mut cx = Analysis {
            f: self,
            dom,
            ranges: vec![Range::EMPTY; values],
            parity: vec![Parity::Unreached; values],
            reach,
            incoming,
            guards,
            by_key,
            keys,
            fixed,
            boxed,
            fix_arrays,
            thresholds,
            bytes,
        };
        loop {
            cx.ranges.fill(Range::EMPTY);
            cx.parity.fill(Parity::Unreached);
            cx.reach.fill(false);
            cx.reach[0] = true;
            for &p in &self.blocks[0].params {
                let fixnum = self.assume_fixnum.contains(&p);
                cx.ranges[p.0 as usize] = match fixnum {
                    true => Range::new(FIX_MIN, FIX_MAX),
                    false => Range::FULL,
                };
                cx.parity[p.0 as usize] = Parity::Any;
            }
            while cx.pass(&order, &header, true) {}
            cx.pass(&order, &header, false);
            let bad: Vec<Value> = (stores.iter())
                .filter(|&&(arr, b, v)| {
                    cx.fix_arrays.contains(&arr) && cx.reach[b as usize] && !cx.at(b, v).fixnum()
                })
                .map(|&(arr, ..)| arr)
                .collect();
            if bad.is_empty() {
                break;
            }
            for arr in bad {
                cx.fix_arrays.remove(&arr);
            }
        }

        let mut rewrites: Vec<(usize, usize, Inst)> = Vec::new();
        let mut nuw = Vec::new();
        let mut fixnums = Vec::new();
        for (i, b) in self.blocks.iter().enumerate() {
            if !cx.reach[i] {
                continue;
            }
            for (j, inst) in b.insts.iter().enumerate() {
                let at = |v| cx.at(i as u32, v);
                let edge = (i as u32, j as u32, 0);
                // Not left to LLVM: it cannot see that a tag word is odd, so a
                // fixnum test that ANDs a proven fixnum into a loaded value stays
                // loop-variant. Not every chain: with params left, matmul's
                // inlined slow paths stayed (2.8 -> 5.2 ms).
                let known = |d: Value| {
                    let r = cx.range(d);
                    (r.lo == r.hi).then_some(r.lo)
                };
                let rewrite = match *inst {
                    Inst::IBit { dst, .. }
                        if foldable.contains(&dst)
                            && let Some(val) = known(dst) =>
                    {
                        Some(Inst::ConstInt { dst, val })
                    }
                    Inst::IAddOvf { dst, a, b, .. } if !cx.feasible(edge) => {
                        Some(Inst::IAddNsw { dst, a, b })
                    }
                    Inst::ISubOvf { dst, a, b, .. } if !cx.feasible(edge) => {
                        Some(Inst::ISubNsw { dst, a, b })
                    }
                    Inst::IMulOvf { dst, a, b, .. } if !cx.feasible(edge) => {
                        Some(Inst::IMulNsw { dst, a, b })
                    }
                    Inst::Branch {
                        ref then_,
                        ref else_,
                        ..
                    } => match (cx.feasible(edge), cx.feasible((i as u32, j as u32, 1))) {
                        (true, false) => Some(Inst::Jump {
                            target: then_.0,
                            args: then_.1.clone(),
                        }),
                        (false, true) => Some(Inst::Jump {
                            target: else_.0,
                            args: else_.1.clone(),
                        }),
                        _ => None,
                    },
                    _ => None,
                };
                let nsw = match rewrite.as_ref().unwrap_or(inst) {
                    &(Inst::IAddNsw { dst, a, b }
                    | Inst::ISubNsw { dst, a, b }
                    | Inst::IMulNsw { dst, a, b }) => Some((dst, a, b)),
                    _ => None,
                };
                if let Some((dst, a, b)) = nsw
                    && at(a).nonneg()
                    && at(b).nonneg()
                    && cx.range(dst).nonneg()
                {
                    nuw.push(dst);
                }
                if let Some(dst) = inst.dst()
                    && self.repr(dst) == Repr::Tagged
                    && cx.range(dst).fixnum()
                {
                    fixnums.push(dst);
                }
                if let Some(r) = rewrite {
                    rewrites.push((i, j, r));
                }
            }
            for &p in &b.params {
                if self.repr(p) == Repr::Tagged && cx.range(p).fixnum() {
                    fixnums.push(p);
                }
            }
        }
        for (i, j, inst) in rewrites {
            self.blocks[i].insts[j] = inst;
        }
        self.nuw.extend(nuw);
        self.fixnums.extend(fixnums);
    }
}
