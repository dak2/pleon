use std::cell::RefCell;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

use super::{Args, BitOp, BlockId, CmpOp, FuncId, Function, Inst, Repr, Value};

mod raw;

// Not deeper: a body with three self calls grows 3^d, and past 40 body
// copies in all (1 + 3 + 9 + 27, the root counted) LLVM spends more time than
// the unrolling saves. Not fewer: tak and tarai run 11% slower at 13 copies.
const MAX_COPIES: usize = 40;
const MAX_DEPTH: usize = 4;
const MAX_INSTS: usize = 9000;
// Not the 3^d cap for one raw self call: its copies grow the code linearly.
// Not deeper than 8 copies: ack(3, 9) gains nothing past them.
const MAX_LINEAR_DEPTH: usize = 8;
// Not the same cap when a threshold folds every base-case test: LLVM then
// merges the copies' calls down to d+1, so fib keeps gaining. Not deeper than
// 6 levels (63 copies and the dispatch): fib(45) gains 18% more at 7 but
// compiles 10% slower and fib(20) in a loop runs 60% slower.
const MAX_FOLDED_COPIES: usize = 64;
const MAX_FOLDED_DEPTH: usize = 6;
const MAX_FOLDED_INSTS: usize = 24000;

fn chain_len(calls: usize, insts: usize, caps: (usize, usize, usize), extra: usize) -> usize {
    let (max_len, max_copies, max_insts) = caps;
    let (mut len, mut level, mut copies) = (0, 1usize, extra);
    while len < max_len {
        copies = copies.saturating_add(level);
        if copies > max_copies || insts.saturating_mul(copies) > max_insts {
            break;
        }
        (len, level) = (len + 1, level.saturating_mul(calls));
    }
    len
}

