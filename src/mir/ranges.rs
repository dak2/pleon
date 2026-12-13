use std::sync::OnceLock;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::{SmallVec, smallvec};

use pleon_abi::ELEM_TAGGED;

use super::{BitOp, BlockId, Boxed, CmpOp, Dominators, Function, Graph, Inst, RuntimeFn, Value};
use crate::types::Repr;

// Not the full i64 range: a length counts bytes or slots in a 48-bit address space.
const MAX_LEN: i64 = (1 << 48) - 1;
const LANDMARKS: [i64; 10] = [
    i64::MIN,
    pleon_abi::FIXNUM_MIN,
    -(1 << 31),
    -1,
    0,
    1,
    (1 << 31) - 1,
    MAX_LEN,
    pleon_abi::FIXNUM_MAX,
    i64::MAX,
];
const _: () = {
    let mut i = 1;
    while i < LANDMARKS.len() {
        assert!(LANDMARKS[i - 1] < LANDMARKS[i]);
        i += 1;
    }
};
const WIDEN_STEPS: u8 = 3;
// Not a pass count: one nested loop legitimately re-visits its body many times,
// so the safety bound scales with the blocks visited.
const VISITS_PER_BLOCK: u64 = 128;
const ADD: fn(i128, i128) -> i128 = |x, y| x + y;
const SUB: fn(i128, i128) -> i128 = |x, y| x - y;
const MUL: fn(i128, i128) -> i128 = |x, y| x * y;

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
        !self.is_empty() && self.lo >= pleon_abi::FIXNUM_MIN && self.hi <= pleon_abi::FIXNUM_MAX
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Key {
    Int(Value),
    Word(Value),
}

