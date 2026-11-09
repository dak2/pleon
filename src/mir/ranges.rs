use rustc_hash::{FxHashMap, FxHashSet};

use super::{BitOp, Boxed, CmpOp, Dominators, Function, Graph, Inst, RuntimeFn, Value};
use crate::types::Repr;

// Not the full i64 range: a length counts bytes or slots in a 48-bit address space.
const MAX_LEN: i64 = (1 << 48) - 1;
const MAX_PASSES: usize = 64;
const ADD: fn(i128, i128) -> i128 = |x, y| x + y;
const SUB: fn(i128, i128) -> i128 = |x, y| x - y;
const MUL: fn(i128, i128) -> i128 = |x, y| x * y;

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
    plain_rem: Vec<Value>,
}

struct Analysis<'f> {
    f: &'f Function,
    dom: Dominators,
    ranges: Vec<Range>,
    guards: Vec<Guard>,
    by_value: Vec<Vec<u32>>,
    keys: Vec<Value>,
    thresholds: Vec<i64>,
    bytes: FxHashSet<Value>,
    order: Vec<u32>,
    header: Vec<bool>,
    incoming: Vec<Vec<(u32, &'f [Value])>>,
}

impl Analysis<'_> {
    fn tracked(&self, v: Value) -> bool {
        self.f.repr(v) == Repr::I64
    }

    // Not each `unbox.int` alone: a nilable local unboxes once per use, and a
    // guard on one use must reach the others.
    fn key(&self, v: Value) -> Value {
        self.keys[v.0 as usize]
    }

    // Not the other operand refined too: one level keeps `at` linear in the guards on `v`.
    fn at(&self, block: u32, v: Value) -> Range {
        let mut r = self.ranges[v.0 as usize];
        let k = self.key(v);
        for &g in &self.by_value[k.0 as usize] {
            let g = self.guards[g as usize];
            if !self.dom.dominates(g.target, block) {
                continue;
            }
            let (ra, rb) = (self.ranges[g.a.0 as usize], self.ranges[g.b.0 as usize]);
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

    fn eval(&self, block: u32, inst: &Inst) -> Range {
        let at = |v| self.at(block, v);
        match *inst {
            Inst::ConstInt { val, .. } => Range::new(val, val),
            Inst::IAddNsw { a, b, .. } | Inst::IAddOvf { a, b, .. } => {
                Range::clamp(Range::corners(at(a), at(b), |x, y| x + y))
            }
            Inst::ISubNsw { a, b, .. } | Inst::ISubOvf { a, b, .. } => {
                Range::clamp(Range::corners(at(a), at(b), |x, y| x - y))
            }
            Inst::IMulNsw { a, b, .. } | Inst::IMulOvf { a, b, .. } => {
                Range::clamp(Range::corners(at(a), at(b), |x, y| x * y))
            }
            Inst::IDivOvf { a, b, .. } => {
                let (ra, rb) = (at(a), at(b));
                if rb.lo > 0 || rb.hi < 0 {
                    Range::clamp(Range::corners(ra, rb, floor_div))
                } else if ra.is_empty() || rb.is_empty() {
                    Range::EMPTY
                } else {
                    let m = magnitude(ra);
                    Range::clamp(Some((-m, m)))
                }
            }
            Inst::IMod { a, b, .. } => {
                let (ra, rb) = (at(a), at(b));
                if ra.is_empty() || rb.is_empty() {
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
                }
            }
            Inst::IBit { op, a, b, .. } => {
                let (ra, rb) = (at(a), at(b));
                if ra.is_empty() || rb.is_empty() {
                    return Range::EMPTY;
                }
                match op {
                    BitOp::And if ra.nonneg() && rb.nonneg() => Range::new(0, ra.hi.min(rb.hi)),
                    BitOp::And if ra.nonneg() => Range::new(0, ra.hi),
                    BitOp::And if rb.nonneg() => Range::new(0, rb.hi),
                    BitOp::Or | BitOp::Xor if ra.nonneg() && rb.nonneg() => {
                        Range::new(0, below_pow2(ra.hi.max(rb.hi)))
                    }
                    _ => Range::FULL,
                }
            }
            Inst::IShift {
                left: false, a, b, ..
            } => {
                let (ra, rb) = (at(a), at(b));
                match rb {
                    _ if ra.is_empty() || rb.is_empty() => Range::EMPTY,
                    Range { lo, hi } if lo == hi && (0..64).contains(&lo) => {
                        Range::new(ra.lo >> lo, ra.hi >> lo)
                    }
                    _ => Range::FULL,
                }
            }
            Inst::Select { a, b, .. } => at(a).join(at(b)),
            Inst::Unbox {
                val,
                to: Boxed::Int,
                ..
            } if self.bytes.contains(&val) => Range::new(0, 255),
            Inst::ArrayLen { .. } | Inst::HashLen { .. } => Range::new(0, MAX_LEN),
            Inst::CallRuntime { func, .. } => match func {
                RuntimeFn::StrLength | RuntimeFn::StrBytesize => Range::new(0, MAX_LEN),
                RuntimeFn::StrGetbyteFetch => Range::new(0, 255),
                _ => Range::FULL,
            },
            _ => Range::FULL,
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

    fn param_in(&self, block: u32, index: usize) -> Range {
        (self.incoming[block as usize].iter()).fold(Range::EMPTY, |acc, &(src, args)| {
            match args.get(index) {
                Some(&arg) => acc.join(self.at(src, arg)),
                None => acc,
            }
        })
    }

    fn pass(&mut self, widen: bool) -> bool {
        let f = self.f;
        let mut changed = false;
        for k in 0..self.order.len() {
            let b = self.order[k];
            let block = &f.blocks[b as usize];
            if b != 0 {
                for (i, &p) in block.params.iter().enumerate() {
                    if !self.tracked(p) {
                        continue;
                    }
                    let new = self.param_in(b, i);
                    let old = self.ranges[p.0 as usize];
                    let next = if widen && self.header[b as usize] {
                        self.widen(old, old.join(new))
                    } else if widen {
                        old.join(new)
                    } else {
                        new
                    };
                    changed |= next != old;
                    self.ranges[p.0 as usize] = next;
                }
            }
            for inst in &block.insts {
                let Some(dst) = inst.dst().filter(|&d| self.tracked(d)) else {
                    continue;
                };
                let new = self.eval(b, inst);
                let old = self.ranges[dst.0 as usize];
                let next = if widen { old.join(new) } else { new };
                changed |= next != old;
                self.ranges[dst.0 as usize] = next;
            }
        }
        changed
    }

    // Not an unbounded loop: a cycle without a dominating header is never
    // widened, so a counter there would climb one step per pass.
    fn solve(&mut self) -> bool {
        for _ in 0..MAX_PASSES {
            if !self.pass(true) {
                self.pass(false);
                return true;
            }
        }
        false
    }

    fn rewrites(&self) -> Rewrites {
        let mut out = Rewrites::default();
        for (i, block) in self.f.blocks.iter().enumerate() {
            let at = |v| self.at(i as u32, v);
            for (j, inst) in block.insts.iter().enumerate() {
                let (dst, a, b, nsw, op) = match *inst {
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
                    Inst::IMod { dst, a, b } => {
                        if at(a).nonneg() && at(b).lo > 0 {
                            out.plain_rem.push(dst);
                        }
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
        }
        out
    }
}

impl Function {
    // Not LLVM's job: it cannot see that a loop bound is a length or that `% n`
    // bounds an accumulator, so an `ovf` op it keeps also blocks vectorizing.
    pub(super) fn eliminate_checks(&mut self) {
        let n = self.blocks.len();
        let edges = || {
            self.blocks.iter().enumerate().flat_map(|(i, b)| {
                (b.insts.iter().flat_map(|inst| inst.successors()))
                    .map(move |(t, _)| (i as u32, t.0))
            })
        };
        if !self.blocks.iter().flat_map(|b| &b.insts).any(|i| {
            matches!(
                i,
                Inst::IAddOvf { .. } | Inst::ISubOvf { .. } | Inst::IMulOvf { .. }
            )
        }) {
            return;
        }
        let succ = Graph::from_edges(n, edges());
        let order = super::reverse_postorder(&succ);
        let dom = Dominators::cooper_harvey_kennedy(&succ);
        let mut entries = vec![0u32; n];
        for (_, t) in edges() {
            entries[t as usize] += 1;
        }
        let mut incoming: Vec<Vec<(u32, &[Value])>> = vec![Vec::new(); n];
        let mut header = vec![false; n];
        for (i, b) in self.blocks.iter().enumerate() {
            for inst in &b.insts {
                for (t, args) in inst.successors() {
                    incoming[t.0 as usize].push((i as u32, args));
                    header[t.0 as usize] |= dom.dominates(t.0, i as u32);
                }
            }
        }
        let defs: FxHashMap<Value, (CmpOp, Value, Value)> = (self.blocks.iter())
            .flat_map(|b| &b.insts)
            .filter_map(|inst| match *inst {
                Inst::ICmp { dst, op, a, b } if self.repr(a) == Repr::I64 => {
                    Some((dst, (op, a, b)))
                }
                _ => None,
            })
            .collect();
        let mut guards = Vec::new();
        for b in &self.blocks {
            let Some(Inst::Branch { cond, then_, else_ }) = b.insts.last() else {
                continue;
            };
            let Some(&(op, x, y)) = defs.get(cond) else {
                continue;
            };
            if then_.0 == else_.0 {
                continue;
            }
            for (target, op) in [(then_.0, Some(op)), (else_.0, negate(op))] {
                if let Some(op) = op
                    && entries[target.0 as usize] == 1
                {
                    guards.push(Guard {
                        target: target.0,
                        op,
                        a: x,
                        b: y,
                    });
                }
            }
        }
        let mut keys: Vec<Value> = (0..self.value_reprs.len() as u32).map(Value).collect();
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            if let Inst::Unbox {
                dst,
                val,
                to: Boxed::Int,
            } = *inst
            {
                keys[dst.0 as usize] = val;
            }
        }
        let key = |v: Value| keys[v.0 as usize];
        let mut by_value: Vec<Vec<u32>> = vec![Vec::new(); keys.len()];
        for (i, g) in guards.iter().enumerate() {
            by_value[key(g.a).0 as usize].push(i as u32);
            if key(g.b) != key(g.a) {
                by_value[key(g.b).0 as usize].push(i as u32);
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
                -(1 << 31),
                -1,
                0,
                1,
                (1 << 31) - 1,
                MAX_LEN,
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
        let mut cx = Analysis {
            f: self,
            dom,
            ranges: vec![Range::EMPTY; self.value_reprs.len()],
            guards,
            by_value,
            keys,
            thresholds,
            bytes,
            order,
            header,
            incoming,
        };
        for &p in &self.blocks[0].params {
            cx.ranges[p.0 as usize] = Range::FULL;
        }
        if !cx.solve() {
            return;
        }
        let rewrites = cx.rewrites();
        for (i, j, inst) in rewrites.proven {
            self.blocks[i].insts[j] = inst;
        }
        self.nuw.extend(rewrites.nuw);
        self.plain_rem.extend(rewrites.plain_rem);
    }
}