// Not left to LLVM: it never inlines a function into itself, so a pure
// recursive body is unrolled here through `alwaysinline` clones, and
// `memory(none)` lets LLVM merge the equal calls the unrolling exposes.
pub fn unroll_pure_recursion(funcs: &mut Vec<Function>) {
    let n = funcs.len();
    let mut made = false;
    let mut stays: Vec<(FuncId, usize)> = Vec::new();
    let mut by_name: FxHashMap<String, SmallVec<[usize; 2]>> = FxHashMap::default();
    for (i, f) in funcs.iter().enumerate() {
        by_name.entry(f.name.clone()).or_default().push(i);
    }
    for fi in 0..n {
        let Some((cont, calls)) = pure_fix(&funcs[fi], fi) else {
            continue;
        };
        let insts: usize = funcs[fi].blocks.iter().map(|b| b.insts.len()).sum();
        let base = funcs.len() as u32;
        // Not deeper for a tagged kernel: ack runs no faster with 8 tagged copies than with 5.
        let linear = calls == 1 && {
            let k = kernel(&funcs[fi], fi, cont, FuncId(base));
            raw::to_raw(&k, &|f| f.0 == base).is_some()
        };
        let depth = if linear {
            MAX_LINEAR_DEPTH
        } else {
            MAX_DEPTH + 1
        };
        let flat = chain_len(calls, insts, (depth, MAX_COPIES, MAX_INSTS), 0);
        if flat < 2 {
            continue;
        }
        // Not folded for a single self call (fact, pow2): no equal calls exist to
        // merge, and the chain would only double the code.
        let big = (calls >= 2)
            .then(|| shrinking_params(&funcs[fi], fi))
            .filter(|shrink| shrink.folds && !shrink.params.is_empty())
            .and_then(|shrink| {
                let caps = (MAX_FOLDED_DEPTH, MAX_FOLDED_COPIES, MAX_FOLDED_INSTS);
                let len = chain_len(calls, insts, caps, 1);
                let thresholds = (shrink.params.iter())
                    .map(|&(p, bound, step)| {
                        let t = step.checked_mul(i64::try_from(len).ok()? - 1)?;
                        Some((p, t.checked_add(bound)?.checked_add(1)?))
                    })
                    .collect::<Option<Vec<_>>>()?;
                (len > flat).then_some((len, thresholds))
            });
        let raw;
        let suffix = funcs[fi].name.trim_start_matches("_PLEONfix$").to_string();
        match big {
            None => {
                let mut chain = Vec::with_capacity(flat);
                for i in 0..flat {
                    let next = FuncId(base + ((i + 1) % flat) as u32);
                    let mut k = kernel(&funcs[fi], fi, cont, next);
                    k.name = match i {
                        0 => format!("_PLEONpure${suffix}"),
                        _ => format!("_PLEONpure{i}${suffix}"),
                    };
                    k.always_inline = i > 0;
                    chain.push(k);
                }
                let end = base + flat as u32;
                raw = make_raw(&mut chain, base..end);
                funcs.extend(chain);
            }
            Some((len, thresholds)) => {
                // Not a threshold test per self call: shrinking params never grow, so
                // once below it the plain chain runs on and never tests again.
                let small = base + len as u32 + 1;
                let mut chain = Vec::with_capacity(len + flat);
                for i in 1..=len {
                    let next = FuncId(base + ((i + 1) % (len + 1)) as u32);
                    let mut k = kernel(&funcs[fi], fi, cont, next);
                    // Not inlined into the dispatcher: the test then runs after the
                    // prologue of the whole chain, and the small path pays for it too.
                    k.name = match i {
                        1 => format!("_PLEONbig${suffix}"),
                        _ => format!("_PLEONpure{i}${suffix}"),
                    };
                    k.always_inline = i > 1;
                    k.never_inline = i == 1;
                    chain.push(k);
                }
                for i in 0..flat {
                    let next = FuncId(small + ((i + 1) % flat) as u32);
                    let mut k = kernel(&funcs[fi], fi, cont, next);
                    k.name = match i {
                        0 => format!("_PLEONsmall${suffix}"),
                        _ => format!("_PLEONsmall{i}${suffix}"),
                    };
                    k.always_inline = i > 0;
                    chain.push(k);
                }
                let end = small + flat as u32;
                raw = make_raw(&mut chain, base..end);
                let mut head = Function::new(format!("_PLEONpure${suffix}"));
                head.pure = true;
                head.never_inline = true;
                head.tail_calls = true;
                head.ret = if raw { Some(Repr::I64) } else { funcs[fi].ret };
                head.rescue = funcs[fi].rescue;
                head.ret_int = funcs[fi].ret_int && !raw;
                dispatch(
                    &mut head,
                    &funcs[fi],
                    FuncId(base + 1),
                    FuncId(small),
                    &thresholds,
                    raw,
                );
                funcs.reserve(len + flat + 1);
                funcs.push(head);
                funcs.extend(chain);
            }
        }
        let plain = FuncId(funcs.len() as u32);
        let mut body = try_kernel_first(&mut funcs[fi], FuncId(base), plain, raw);
        for inst in body.blocks.iter_mut().flat_map(|b| &mut b.insts) {
            if let Inst::CallStatic { func, .. } = inst
                && func.0 as usize == fi
            {
                *func = plain;
            }
        }
        funcs.push(body);
        // Not `slow$f` for a call made after the handoff: it reaches `f$fix` and so
        // the kernel, which would overflow again at every Bignum call. The `stay$`
        // copy of the wrapper checks the fixnum guards and then runs `plain$`.
        let (wrapper, slow) = (format!("_PLEON{suffix}"), format!("_PLEONslow${suffix}"));
        let from: SmallVec<[usize; 2]> = [wrapper, slow]
            .iter()
            .filter_map(|n| by_name.get(n))
            .flatten()
            .copied()
            .collect();
        if let Some(&proto) = from.first() {
            let cont_at = cont.0;
            let mut stay = funcs[proto].clone();
            stay.name = format!("_PLEONstay${suffix}");
            stay.external = false;
            stay.cont = false;
            for inst in stay.blocks.iter_mut().flat_map(|b| &mut b.insts) {
                if let Inst::CallStatic { func, .. } = inst
                    && func.0 as usize == fi
                {
                    *func = plain;
                }
            }
            let stay_id = FuncId(funcs.len() as u32);
            for inst in funcs[cont_at as usize]
                .blocks
                .iter_mut()
                .flat_map(|b| &mut b.insts)
            {
                if let Inst::CallStatic { func, .. } = inst
                    && (func.0 as usize == fi || from.contains(&(func.0 as usize)))
                {
                    *func = stay_id;
                }
            }
            stays.push((stay_id, proto));
            funcs.push(stay);
        }
        made = true;
    }
    if made {
        let mut quiet = funcs[0].quiet_callees.to_vec();
        quiet.resize(funcs.len(), false);
        for &(stay, proto) in &stays {
            quiet[stay.0 as usize] = quiet[proto];
        }
        for (q, f) in quiet.iter_mut().zip(funcs.iter()) {
            *q |= f.pure;
        }
        let quiet: Arc<[bool]> = quiet.into();
        for f in funcs.iter_mut() {
            f.quiet_callees = Arc::clone(&quiet);
        }
    }
}