impl Key {
    fn slot(self) -> usize {
        match self {
            Key::Int(v) => v.0 as usize * 2,
            Key::Word(v) => v.0 as usize * 2 + 1,
        }
    }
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

#[derive(Default)]
struct Rewrites {
    proven: Vec<(usize, usize, Inst)>,
    nuw: Vec<Value>,
    nonneg_index: Vec<Value>,
    plain_rem: Vec<Value>,
    below_div: Vec<Value>,
    fixnums: Vec<Value>,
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

pub(super) fn fixnum_test(
    defs: &FxHashMap<Value, &Inst>,
    cond: Value,
    mut ands: Option<&mut Vec<Value>>,
) -> Option<Vec<Value>> {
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
    let mut stack: SmallVec<[Value; 4]> = smallvec![a];
    let mut one = false;
    while let Some(x) = stack.pop() {
        match **defs.get(&x)? {
            Inst::IBit {
                dst,
                op: BitOp::And,
                a,
                b,
            } => {
                if let Some(ands) = ands.as_deref_mut() {
                    ands.push(dst);
                }
                stack.extend([a, b]);
            }
            Inst::ConstInt { val: 1, .. } => one = true,
            Inst::Retag { val, .. } => out.push(val),
            _ => return None,
        }
    }
    (one && !out.is_empty()).then_some(out)
}

// Not an array passed to another function: a callee may store a Bignum.
type FixArrays = (FxHashSet<Value>, Vec<(Value, u32, Value)>, FxHashSet<Value>);

fn fixnum_arrays(f: &Function) -> FixArrays {
    let news: Vec<(Value, Value)> = (f.blocks.iter())
        .flat_map(|b| &b.insts)
        .filter_map(|i| match *i {
            Inst::CallRuntime {
                dst: Some(d),
                func: RuntimeFn::ArrayNew | RuntimeFn::ArrayWithCapacity,
                ref args,
            } => Some((d, *args.get(1)?)),
            _ => None,
        })
        .collect();
    if news.is_empty() {
        return Default::default();
    }
    let mut consts: FxHashMap<Value, i64> = FxHashMap::default();
    let mut via: FxHashMap<Value, Value> = FxHashMap::default();
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        match *i {
            Inst::ConstInt { dst, val } => {
                consts.insert(dst, val);
            }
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
    let mut cands: FxHashSet<Value> = (news.iter())
        .filter(|(_, k)| consts.get(k) == Some(&i64::from(ELEM_TAGGED)))
        .map(|&(d, _)| d)
        .collect();
    if cands.is_empty() {
        return Default::default();
    }
    let owner = |v: Value| via.get(&v).copied().unwrap_or(v);
    let mut stores = Vec::new();
    let mut escaped = Vec::new();
    let mut slotted = FxHashSet::default();
    for (b, block) in f.blocks.iter().enumerate() {
        for inst in &block.insts {
            if let Inst::CallRuntime {
                func: RuntimeFn::ArraySlot,
                ref args,
                ..
            } = *inst
                && let Some(&arr) = args.first()
            {
                slotted.insert(owner(arr));
            }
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
                // Not held when it pads: the runtime fills the gap with nil.
                Inst::CallRuntime {
                    func: RuntimeFn::ArraySlot,
                    ref args,
                    ..
                } if args.get(2).and_then(|p| consts.get(p)) != Some(&0) => (SmallVec::new(), None),
                Inst::CallRuntime {
                    func: RuntimeFn::ArraySlot | RuntimeFn::ArrayGrow,
                    ref args,
                    ..
                } => (args.iter().take(1).copied().collect(), None),
                _ => (SmallVec::new(), None),
            };
            if let Some((at, val)) = stored
                && cands.contains(&owner(at))
            {
                // Not left to the solver: such a store is bad in every pass, and each
                // dropped candidate would restart the fixpoint.
                let never_fixnum = !matches!(f.repr(val), Repr::I64 | Repr::I8 | Repr::Tagged)
                    || consts.get(&val).is_some_and(|c| {
                        !(pleon_abi::FIXNUM_MIN..=pleon_abi::FIXNUM_MAX).contains(c)
                    });
                match never_fixnum {
                    true => escaped.push(owner(at)),
                    false => stores.push((owner(at), b as u32, val)),
                }
            }
            let handoff = match inst {
                Inst::Jump { target, .. } => f.handoff_blocks.contains(target),
                Inst::CallStatic { func, .. } => f.handoff == Some(*func) || f.holes == Some(*func),
                _ => false,
            };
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
    let holeless = (cands.iter())
        .filter(|a| !slotted.contains(a))
        .copied()
        .collect();
    (cands, stores, holeless)
}

struct Analysis<'f> {
    f: &'f Function,
    dom: Dominators,
    ranges: Vec<Range>,
    parity: Vec<Parity>,
    reach: Vec<bool>,
    incoming: Vec<Vec<(Edge, &'f [Value])>>,
    guards: Vec<Guard>,
    forest: Vec<Vec<(u32, u32)>>,
    keys: Vec<Key>,
    fixed: FxHashMap<Value, Vec<u32>>,
    foldable: FxHashSet<Value>,
    fix_arrays: FxHashSet<Value>,
    holeless: FxHashSet<Value>,
    thresholds: Vec<i64>,
    bytes: FxHashSet<Value>,
    order: Vec<u32>,
    header: Vec<bool>,
    widen_at: Vec<bool>,
    wto: Vec<(u32, u32)>,
    frames: Vec<Frame>,
    steps: Vec<u8>,
    visits: u64,
    caps: FxHashMap<Value, Range>,
}

struct Frame {
    head: u32,
    end: u32,
    cur: bool,
    any: bool,
}

impl Analysis<'_> {
    fn tracked(&self, v: Value) -> bool {
        matches!(self.f.repr(v), Repr::I64 | Repr::I8 | Repr::Tagged)
    }

    // Not each `unbox.int` or tag word alone: a local unboxes once per use, and a
    // guard on one use must reach the others.
    fn key(&self, v: Value) -> Key {
        self.keys[v.0 as usize]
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

    fn feasible(&self, edge: Edge) -> bool {
        self.feasible_via(edge, true)
    }

    fn feasible_via(&self, (src, j, k): Edge, via: bool) -> bool {
        if !self.reach[src as usize] {
            return false;
        }
        let inst = &self.f.blocks[src as usize].insts[j as usize];
        let at = |v| self.at_via(src, v, via);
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
        let mut live = (self.incoming[block as usize].iter())
            .map(|&(e, _)| e)
            .filter(|&e| self.feasible_via(e, false));
        live.next() == Some(edge) && live.next().is_none()
    }

    // Not the other operand refined too: one level keeps `at` linear in the guards on `v`.
    fn at(&self, block: u32, v: Value) -> Range {
        self.at_via(block, v, true)
    }

    // Not `active` guards inside `active`: they would recurse through loop back
    // edges, and ignoring them only widens a range.
    fn at_via(&self, block: u32, v: Value, via: bool) -> Range {
        let mut r = self.range(v);
        let k = self.key(v);
        if let Key::Int(src) = k
            && let Some(ts) = self.fixed.get(&src)
            && ts.iter().any(|&t| self.dom.dominates(t, block))
        {
            r = r.meet(Range::new(pleon_abi::FIXNUM_MIN, pleon_abi::FIXNUM_MAX));
        }
        let list = &self.forest[k.slot()];
        let end = match self.dom.reachable(block) {
            true => {
                let e = self.dom.enter(block);
                list.partition_point(|&(g, _)| self.dom.enter(self.guards[g as usize].target) <= e)
            }
            false => 0,
        };
        let mut next = end;
        while next > 0 {
            let (g, parent) = list[next - 1];
            next = if parent == u32::MAX {
                0
            } else {
                parent as usize + 1
            };
            let g = &self.guards[g as usize];
            if !self.dom.dominates(g.target, block) || g.via.is_some() && !(via && self.active(g)) {
                continue;
            }
            let (ra, rb) = (self.range(g.a), self.range(g.b));
            if k == self.key(g.a) {
                r = r.meet(match g.op {
                    CmpOp::Lt => Range::new(i64::MIN, rb.hi.saturating_sub(1)),
                    CmpOp::Le => Range::new(i64::MIN, rb.hi),
                    CmpOp::Gt => Range::new(rb.lo.saturating_add(1), i64::MAX),
                    CmpOp::Ge => Range::new(rb.lo, i64::MAX),
                    CmpOp::Eq => rb,
                    CmpOp::Ult if rb.nonneg() => Range::new(0, rb.hi.saturating_sub(1)),
                    CmpOp::Ne | CmpOp::Ult => Range::FULL,
                });
            }
            if k == self.key(g.b) {
                r = r.meet(match g.op {
                    CmpOp::Lt => Range::new(ra.lo.saturating_add(1), i64::MAX),
                    CmpOp::Le => Range::new(ra.lo, i64::MAX),
                    CmpOp::Gt => Range::new(i64::MIN, ra.hi.saturating_sub(1)),
                    CmpOp::Ge => Range::new(i64::MIN, ra.hi),
                    CmpOp::Eq => ra,
                    CmpOp::Ne | CmpOp::Ult => Range::FULL,
                });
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
        if let Some(&(lo, hi)) = inst.dst().and_then(|d| self.f.known.get(&d)) {
            return any(Range::new(lo, hi));
        }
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
            Inst::IBit { dst, op, a, b } => {
                let (ra, rb) = (at(a), at(b));
                if ra.is_empty() || rb.is_empty() {
                    return (Range::EMPTY, Parity::Unreached);
                }
                if ra.lo == ra.hi && rb.lo == rb.hi {
                    let (x, y) = (ra.lo, rb.lo);
                    let r = match op {
                        BitOp::And => x & y,
                        BitOp::Or => x | y,
                        BitOp::Xor => x ^ y,
                        BitOp::Sar if (0..64).contains(&y) => x >> y,
                        BitOp::Sar => return (Range::FULL, Parity::Any),
                    };
                    return any(Range::new(r, r));
                }
                let (pa, pb) = (self.par(a).known(), self.par(b).known());
                let one = Range::new(1, 1);
                // Not a power-of-two hull: a tag word's xor or or with 1
                // moves it by at most one, and widening it loses the next add.
                let (other, po) = if rb == one { (ra, pa) } else { (rb, pb) };
                let tagging = ra == one || rb == one;
                let r = match op {
                    BitOp::Xor if tagging && po.is_some() => {
                        let d = if po == Some(true) { -1 } else { 1 };
                        Range::clamp(Some((other.lo as i128 + d, other.hi as i128 + d)))
                    }
                    BitOp::Xor if tagging => {
                        Range::clamp(Some((other.lo as i128 - 1, other.hi as i128 + 1)))
                    }
                    BitOp::Or if tagging => {
                        let lo = other.lo as i128 + i128::from(po == Some(false));
                        Range::clamp(Some((lo, other.hi as i128 + i128::from(po != Some(true)))))
                    }
                    BitOp::And if ra == one && pb.is_some() || rb == one && pa.is_some() => {
                        let odd = if ra == one { pb } else { pa };
                        let bit = i64::from(odd == Some(true));
                        Range::new(bit, bit)
                    }
                    BitOp::And if ra.nonneg() && rb.nonneg() => {
                        let lo = i64::from(pa == Some(true) && pb == Some(true));
                        Range::new(lo, ra.hi.min(rb.hi))
                    }
                    BitOp::And if ra.nonneg() => Range::new(0, ra.hi),
                    BitOp::And if rb.nonneg() => Range::new(0, rb.hi),
                    BitOp::Or | BitOp::Xor if ra.nonneg() && rb.nonneg() => {
                        Range::new(0, below_pow2(ra.hi.max(rb.hi)))
                    }
                    BitOp::Sar => sar_range(ra, rb),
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
                    BitOp::Xor if self.f.untag_xors.contains(&dst) => Some(true),
                    BitOp::Xor => pa.zip(pb).map(|(x, y)| x ^ y),
                    BitOp::Sar => None,
                };
                (r, Parity::from_bit(p))
            }
            // Not FULL: a result that reaches here took no overflow exit, and
            // every exit-free path of codegen leaves a value that tags.
            Inst::IShift { left, a, b, .. } => {
                let (ra, rb) = (at(a), at(b));
                let fix = Range::new(pleon_abi::FIXNUM_MIN, pleon_abi::FIXNUM_MAX);
                any(if ra.is_empty() || rb.is_empty() {
                    Range::EMPTY
                } else if rb.lo >= 0 && left {
                    match rb.hi < 63 {
                        true => {
                            let c = [ra.lo, ra.hi]
                                .into_iter()
                                .flat_map(|x| [rb.lo, rb.hi].map(|n| i128::from(x) << n));
                            let (lo, hi) = (c.clone().min().unwrap(), c.max().unwrap());
                            Range::clamp(Some((lo, hi))).meet(fix)
                        }
                        false => fix,
                    }
                } else if rb.lo >= 0 {
                    sar_range(ra, Range::new(rb.lo.min(63), rb.hi.min(63)))
                } else if ra.fixnum() {
                    fix
                } else {
                    Range::FULL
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
            Inst::Select { cond, a, b, .. } => match at(cond) {
                Range { lo: 1, hi: 1 } => (at(a), self.par(a)),
                Range { lo: 0, hi: 0 } => (at(b), self.par(b)),
                _ => (at(a).join(at(b)), self.par(a).join(self.par(b))),
            },
            Inst::Retag { dst, val } => {
                let (to, from) = (self.f.repr(dst), self.f.repr(val));
                let r = at(val);
                match (to, from, self.par(val)) {
                    _ if r.is_empty() => (Range::EMPTY, Parity::Unreached),
                    (Repr::I64, Repr::Tagged, _) if r.fixnum() => {
                        (Range::new(2 * r.lo + 1, 2 * r.hi + 1), Parity::Odd)
                    }
                    (Repr::Tagged, Repr::I64, Parity::Odd) => {
                        any(Range::new(r.lo >> 1, r.hi.saturating_sub(1) >> 1))
                    }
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
            Inst::IsHole { dst, .. } if self.holeless.contains(&dst) => any(Range::new(0, 0)),
            Inst::ArrayGet { arr, .. } | Inst::ArrayFetch { arr, .. }
                if self.fix_arrays.contains(&arr) =>
            {
                (
                    Range::new(pleon_abi::FIXNUM_MIN, pleon_abi::FIXNUM_MAX),
                    Parity::Any,
                )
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

    fn widen(&self, old: Range, new: Range, coarse: bool) -> Range {
        if old.is_empty() {
            return new;
        }
        let thresholds = if coarse {
            &LANDMARKS[..]
        } else {
            &self.thresholds
        };
        let lo = if new.lo < old.lo {
            let i = thresholds.partition_point(|&t| t <= new.lo);
            thresholds[i.saturating_sub(1)]
        } else {
            old.lo
        };
        let hi = if new.hi > old.hi {
            let i = thresholds.partition_point(|&t| t < new.hi);
            thresholds[i.min(thresholds.len() - 1)]
        } else {
            old.hi
        };
        Range::new(lo, hi)
    }

    fn param_in(&self, block: u32, index: usize) -> (Range, Parity) {
        let mut acc = (Range::EMPTY, Parity::Unreached);
        for &(edge, args) in &self.incoming[block as usize] {
            if !self.feasible(edge) {
                continue;
            }
            if let Some(&arg) = args.get(index) {
                acc = (acc.0.join(self.at(edge.0, arg)), acc.1.join(self.par(arg)));
            }
        }
        acc
    }

    fn pass(&mut self, widen: bool) -> bool {
        let mut changed = false;
        for k in 0..self.order.len() {
            changed |= self.visit(k, widen);
        }
        changed
    }

    fn visit(&mut self, k: usize, widen: bool) -> bool {
        self.visits += 1;
        let f = self.f;
        let mut changed = false;
        let b = self.order[k];
        if b != 0 && !self.reach[b as usize] {
            let entered = (self.incoming[b as usize].iter()).any(|&(e, _)| self.feasible(e));
            if !entered {
                return false;
            }
            self.reach[b as usize] = true;
            changed = true;
        }
        let block = &f.blocks[b as usize];
        if b != 0 {
            for (i, &p) in block.params.iter().enumerate() {
                if !self.tracked(p) {
                    continue;
                }
                let (new, par) = self.param_in(b, i);
                let (old, old_par) = (self.ranges[p.0 as usize], self.parity[p.0 as usize]);
                let next = if widen && self.widen_at[b as usize] {
                    let step = self.steps[p.0 as usize];
                    let w = self.widen(old, old.join(new), step >= WIDEN_STEPS);
                    if w != old && !old.is_empty() {
                        self.steps[p.0 as usize] = step.saturating_add(1);
                    }
                    w
                } else if widen {
                    old.join(new)
                } else {
                    new
                };
                let next = match self.caps.get(&p) {
                    Some(&cap) => next.meet(cap),
                    None => next,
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
        changed
    }

    fn stabilize(&mut self, budget: u64) -> bool {
        let wto = std::mem::take(&mut self.wto);
        let mut frames = std::mem::take(&mut self.frames);
        frames.clear();
        let mut k = 0;
        let done = loop {
            if let Some(fr) = frames.last_mut()
                && fr.end as usize == k
            {
                if fr.cur && self.visits <= budget {
                    let head = fr.head as usize;
                    let c = self.visit(wto[head].0 as usize, true);
                    let fr = frames.last_mut().unwrap();
                    fr.cur = c;
                    fr.any |= c;
                    if c {
                        k = head + 1;
                    }
                } else {
                    let fr = frames.pop().unwrap();
                    if let Some(parent) = frames.last_mut() {
                        parent.cur |= fr.any;
                        parent.any |= fr.any;
                    }
                }
                continue;
            }
            if self.visits > budget {
                break false;
            }
            let Some(&(pos, end)) = wto.get(k) else {
                break true;
            };
            let c = self.visit(pos as usize, true);
            match (end, frames.last_mut()) {
                (0, Some(fr)) => {
                    fr.cur |= c;
                    fr.any |= c;
                }
                (0, None) => {}
                _ => frames.push(Frame {
                    head: k as u32,
                    end,
                    cur: c,
                    any: c,
                }),
            }
            k += 1;
        };
        self.wto = wto;
        self.frames = frames;
        done
    }

    fn reset(&mut self) {
        self.ranges.fill(Range::EMPTY);
        self.parity.fill(Parity::Unreached);
        self.reach.fill(false);
    }

    fn seed_entry(&mut self) {
        self.reach[0] = true;
        for &p in &self.f.blocks[0].params {
            let fixnum = self.f.assume_fixnum.contains(&p);
            self.ranges[p.0 as usize] = match fixnum {
                true => Range::new(pleon_abi::FIXNUM_MIN, pleon_abi::FIXNUM_MAX),
                false => Range::FULL,
            };
            self.parity[p.0 as usize] = Parity::Any;
        }
    }

    // Not unbounded: an analysis that stopped converging would hang the build,
    // and a function that gives up keeps every check it has.
    fn solve(&mut self) -> bool {
        self.steps.fill(0);
        self.visits = 0;
        let budget = VISITS_PER_BLOCK * self.order.len() as u64;
        if !self.stabilize(budget) || self.visits > budget {
            self.give_up();
            return false;
        }
        debug_assert!(!self.pass(true));
        self.pass(false);
        true
    }

    fn give_up(&self) {
        static LOG: OnceLock<bool> = OnceLock::new();
        if *LOG.get_or_init(|| std::env::var_os("PLEON_RANGE_LOG").is_some()) {
            eprintln!(
                "range analysis gave up: fn {} blocks={} visits={}",
                self.f.name,
                self.order.len(),
                self.visits
            );
        }
    }

    fn rewrites(&self) -> Rewrites {
        let mut out = Rewrites::default();
        for (i, block) in self.f.blocks.iter().enumerate() {
            if !self.reach[i] {
                continue;
            }
            let at = |v| self.at(i as u32, v);
            for (j, inst) in block.insts.iter().enumerate() {
                if let Some(dst) = inst.dst()
                    && self.f.repr(dst) == Repr::Tagged
                    && self.range(dst).fixnum()
                {
                    out.fixnums.push(dst);
                }
                let (dst, a, b, nsw, op) = match *inst {
                    // Not left to LLVM: it cannot see that a tag word is odd, so a
                    // fixnum test that ANDs a proven fixnum into a loaded value stays
                    // loop-variant. Not every chain: with params left, matmul's
                    // inlined slow paths stayed (2.8 -> 5.2 ms).
                    Inst::IBit {
                        dst,
                        op: BitOp::And,
                        a,
                        b,
                    } if self.foldable.contains(&dst) => {
                        let r = self.range(dst);
                        let bit = |v| {
                            let r = at(v);
                            !r.is_empty() && r.lo >= 0 && r.hi <= 1
                        };
                        let odd = |v| self.par(v) == Parity::Odd;
                        if r.lo == r.hi {
                            out.proven.push((i, j, Inst::ConstInt { dst, val: r.lo }));
                        } else if let Some(k) = (odd(a) && bit(b))
                            .then_some(b)
                            .or_else(|| (odd(b) && bit(a)).then_some(a))
                        {
                            out.proven.push((
                                i,
                                j,
                                Inst::IBit {
                                    dst,
                                    op: BitOp::And,
                                    a: k,
                                    b: k,
                                },
                            ));
                        }
                        continue;
                    }
                    Inst::IBit { .. } => continue,
                    Inst::ArrayFetch { dst, index, .. } | Inst::ArrayIndex { dst, index, .. } => {
                        if at(index).nonneg() {
                            out.nonneg_index.push(dst);
                        }
                        continue;
                    }
                    Inst::IAddNsw { dst, a, b } => (dst, a, b, None, ADD),
                    Inst::ISubNsw { dst, a, b } => (dst, a, b, None, SUB),
                    Inst::IMulNsw { dst, a, b } => (dst, a, b, None, MUL),
                    Inst::IAddOvf { dst, a, b, .. } => {
                        (dst, a, b, Some(Inst::IAddNsw { dst, a, b }), ADD)
                    }
                    Inst::ISubOvf { dst, a, b, .. } => {
                        (dst, a, b, Some(Inst::ISubNsw { dst, a, b }), SUB)
                    }
                    Inst::IMulOvf { dst, a, b, .. } => {
                        (dst, a, b, Some(Inst::IMulNsw { dst, a, b }), MUL)
                    }
                    Inst::IShift {
                        dst,
                        left,
                        a,
                        b,
                        on_ovf,
                        in_width: false,
                    } => {
                        let rb = at(b);
                        let width = if left { 63 } else { 64 };
                        if !rb.is_empty() && rb.lo >= 0 && rb.hi < width {
                            let proven = if left {
                                Inst::IShift {
                                    dst,
                                    left,
                                    a,
                                    b,
                                    on_ovf,
                                    in_width: true,
                                }
                            } else {
                                Inst::IBit {
                                    dst,
                                    op: BitOp::Sar,
                                    a,
                                    b,
                                }
                            };
                            out.proven.push((i, j, proven));
                        }
                        continue;
                    }
                    Inst::IMod { dst, a, b } => {
                        if at(b).lo > 0 && at(a).nonneg() {
                            out.plain_rem.push(dst);
                        } else if at(b).nonneg() {
                            out.below_div.push(dst);
                        }
                        continue;
                    }
                    Inst::Branch {
                        ref then_,
                        ref else_,
                        ..
                    } => {
                        let edge = |k| (i as u32, j as u32, k);
                        let taken = match (self.feasible(edge(0)), self.feasible(edge(1))) {
                            (true, false) => then_,
                            (false, true) => else_,
                            _ => continue,
                        };
                        out.proven.push((
                            i,
                            j,
                            Inst::Jump {
                                target: taken.0,
                                args: taken.1.clone(),
                            },
                        ));
                        continue;
                    }
                    _ => continue,
                };
                if let Some(nsw) = nsw {
                    if !fits(Range::corners(at(a), at(b), op)) {
                        continue;
                    }
                    out.proven.push((i, j, nsw));
                }
                let r = self.ranges[dst.0 as usize];
                if at(a).nonneg() && at(b).nonneg() && !r.is_empty() && r.nonneg() {
                    out.nuw.push(dst);
                }
            }
            out.fixnums.extend(
                (block.params.iter())
                    .filter(|&&p| self.f.repr(p) == Repr::Tagged && self.range(p).fixnum()),
            );
        }
        out
    }
}

fn sar_range(ra: Range, rb: Range) -> Range {
    if ra.is_empty() || rb.is_empty() {
        Range::EMPTY
    } else if rb.lo >= 0 && rb.hi < 64 {
        Range::new(
            (ra.lo >> rb.lo).min(ra.lo >> rb.hi),
            (ra.hi >> rb.lo).max(ra.hi >> rb.hi),
        )
    } else {
        Range::FULL
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Abs,
    Int,
    Word,
}

// Not a `Range`: a product of trip counts and steps overflows i64 before it is clamped.
#[derive(Clone, Copy)]
struct Lin {
    kind: Kind,
    lo: i128,
    hi: i128,
}

impl Lin {
    fn abs(r: Range) -> Lin {
        Lin {
            kind: Kind::Abs,
            lo: r.lo as i128,
            hi: r.hi as i128,
        }
    }

    fn shift(self, lo: i128, hi: i128) -> Lin {
        Lin {
            lo: self.lo.saturating_add(lo),
            hi: self.hi.saturating_add(hi),
            ..self
        }
    }

    fn join(self, o: Lin) -> Option<Lin> {
        (self.kind == o.kind).then(|| Lin {
            kind: self.kind,
            lo: self.lo.min(o.lo),
            hi: self.hi.max(o.hi),
        })
    }
}

const MAX_DEPTH: u32 = 256;

// Not left to widening: an accumulator has no guard, so it widens to the
// fixnum limit and keeps its overflow check. The bound here is its start plus
// the most steps the enclosing loops' trip counts allow.
struct DefIndex<'f> {
    defs: FxHashMap<Value, (u32, &'f Inst)>,
    params: FxHashMap<Value, (u32, usize)>,
}

impl<'f> DefIndex<'f> {
    fn new(f: &'f Function) -> Self {
        let mut defs = FxHashMap::default();
        let mut params = FxHashMap::default();
        for (b, block) in f.blocks.iter().enumerate() {
            for (i, &p) in block.params.iter().enumerate() {
                params.insert(p, (b as u32, i));
            }
            for inst in &block.insts {
                if let Some(d) = inst.dst() {
                    defs.insert(d, (b as u32, inst));
                }
            }
        }
        DefIndex { defs, params }
    }
}

struct Bounds<'a, 'f> {
    cx: &'a Analysis<'f>,
    index: &'a DefIndex<'f>,
    lins: FxHashMap<(Value, Option<Value>), Lin>,
    trips: FxHashMap<u32, Option<i128>>,
    depth: u32,
    assumed: FxHashSet<Edge>,
    revived: &'a FxHashSet<Edge>,
}

impl<'a, 'f> Bounds<'a, 'f> {
    fn new(cx: &'a Analysis<'f>, index: &'a DefIndex<'f>, revived: &'a FxHashSet<Edge>) -> Self {
        Bounds {
            cx,
            index,
            lins: FxHashMap::default(),
            trips: FxHashMap::default(),
            depth: 0,
            assumed: FxHashSet::default(),
            revived,
        }
    }

    fn caps(mut self) -> (FxHashMap<Value, Range>, FxHashSet<Edge>) {
        let cx = self.cx;
        let mut caps = FxHashMap::default();
        for (h, block) in cx.f.blocks.iter().enumerate() {
            if !cx.header[h] || !cx.reach[h] {
                continue;
            }
            for &p in block.params.iter().filter(|&&p| cx.tracked(p)) {
                let l = self.lin(p, None);
                let old = cx.range(p);
                let cap = Range::clamp(Some((l.lo, l.hi))).meet(old);
                if l.kind == Kind::Abs && cap != old && !cap.is_empty() {
                    caps.insert(p, cap);
                }
            }
        }
        (caps, self.assumed)
    }

    // Not every feasible edge: a slow path's result is unbounded, and it runs
    // only once a value leaves the bound, so it is left out here and checked
    // dead once the bound is applied.
    fn incoming(&mut self, b: u32) -> SmallVec<[(Edge, &'f [Value], bool); 4]> {
        let cx = self.cx;
        let mut out = SmallVec::new();
        for &(e, args) in &cx.incoming[b as usize] {
            if !cx.feasible(e) {
                continue;
            }
            if cx.f.int_slow.contains(&BlockId(e.0)) && !self.revived.contains(&e) {
                self.assumed.insert(e);
                continue;
            }
            out.push((e, args, cx.dom.dominates(b, e.0)));
        }
        out
    }

    fn lin(&mut self, v: Value, anchor: Option<Value>) -> Lin {
        if Some(v) == anchor {
            return Lin {
                kind: Kind::Int,
                lo: 0,
                hi: 0,
            };
        }
        if let Some(&l) = self.lins.get(&(v, anchor)) {
            return l;
        }
        let fallback = Lin::abs(self.cx.range(v));
        if self.depth >= MAX_DEPTH {
            return fallback;
        }
        // Not left absent while computing: a cycle without a dominating header
        // would recurse forever.
        self.lins.insert((v, anchor), fallback);
        self.depth += 1;
        let l = self.lin_of(v, anchor).unwrap_or(fallback);
        self.depth -= 1;
        self.lins.insert((v, anchor), l);
        l
    }

    fn lin_of(&mut self, v: Value, anchor: Option<Value>) -> Option<Lin> {
        let cx = self.cx;
        if let Some(&(b, i)) = self.index.params.get(&v) {
            if cx.header[b as usize] {
                return self.header_param(v, b, i, anchor);
            }
            let ins = self.incoming(b);
            let mut acc: Option<Lin> = None;
            for (_, args, _) in ins {
                let l = self.lin(*args.get(i)?, anchor);
                acc = Some(match acc {
                    None => l,
                    Some(a) => a.join(l)?,
                });
            }
            return acc;
        }
        let &(b, inst) = self.index.defs.get(&v)?;
        let at = |x| cx.at(b, x);
        match *inst {
            Inst::ConstInt { val, .. } => Some(Lin::abs(Range::new(val, val))),
            Inst::Retag { dst, val } => match (cx.f.repr(dst), cx.f.repr(val)) {
                (Repr::I64, Repr::Tagged) => {
                    let l = self.lin(val, anchor);
                    match l.kind {
                        Kind::Int => Some(Lin {
                            kind: Kind::Word,
                            lo: l.lo.saturating_mul(2),
                            hi: l.hi.saturating_mul(2),
                        }),
                        _ => None,
                    }
                }
                (Repr::Tagged, Repr::I64) => {
                    let l = self.lin(val, anchor);
                    let (lo, hi) = (l.lo.saturating_add(1).div_euclid(2), l.hi.div_euclid(2));
                    (l.kind == Kind::Word && lo <= hi).then_some(Lin {
                        kind: Kind::Int,
                        lo,
                        hi,
                    })
                }
                _ => None,
            },
            Inst::IAddNsw { a, b: c, .. } | Inst::IAddOvf { a, b: c, .. } => {
                let (la, lc) = (self.lin(a, anchor), self.lin(c, anchor));
                match (la.kind, lc.kind) {
                    (Kind::Abs, Kind::Abs) => None,
                    (_, Kind::Abs) => Some(la.shift(lc.lo, lc.hi)),
                    (Kind::Abs, _) => Some(lc.shift(la.lo, la.hi)),
                    _ => {
                        let r = at(c);
                        Some(la.shift(r.lo as i128, r.hi as i128))
                    }
                }
            }
            Inst::ISubNsw { a, b: c, .. } | Inst::ISubOvf { a, b: c, .. } => {
                let la = self.lin(a, anchor);
                let r = at(c);
                (la.kind != Kind::Abs).then(|| la.shift(-(r.hi as i128), -(r.lo as i128)))
            }
            _ => None,
        }
    }

    fn header_param(&mut self, v: Value, h: u32, i: usize, anchor: Option<Value>) -> Option<Lin> {
        let k = self.trip(h)? - 1;
        let ins = self.incoming(h);
        let mut step: Option<Lin> = None;
        let mut entry: Option<Lin> = None;
        for (_, args, back) in ins {
            let arg = *args.get(i)?;
            if back {
                let l = self.lin(arg, Some(v));
                if l.kind != Kind::Int {
                    return None;
                }
                step = Some(step.map_or(Some(l), |s| s.join(l))?);
            } else {
                let l = self.lin(arg, anchor);
                entry = Some(entry.map_or(Some(l), |e| e.join(l))?);
            }
        }
        let entry = entry?;
        let Some(s) = step else {
            return Some(entry);
        };
        Some(entry.shift(k.saturating_mul(s.lo.min(0)), k.saturating_mul(s.hi.max(0))))
    }

    // Not a count per program run: per entry into the loop, so a nested loop's
    // total is the product of its enclosing loops' counts.
    fn trip(&mut self, h: u32) -> Option<i128> {
        if let Some(&t) = self.trips.get(&h) {
            return t;
        }
        self.trips.insert(h, None);
        let cx = self.cx;
        let block = &cx.f.blocks[h as usize];
        let ins = self.incoming(h);
        let mut best: Option<i128> = None;
        if ins.iter().all(|&(_, _, back)| !back) {
            best = Some(1);
        }
        for (i, &c) in block.params.iter().enumerate() {
            if !cx.tracked(c) {
                continue;
            }
            let r = cx.range(c);
            if r.is_empty() {
                continue;
            }
            let mut step: Option<Lin> = None;
            for &(_, args, back) in &ins {
                if !back {
                    continue;
                }
                let Some(&arg) = args.get(i) else {
                    step = None;
                    break;
                };
                let l = self.lin(arg, Some(c));
                step = match (l.kind, step) {
                    (Kind::Int, None) => Some(l),
                    (Kind::Int, Some(s)) => s.join(l),
                    _ => None,
                };
                if step.is_none() {
                    break;
                }
            }
            let Some(s) = step else {
                continue;
            };
            let stride = match () {
                _ if s.lo >= 1 => s.lo,
                _ if s.hi <= -1 => -s.hi,
                _ => continue,
            };
            let t = (r.hi as i128 - r.lo as i128) / stride + 1;
            best = Some(best.map_or(t, |b| b.min(t)));
        }
        self.trips.insert(h, best);
        best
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
                Inst::IAddOvf { .. }
                    | Inst::ISubOvf { .. }
                    | Inst::IMulOvf { .. }
                    | Inst::Box {
                        from: Boxed::Int,
                        ..
                    }
            ) || matches!(i, Inst::Retag { dst, .. } if self.repr(*dst) == Repr::Tagged)
                || matches!(i, Inst::ArrayFetch { .. } | Inst::ArrayIndex { .. })
        };
        if !self.blocks.iter().flat_map(|b| &b.insts).any(checks) {
            return;
        }
        let succ = Graph::from_edges(n, edges());
        let order = super::reverse_postorder(&succ);
        let dom = Dominators::cooper_harvey_kennedy(&succ);
        let mut entries = vec![0u32; n];
        // Not every edge: a slow path that an earlier pass cut off still
        // jumps to the join, and counting it drops the guard there.
        for (_, t) in edges().filter(|&(s, _)| dom.reachable(s)) {
            entries[t as usize] += 1;
        }
        let mut incoming: Vec<Vec<(Edge, &[Value])>> = vec![Vec::new(); n];
        let mut header = vec![false; n];
        for (i, b) in self.blocks.iter().enumerate() {
            for (j, inst) in b.insts.iter().enumerate() {
                for (k, (t, args)) in inst.successors().enumerate() {
                    incoming[t.0 as usize].push(((i as u32, j as u32, k as u8), args));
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
        let all: FxHashMap<Value, &Inst> = match self.int_slow.is_empty() {
            true => FxHashMap::default(),
            false => (self.blocks.iter())
                .flat_map(|b| &b.insts)
                .filter_map(|i| Some((i.dst()?, i)))
                .collect(),
        };
        let (fix_arrays, stores, holeless_arrays) = fixnum_arrays(self);
        let holeless: FxHashSet<Value> = match holeless_arrays.is_empty() {
            true => FxHashSet::default(),
            false => {
                let loads: FxHashMap<Value, Value> = (self.blocks.iter())
                    .flat_map(|b| &b.insts)
                    .filter_map(|i| match *i {
                        Inst::ArrayGet { dst, arr, .. } | Inst::ArrayFetch { dst, arr, .. } => {
                            Some((dst, arr))
                        }
                        _ => None,
                    })
                    .collect();
                let tests: Vec<(Value, Value)> = (self.blocks.iter())
                    .flat_map(|b| &b.insts)
                    .filter_map(|i| match *i {
                        Inst::IsHole { dst, val }
                            if loads.get(&val).is_some_and(|a| holeless_arrays.contains(a)) =>
                        {
                            Some((dst, val))
                        }
                        _ => None,
                    })
                    .collect();
                self.present.extend(tests.iter().map(|&(_, val)| val));
                tests.into_iter().map(|(dst, _)| dst).collect()
            }
        };
        let mut foldable: FxHashSet<Value> = FxHashSet::default();
        let mut ands = Vec::new();
        let mut fixed: FxHashMap<Value, Vec<u32>> = FxHashMap::default();
        for b in &self.blocks {
            if let Some(Inst::Branch { cond, then_, else_ }) = b.insts.last()
                && then_.0 != else_.0
                && entries[then_.0.0 as usize] == 1
                && let Some(vs) = {
                    ands.clear();
                    // Not the select itself: with a false else arm a taken branch
                    // implies its condition, which is where the tag test sits.
                    let tested = match all.get(cond) {
                        Some(&&Inst::Select { cond: c, b, .. })
                            if matches!(
                                all.get(&b),
                                Some(&&Inst::ConstBool { val: false, .. })
                            ) =>
                        {
                            c
                        }
                        _ => *cond,
                    };
                    fixnum_test(&all, tested, Some(&mut ands))
                }
            {
                // Not every tested value: refining params, array loads (bar a
                // local fixnum array's, proven by range) and arithmetic too
                // reshapes code LLVM had already proven (fannkuch +7%, matmul
                // keeps its slow paths once inlined).
                let loaded = |v: Value| {
                    matches!(
                        all.get(&v),
                        Some(
                            Inst::CallStatic { .. }
                                | Inst::CallVtable { .. }
                                | Inst::IvarGet { .. }
                        )
                    )
                };
                let from_fixnum_array = |v: Value| {
                    matches!(
                        all.get(&v),
                        Some(Inst::ArrayGet { arr, .. } | Inst::ArrayFetch { arr, .. })
                            if fix_arrays.contains(arr)
                    )
                };
                if vs.iter().any(|&v| loaded(v) || from_fixnum_array(v)) {
                    foldable.extend(ands.iter().copied());
                }
                for v in vs
                    .into_iter()
                    .filter(|&v| self.repr(v) == Repr::Tagged && loaded(v))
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
                for &(e, args) in &incoming[p] {
                    if let Some(&c) = args.get(i).and_then(|a| defs.get(a)) {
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
        let mut keys: Vec<Key> = (0..self.value_reprs.len() as u32)
            .map(|v| Key::Int(Value(v)))
            .collect();
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            match *inst {
                Inst::Unbox {
                    dst,
                    val,
                    to: Boxed::Int,
                } => keys[dst.0 as usize] = Key::Int(val),
                Inst::Retag { dst, val }
                    if self.repr(dst) == Repr::I64 && self.repr(val) == Repr::Tagged =>
                {
                    keys[dst.0 as usize] = Key::Word(val)
                }
                _ => {}
            }
        }
        let key = |v: Value| keys[v.0 as usize];
        let mut by_key: Vec<Vec<u32>> = vec![Vec::new(); keys.len() * 2];
        for (i, g) in guards.iter().enumerate() {
            by_key[key(g.a).slot()].push(i as u32);
            if key(g.b) != key(g.a) {
                by_key[key(g.b).slot()].push(i as u32);
            }
        }
        let forest = by_key
            .iter()
            .map(|list| {
                let mut list: Vec<u32> = (list.iter().copied())
                    .filter(|&g| dom.reachable(guards[g as usize].target))
                    .collect();
                list.sort_by_key(|&g| dom.enter(guards[g as usize].target));
                let mut chain: Vec<usize> = Vec::new();
                let mut out = Vec::with_capacity(list.len());
                for (i, &g) in list.iter().enumerate() {
                    let target = guards[g as usize].target;
                    while let Some(&j) = chain.last() {
                        if dom.dominates(guards[list[j] as usize].target, target) {
                            break;
                        }
                        chain.pop();
                    }
                    out.push((g, chain.last().map_or(u32::MAX, |&j| j as u32)));
                    chain.push(i);
                }
                out
            })
            .collect();
        let mut thresholds: Vec<i64> = (self.blocks.iter())
            .flat_map(|b| &b.insts)
            .filter_map(|inst| match *inst {
                Inst::ConstInt { val, .. } => Some(val),
                _ => None,
            })
            .chain(LANDMARKS)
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
        let values = self.value_reprs.len();
        let (wto, heads) = weak_topological_order(&succ, &order);
        let mut widen_at = header.clone();
        for h in heads {
            widen_at[h as usize] = true;
        }
        let mut cx = Analysis {
            f: self,
            dom,
            ranges: vec![Range::EMPTY; values],
            parity: vec![Parity::Unreached; values],
            reach: vec![false; n],
            guards,
            forest,
            keys,
            fixed,
            foldable,
            fix_arrays,
            holeless,
            thresholds,
            bytes,
            order,
            header,
            widen_at,
            wto,
            frames: Vec::new(),
            steps: vec![0; values],
            visits: 0,
            incoming,
            caps: FxHashMap::default(),
        };
        loop {
            cx.seed_entry();
            if !cx.solve() {
                return;
            }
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
            cx.reset();
        }
        if (0..n).any(|h| cx.header[h] && cx.reach[h]) {
            let index = DefIndex::new(self);
            let mut revived = FxHashSet::default();
            loop {
                let (caps, assumed) = Bounds::new(&cx, &index, &revived).caps();
                if caps.is_empty() {
                    break;
                }
                cx.caps = caps;
                cx.reset();
                cx.seed_entry();
                let solved = cx.solve();
                let live: Vec<Edge> = assumed.into_iter().filter(|&e| cx.feasible(e)).collect();
                if solved && live.is_empty() {
                    break;
                }
                cx.caps.clear();
                cx.reset();
                cx.seed_entry();
                if !cx.solve() {
                    return;
                }
                if !solved {
                    break;
                }
                revived.extend(live);
            }
        }
        let rewrites = cx.rewrites();
        for (i, j, inst) in rewrites.proven {
            self.blocks[i].insts[j] = inst;
        }
        self.nuw.extend(rewrites.nuw);
        self.nonneg_index.extend(rewrites.nonneg_index);
        self.plain_rem.extend(rewrites.plain_rem);
        self.below_div.extend(rewrites.below_div);
        self.fixnums.extend(rewrites.fixnums);
    }
}

// Not recursive: a long chain of nested loops would overflow the stack.
fn weak_topological_order(succ: &Graph, order: &[u32]) -> (Vec<(u32, u32)>, Vec<u32>) {
    const UNSEEN: u32 = u32::MAX;
    enum Task {
        Scc(u32, u32),
        Close(u32),
    }
    let n = succ.len();
    let mut pos = vec![UNSEEN; n];
    for (k, &b) in order.iter().enumerate() {
        pos[b as usize] = k as u32;
    }
    let mut region = vec![0u32; n];
    let mut index = vec![UNSEEN; n];
    let mut low = vec![0u32; n];
    let mut on_stack = vec![false; n];
    let mut stack: Vec<u32> = Vec::new();
    let mut work: Vec<(u32, u32)> = Vec::new();
    let mut arena: Vec<u32> = order.to_vec();
    let mut tasks: Vec<Task> = Vec::new();
    let mut out: Vec<(u32, u32)> = Vec::with_capacity(order.len());
    let mut heads = Vec::new();
    let mut id = 1u32;
    for &b in order {
        region[b as usize] = id;
    }
    let mut span = (0u32, order.len() as u32);
    loop {
        let (lo, hi) = span;
        let mut next = 0u32;
        for i in lo..hi {
            index[arena[i as usize] as usize] = UNSEEN;
        }
        for i in lo..hi {
            let root = arena[i as usize];
            if index[root as usize] != UNSEEN {
                continue;
            }
            index[root as usize] = next;
            low[root as usize] = next;
            next += 1;
            stack.push(root);
            on_stack[root as usize] = true;
            work.push((root, 0));
            while let Some(&mut (v, ref mut e)) = work.last_mut() {
                if let Some(&w) = succ.edges(v).get(*e as usize) {
                    *e += 1;
                    if region[w as usize] != id {
                        continue;
                    }
                    if index[w as usize] == UNSEEN {
                        index[w as usize] = next;
                        low[w as usize] = next;
                        next += 1;
                        stack.push(w);
                        on_stack[w as usize] = true;
                        work.push((w, 0));
                    } else if on_stack[w as usize] {
                        low[v as usize] = low[v as usize].min(index[w as usize]);
                    }
                    continue;
                }
                work.pop();
                if let Some(&(u, _)) = work.last() {
                    low[u as usize] = low[u as usize].min(low[v as usize]);
                }
                if low[v as usize] == index[v as usize] {
                    let start = arena.len() as u32;
                    loop {
                        let w = stack.pop().unwrap();
                        on_stack[w as usize] = false;
                        arena.push(w);
                        if w == v {
                            break;
                        }
                    }
                    tasks.push(Task::Scc(start, arena.len() as u32));
                }
            }
        }
        loop {
            match tasks.pop() {
                None => return (out, heads),
                Some(Task::Close(at)) => out[at as usize].1 = out.len() as u32,
                Some(Task::Scc(start, end)) => {
                    let members = &mut arena[start as usize..end as usize];
                    let head = members[0];
                    let cyclic = members.len() > 1 || succ.edges(head).contains(&head);
                    if !cyclic {
                        out.push((pos[head as usize], 0));
                        continue;
                    }
                    members.sort_unstable_by_key(|&b| pos[b as usize]);
                    let head = members[0];
                    heads.push(head);
                    tasks.push(Task::Close(out.len() as u32));
                    out.push((pos[head as usize], u32::MAX));
                    id += 1;
                    for &b in &arena[start as usize + 1..end as usize] {
                        region[b as usize] = id;
                    }
                    span = (start + 1, end);
                    break;
                }
            }
        }
    }
}
