use std::sync::Arc;

use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use super::{Args, FuncId, Function, Inst, Repr};

// Not deeper: a body with three self calls grows 3^d, and past 40 body
// copies in all (1 + 3 + 9 + 27, the root counted) LLVM spends more time than
// the unrolling saves. Not fewer: tak and tarai run 11% slower at 13 copies.
const MAX_COPIES: usize = 40;
const MAX_DEPTH: u32 = 4;
const MAX_INSTS: usize = 9000;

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
        let (mut depth, mut level, mut copies) = (0, 1usize, 1usize);
        while depth < MAX_DEPTH {
            level = level.saturating_mul(calls);
            let total = copies.saturating_add(level);
            if total > MAX_COPIES || insts.saturating_mul(total) > MAX_INSTS {
                break;
            }
            (depth, copies) = (depth + 1, total);
        }
        if depth == 0 {
            continue;
        }
        let base = funcs.len() as u32;
        let suffix = funcs[fi].name.trim_start_matches("_PLEONfix$").to_string();
        funcs.reserve(depth as usize + 2);
        for i in 0..=depth {
            let next = FuncId(base + (i + 1) % (depth + 1));
            let mut k = kernel(&funcs[fi], fi, cont, next);
            k.name = match i {
                0 => format!("_PLEONpure${suffix}"),
                _ => format!("_PLEONpure{i}${suffix}"),
            };
            k.always_inline = i > 0;
            funcs.push(k);
        }
        let plain = FuncId(funcs.len() as u32);
        let mut body = try_kernel_first(&mut funcs[fi], FuncId(base), plain);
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
fn try_kernel_first(f: &mut Function, kernel: FuncId, plain: FuncId) -> Function {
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
    let dst = f.new_value(Repr::Tagged);
    let (test, fix) = super::speculate::emit_fixnum_test(f, dst);
    let done = f.new_block();
    let slow = f.new_block();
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