// Not raw unless every copy converts: the copies call each other, so one
// calling convention holds for the whole chain.
fn make_raw(chain: &mut [Function], ids: std::ops::Range<u32>) -> bool {
    let calls = |f: FuncId| ids.contains(&f.0);
    let Some(conv) = (chain.iter())
        .map(|k| raw::to_raw(k, &calls))
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    for (k, r) in chain.iter_mut().zip(conv) {
        *k = r;
    }
    true
}

// Not a candidate: a body that reads or writes memory, raises, or calls
// anything but itself and its continuation would differ when run twice.
// Not one that tests a value for nil or compares tagged words: the kernel's
// overflow nil would read as a legitimate result.
fn pure_fix(f: &Function, fi: usize) -> Option<(FuncId, usize)> {
    if !f.name.starts_with("_PLEONfix$") || f.ret != Some(Repr::Tagged) || !f.ret_int {
        return None;
    }
    let cont = f.handoff?;
    if !(f.params().iter()).all(|&p| matches!(f.repr(p), Repr::Tagged | Repr::I64)) {
        return None;
    }
    let mut calls = 0;
    for inst in f.blocks.iter().flat_map(|b| &b.insts) {
        if inst.successors().any(|(t, _)| t.0 == 0) {
            return None;
        }
        match inst {
            Inst::CallStatic { func, .. } if func.0 as usize == fi => calls += 1,
            Inst::CallStatic { func, .. } if *func == cont => {}
            Inst::ICmp { a, b, .. } if f.repr(*a) != Repr::Tagged && f.repr(*b) != Repr::Tagged => {
            }
            Inst::ConstInt { .. }
            | Inst::ConstBool { .. }
            | Inst::ConstNil { .. }
            | Inst::IAddNsw { .. }
            | Inst::ISubNsw { .. }
            | Inst::IMulNsw { .. }
            | Inst::ISubWrap { .. }
            | Inst::Select { .. }
            | Inst::IAddOvf { .. }
            | Inst::ISubOvf { .. }
            | Inst::IMulOvf { .. }
            | Inst::IBit { .. }
            | Inst::IShift { .. }
            | Inst::BNot { .. }
            | Inst::Retag { .. }
            | Inst::HasBit { .. }
            | Inst::SetSite { .. }
            | Inst::SlowMark
            | Inst::Jump { .. }
            | Inst::Branch { .. }
            | Inst::Return { .. }
            | Inst::Unreachable => {}
            _ => return None,
        }
    }
    (calls > 0).then_some((cont, calls))
}

