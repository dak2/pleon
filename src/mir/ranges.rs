use rustc_hash::{FxHashMap, FxHashSet};

use super::{BitOp, Boxed, CmpOp, Dominators, Function, Graph, Inst, RuntimeFn, Value};
use crate::types::Repr;

// Not the full i64 range: a length counts bytes or slots in a 48-bit address space.
const MAX_LEN: i64 = (1 << 48) - 1;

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

struct Analysis<'f> {
    f: &'f Function,
    dom: Dominators,
    ranges: Vec<Range>,
    guards: Vec<Guard>,
    by_value: FxHashMap<Value, Vec<u32>>,
    unboxed: FxHashMap<Value, Value>,
    thresholds: Vec<i64>,
    bytes: FxHashSet<Value>,
}

impl Analysis<'_> {
    fn tracked(&self, v: Value) -> bool {
        self.f.repr(v) == Repr::I64
    }

    // Not the other operand refined too: one level keeps `at` linear in the guards on `v`.
    // Not each `unbox.int` alone: a nilable local unboxes once per use, and a
    // guard on one use must reach the others.
    fn key(&self, v: Value) -> Value {
        self.unboxed.get(&v).copied().unwrap_or(v)
    }

    fn at(&self, block: u32, v: Value) -> Range {
        let mut r = self.ranges[v.0 as usize];
        let k = self.key(v);
        let Some(gs) = self.by_value.get(&k) else {
            return r;
        };
        for &g in gs {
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
        let mut incoming: Vec<Vec<(u32, u32, u8)>> = vec![Vec::new(); n];
        let mut header = vec![false; n];
        for (i, b) in self.blocks.iter().enumerate() {
            for (j, inst) in b.insts.iter().enumerate() {
                for (k, (t, _)) in inst.successors().enumerate() {
                    incoming[t.0 as usize].push((i as u32, j as u32, k as u8));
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
                    let (a, b) = (x, y);
                    guards.push(Guard {
                        target: target.0,
                        op,
                        a,
                        b,
                    });
                }
            }
        }
        let unboxed: FxHashMap<Value, Value> = (self.blocks.iter())
            .flat_map(|b| &b.insts)
            .filter_map(|inst| match *inst {
                Inst::Unbox {
                    dst,
                    val,
                    to: Boxed::Int,
                } => Some((dst, val)),
                _ => None,
            })
            .collect();
        let key = |v: Value| unboxed.get(&v).copied().unwrap_or(v);
        let mut by_value: FxHashMap<Value, Vec<u32>> = FxHashMap::default();
        for (i, g) in guards.iter().enumerate() {
            by_value.entry(key(g.a)).or_default().push(i as u32);
            if key(g.b) != key(g.a) {
                by_value.entry(key(g.b)).or_default().push(i as u32);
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
            unboxed,
            thresholds,
            bytes,
        };
        for &p in &self.blocks[0].params {
            cx.ranges[p.0 as usize] = Range::FULL;
        }
        let param_in = |cx: &Analysis, b: u32, i: usize| {
            (incoming[b as usize].iter()).fold(Range::EMPTY, |acc, &(src, j, k)| {
                let inst = &cx.f.blocks[src as usize].insts[j as usize];
                match inst
                    .successors()
                    .nth(k as usize)
                    .and_then(|(_, args)| args.get(i))
                {
                    Some(&arg) => acc.join(cx.at(src, arg)),
                    None => acc,
                }
            })
        };
        let pass = |cx: &mut Analysis, widen: bool| {
            let mut changed = false;
            for &b in &order {
                let block = &cx.f.blocks[b as usize];
                if b != 0 {
                    for (i, &p) in block.params.iter().enumerate() {
                        if !cx.tracked(p) {
                            continue;
                        }
                        let new = param_in(cx, b, i);
                        let old = cx.ranges[p.0 as usize];
                        let next = if widen && header[b as usize] {
                            cx.widen(old, old.join(new))
                        } else if widen {
                            old.join(new)
                        } else {
                            new
                        };
                        changed |= next != old;
                        cx.ranges[p.0 as usize] = next;
                    }
                }
                for inst in &block.insts {
                    let Some(dst) = inst.dst().filter(|&d| cx.tracked(d)) else {
                        continue;
                    };
                    let new = cx.eval(b, inst);
                    let old = cx.ranges[dst.0 as usize];
                    let next = if widen { old.join(new) } else { new };
                    changed |= next != old;
                    cx.ranges[dst.0 as usize] = next;
                }
            }
            changed
        };
        while pass(&mut cx, true) {}
        pass(&mut cx, false);

        let proven: Vec<(usize, usize, Inst)> = (self.blocks.iter().enumerate())
            .flat_map(|(i, b)| {
                b.insts
                    .iter()
                    .enumerate()
                    .map(move |(j, inst)| (i, j, inst))
            })
            .filter_map(|(i, j, inst)| {
                let at = |v| cx.at(i as u32, v);
                let rewrite = match *inst {
                    Inst::IAddOvf { dst, a, b, .. }
                        if fits(Range::corners(at(a), at(b), |x, y| x + y)) =>
                    {
                        Inst::IAddNsw { dst, a, b }
                    }
                    Inst::ISubOvf { dst, a, b, .. }
                        if fits(Range::corners(at(a), at(b), |x, y| x - y)) =>
                    {
                        Inst::ISubNsw { dst, a, b }
                    }
                    Inst::IMulOvf { dst, a, b, .. }
                        if fits(Range::corners(at(a), at(b), |x, y| x * y)) =>
                    {
                        Inst::IMulNsw { dst, a, b }
                    }
                    _ => return None,
                };
                Some((i, j, rewrite))
            })
            .collect();
        let nuw: Vec<Value> = (self.blocks.iter().enumerate())
            .flat_map(|(i, b)| b.insts.iter().map(move |inst| (i, inst)))
            .filter_map(|(i, inst)| {
                let at = |v| cx.at(i as u32, v);
                let (dst, a, b) = match *inst {
                    Inst::IAddNsw { dst, a, b }
                    | Inst::IAddOvf { dst, a, b, .. }
                    | Inst::ISubNsw { dst, a, b }
                    | Inst::ISubOvf { dst, a, b, .. }
                    | Inst::IMulNsw { dst, a, b }
                    | Inst::IMulOvf { dst, a, b, .. } => (dst, a, b),
                    _ => return None,
                };
                let r = cx.ranges[dst.0 as usize];
                (at(a).nonneg() && at(b).nonneg() && !r.is_empty() && r.nonneg()).then_some(dst)
            })
            .collect();
        for (i, j, inst) in proven {
            self.blocks[i].insts[j] = inst;
        }
        let nsw = |inst: &Inst| match *inst {
            Inst::IAddNsw { dst, .. } | Inst::ISubNsw { dst, .. } | Inst::IMulNsw { dst, .. } => {
                Some(dst)
            }
            _ => None,
        };
        let nsw: FxHashSet<Value> = self
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter_map(nsw)
            .collect();
        self.nuw.extend(nuw.into_iter().filter(|d| nsw.contains(d)));
    }
}