// Not a call to the continuation: nil, which no Integer result is, tells the
// caller to start over in `f$fix`, and running a pure body again is harmless.
fn kernel(f: &Function, fi: usize, cont: FuncId, next: FuncId) -> Function {
    let mut k = f.clone();
    k.handoff = None;
    k.handoff_blocks.clear();
    k.pure = true;
    for b in &mut k.blocks {
        b.insts.retain(|i| !matches!(i, Inst::SlowMark));
        for inst in &mut b.insts {
            match inst {
                Inst::CallStatic {
                    dst: Some(dst),
                    func,
                    ..
                } if *func == cont => *inst = Inst::ConstNil { dst: *dst },
                Inst::CallStatic { func, .. } if func.0 as usize == fi => *func = next,
                _ => {}
            }
        }
    }
    k
}

// Not the kernel again below a failed call: in `fact(n)` every level would
// rerun it to the same overflow, so the plain body recurses into itself.
fn try_kernel_first(f: &mut Function, kernel: FuncId, plain: FuncId, raw: bool) -> Function {
    let mut body = std::mem::replace(f, Function::new(f.name.clone()));
    body.name = body.name.replacen("_PLEONfix$", "_PLEONplain$", 1);
    f.ret = body.ret;
    f.rescue = body.rescue;
    f.ret_int = body.ret_int;
    f.quiet_callees = body.quiet_callees.clone();
    let args: Args = body
        .params()
        .iter()
        .map(|&p| f.param(body.repr(p)))
        .collect();
    let done = f.new_block();
    let slow = f.new_block();
    let dst = match raw {
        true => call_raw(f, kernel, &args, slow),
        false => {
            let dst = f.new_value(Repr::Tagged);
            let (test, fix) = super::speculate::emit_fixnum_test(f, dst);
            let entry = &mut f.blocks[0].insts;
            entry.push(Inst::CallStatic {
                dst: Some(dst),
                func: kernel,
                args: args.clone(),
            });
            entry.extend(test);
            entry.push(Inst::Branch {
                cond: fix,
                then_: Box::new((done, Args::new())),
                else_: Box::new((slow, Args::new())),
            });
            dst
        }
    };
    if raw {
        let at = f.blocks.len() - 1;
        f.blocks[at].insts.push(Inst::Jump {
            target: done,
            args: Args::new(),
        });
    }
    f.blocks[done.0 as usize]
        .insts
        .push(Inst::Return { value: Some(dst) });
    let out = f.new_value(Repr::Tagged);
    f.blocks[slow.0 as usize].insts.extend([
        Inst::CallStatic {
            dst: Some(out),
            func: plain,
            args,
        },
        Inst::Return { value: Some(out) },
    ]);
    f.cold.insert(slow);
    debug_assert!(f.validate().is_ok(), "{:?}", f.validate());
    body
}

// Not `emit_fixnum_test` on the result: a raw kernel gives up with i64::MIN,
// and a result past the fixnum range must not be tagged.
fn call_raw(f: &mut Function, kernel: FuncId, args: &Args, slow: BlockId) -> Value {
    let mut entry = Vec::with_capacity(4 * args.len() + 8);
    let one = f.new_value(Repr::I64);
    entry.push(Inst::ConstInt { dst: one, val: 1 });
    let mut xs = Args::new();
    for &a in args {
        let (word, x) = (f.new_value(Repr::I64), f.new_value(Repr::I64));
        entry.extend([
            Inst::Retag { dst: word, val: a },
            Inst::IBit {
                dst: x,
                op: BitOp::Sar,
                a: word,
                b: one,
            },
        ]);
        xs.push(x);
    }
    let (r, k, lost) = (
        f.new_value(Repr::I64),
        f.new_value(Repr::I64),
        f.new_value(Repr::I8),
    );
    let tag = f.new_block();
    entry.extend([
        Inst::CallStatic {
            dst: Some(r),
            func: kernel,
            args: xs,
        },
        Inst::ConstInt {
            dst: k,
            val: raw::GIVE_UP,
        },
        Inst::ICmp {
            dst: lost,
            op: CmpOp::Eq,
            a: r,
            b: k,
        },
        Inst::Branch {
            cond: lost,
            then_: Box::new((slow, Args::new())),
            else_: Box::new((tag, Args::new())),
        },
    ]);
    f.blocks[0].insts.extend(entry);
    let (half, word, dst) = (
        f.new_value(Repr::I64),
        f.new_value(Repr::I64),
        f.new_value(Repr::Tagged),
    );
    f.blocks[tag.0 as usize].insts.extend([
        Inst::IAddOvf {
            dst: half,
            a: r,
            b: r,
            on_ovf: slow,
        },
        Inst::IBit {
            dst: word,
            op: BitOp::Or,
            a: half,
            b: one,
        },
        Inst::Retag { dst, val: word },
    ]);
    f.fixnums.insert(dst);
    dst
}

// Not unrolled below the threshold: there a copy's base-case test depends
// on `n`, and the equal calls sit behind different tests that LLVM cannot
// merge.
// Not one `and` of the tests: its operands are I8, which `IBit` rejects.
fn dispatch(
    k: &mut Function,
    f: &Function,
    big: FuncId,
    small: FuncId,
    thresholds: &[(usize, i64)],
    raw: bool,
) {
    let repr = |r: Repr| if raw { Repr::I64 } else { r };
    let params: Args = (f.params().iter())
        .map(|&p| k.param(repr(f.repr(p))))
        .collect();
    let call = |k: &mut Function, block: BlockId, func| {
        let dst = k.new_value(repr(Repr::Tagged));
        k.blocks[block.0 as usize].insts.extend([
            Inst::CallStatic {
                dst: Some(dst),
                func,
                args: params.clone(),
            },
            Inst::Return { value: Some(dst) },
        ]);
    };
    let (big_b, small_b) = (k.new_block(), k.new_block());
    call(k, big_b, big);
    call(k, small_b, small);
    let mut at = BlockId(0);
    for (i, &(p, t)) in thresholds.iter().enumerate() {
        let (c, ge) = (k.new_value(Repr::I64), k.new_value(Repr::I8));
        let word = match k.repr(params[p]) {
            Repr::Tagged => k.new_value(Repr::I64),
            _ => params[p],
        };
        // Not the word's threshold on a raw `x`: `2x + 1 >= t` is `x >= floor(t / 2)`.
        let t = if raw { t.div_euclid(2) } else { t };
        let block = &mut k.blocks[at.0 as usize].insts;
        block.push(Inst::ConstInt { dst: c, val: t });
        if word != params[p] {
            block.push(Inst::Retag {
                dst: word,
                val: params[p],
            });
        }
        block.push(Inst::ICmp {
            dst: ge,
            op: CmpOp::Ge,
            a: word,
            b: c,
        });
        let pass = match i + 1 == thresholds.len() {
            true => big_b,
            false => k.new_block(),
        };
        k.blocks[at.0 as usize].insts.push(Inst::Branch {
            cond: ge,
            then_: Box::new((pass, Args::new())),
            else_: Box::new((small_b, Args::new())),
        });
        at = pass;
    }
    debug_assert!(k.validate().is_ok(), "{:?}", k.validate());
}

#[derive(Clone, Copy)]
struct Affine {
    param: Option<usize>,
    offset: i64,
}

struct Shrinking {
    params: Vec<(usize, i64, i64)>,
    folds: bool,
}

// Not a threshold for a param whose base-case tests are not all against a
// constant, or that some self call passes grown or swapped: no bound on the
// copies' tests follows from it (tak). Not folded caps for a test of anything
// else, a self call's result or a `n & 1` included: it stays in every copy.
fn shrinking_params(f: &Function, fi: usize) -> Shrinking {
    let cold_check = |t: super::BlockId| {
        let b = &f.blocks[t.0 as usize];
        f.handoff_blocks.contains(&t)
            || matches!(b.insts.last(), Some(Inst::Jump { target, .. }) if f.handoff_blocks.contains(target))
            || b.insts
                .iter()
                .any(|i| matches!(i, Inst::CallStatic { func, .. } if Some(*func) == f.handoff))
    };
    let mut reached = vec![false; f.blocks.len()];
    let mut work = vec![0usize];
    while let Some(b) = work.pop() {
        if !std::mem::replace(&mut reached[b], true) {
            for inst in &f.blocks[b].insts {
                work.extend(inst.successors().map(|(t, _)| t.0 as usize));
            }
        }
    }
    let mut folds = true;
    let ninsts: usize = f.blocks.iter().map(|b| b.insts.len()).sum();
    let mut defs: FxHashMap<Value, &Inst> =
        FxHashMap::with_capacity_and_hasher(ninsts, Default::default());
    for inst in f.blocks.iter().flat_map(|b| &b.insts) {
        if let Some(d) = inst.dst() {
            defs.insert(d, inst);
        }
    }
    let mut joins: FxHashMap<Value, Vec<Value>> = FxHashMap::default();
    for inst in f.blocks.iter().flat_map(|b| &b.insts) {
        for (t, args) in inst.successors() {
            for (&p, &a) in f.blocks[t.0 as usize].params.iter().zip(args) {
                joins.entry(p).or_default().push(a);
            }
        }
    }
    let params = f.params();
    let cx = Cx {
        params,
        defs: &defs,
        joins: &joins,
        memo: RefCell::default(),
    };
    let affine = |v: Value| cx.affine(v);
    fn collect(
        defs: &FxHashMap<Value, &Inst>,
        joins: &FxHashMap<Value, Vec<Value>>,
        v: Value,
        out: &mut Vec<(CmpOp, Value, Value)>,
        seen: &mut FxHashSet<Value>,
    ) -> bool {
        if !seen.insert(v) {
            return true;
        }
        if let Some(ins) = joins.get(&v) {
            return ins.iter().all(|&w| collect(defs, joins, w, out, seen));
        }
        match defs.get(&v) {
            Some(&&Inst::ICmp { op, a, b, .. }) => {
                out.push((op, a, b));
                true
            }
            Some(Inst::ConstBool { .. }) => true,
            _ => false,
        }
    }
    let tests = |v: Value, out: &mut Vec<(CmpOp, Value, Value)>| {
        collect(&defs, &joins, v, out, &mut FxHashSet::default())
    };
    let n = params.len();
    let mut bound: Vec<Option<i64>> = vec![None; n];
    let mut step: Vec<Option<i64>> = vec![Some(0); n];
    let mut tested_otherwise = vec![false; n];
    let mut tested = vec![false; n];
    let mut cmps = Vec::new();
    for (at, inst) in
        (f.blocks.iter().enumerate()).flat_map(|(i, b)| b.insts.iter().map(move |x| (i, x)))
    {
        match inst {
            Inst::CallStatic { func, args, .. } if func.0 as usize == fi => {
                for (p, &a) in args.iter().enumerate() {
                    step[p] = match (step[p], affine(a)) {
                        (
                            Some(s),
                            Some(Affine {
                                param: Some(q),
                                offset,
                            }),
                        ) if q == p && offset <= 0 => Some(s.max(-offset)),
                        _ => None,
                    };
                }
            }
            Inst::Branch { cond, then_, else_ } => {
                if !reached[at] || cold_check(then_.0) || cold_check(else_.0) {
                    continue;
                }
                cmps.clear();
                if !tests(*cond, &mut cmps) {
                    folds = false;
                }
                for &(op, a, b) in &cmps {
                    folds &= op != CmpOp::Ult;
                    match (affine(a), affine(b)) {
                        (
                            Some(Affine {
                                param: Some(p),
                                offset: o,
                            }),
                            Some(Affine {
                                param: None,
                                offset: c,
                            }),
                        )
                        | (
                            Some(Affine {
                                param: None,
                                offset: c,
                            }),
                            Some(Affine {
                                param: Some(p),
                                offset: o,
                            }),
                        ) => {
                            tested[p] = true;
                            let Some(edge) = c.checked_sub(o) else {
                                tested_otherwise[p] = true;
                                continue;
                            };
                            bound[p] = Some(bound[p].map_or(edge, |b| b.max(edge)));
                        }
                        (x, y) => {
                            folds = false;
                            for side in [x, y].into_iter().flatten() {
                                if let Some(p) = side.param {
                                    tested_otherwise[p] = true;
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let params: Vec<_> = (0..n)
        .filter_map(|p| match (bound[p], step[p], tested_otherwise[p]) {
            (Some(b), Some(s), false) if s > 0 => Some((p, b, s)),
            _ => None,
        })
        .collect();
    folds &= (0..n).all(|t| !tested[t] || params.iter().any(|&(p, ..)| p == t));
    Shrinking { params, folds }
}

struct Cx<'a> {
    params: &'a [Value],
    defs: &'a FxHashMap<Value, &'a Inst>,
    joins: &'a FxHashMap<Value, Vec<Value>>,
    // Not recomputed per use: joins fan out and a cycle would never end.
    memo: RefCell<FxHashMap<Value, Option<Affine>>>,
}

impl Cx<'_> {
    fn affine(&self, v: Value) -> Option<Affine> {
        if let Some(&hit) = self.memo.borrow().get(&v) {
            return hit;
        }
        self.memo.borrow_mut().insert(v, None);
        let out = self.compute(v);
        self.memo.borrow_mut().insert(v, out);
        out
    }

    fn compute(&self, v: Value) -> Option<Affine> {
        if let Some(p) = self.params.iter().position(|&q| q == v) {
            return Some(Affine {
                param: Some(p),
                offset: 0,
            });
        }
        let of = |w: Value| self.affine(w);
        let konst = |w: Value| of(w).filter(|a| a.param.is_none()).map(|a| a.offset);
        let shift = |a: Affine, by: Option<i64>| {
            Some(Affine {
                param: a.param,
                offset: a.offset.checked_add(by?)?,
            })
        };
        if let Some(ins) = self.joins.get(&v) {
            let (first, rest) = ins.split_first()?;
            let a = of(*first)?;
            return (rest.iter())
                .all(|&w| of(w).is_some_and(|b| b.param == a.param && b.offset == a.offset))
                .then_some(a);
        }
        match **self.defs.get(&v)? {
            Inst::ConstInt { val, .. } => Some(Affine {
                param: None,
                offset: val,
            }),
            Inst::Retag { val, .. } => of(val),
            Inst::IBit { op, a, b, .. } => {
                let (x, y) = (konst(a)?, konst(b)?);
                let offset = match op {
                    BitOp::And => x & y,
                    BitOp::Or => x | y,
                    BitOp::Xor => x ^ y,
                    BitOp::Sar => x.checked_shr(u32::try_from(y).ok()?)?,
                };
                Some(Affine {
                    param: None,
                    offset,
                })
            }
            Inst::IAddNsw { a, b, .. } | Inst::IAddOvf { a, b, .. } => {
                let (x, y) = (of(a), of(b));
                match y.filter(|y| y.param.is_none()) {
                    Some(c) => shift(x?, Some(c.offset)),
                    None => shift(y?, x.filter(|x| x.param.is_none()).map(|x| x.offset)),
                }
            }
            Inst::ISubNsw { a, b, .. }
            | Inst::ISubOvf { a, b, .. }
            | Inst::ISubWrap { a, b, .. } => shift(of(a)?, konst(b).and_then(i64::checked_neg)),
            _ => None,
        }
    }
}
