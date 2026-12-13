// Not a copy of the frames on each switch: optcarrot's PPU switches about
// once per CPU instruction, so a switch must cost a few dozen instructions.

use core::cell::UnsafeCell;
use core::ptr::null_mut;
use core::sync::atomic::Ordering;

use alloc::alloc::Layout;

use crate::exc::{KIND_FIBER, raise_kind};
use crate::gc::{self, Frame, pleon_gc_top};
use crate::trace::{NativeFrame, STACK_END};
use crate::{CLASS_FIBER, Header, Site, TAG_NIL};

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
compile_error!("fibers switch stacks only on x86-64 and arm64");

// Not smaller: deep recursion inside a fiber should reach as far as in CRuby.
const STACK_SIZE: usize = 1 << 20;
// Not the whole stack: pages are mapped lazily, so this is about what a
// fiber touches, and it lets the collector free fibers made in a loop.
const STACK_ACCOUNTED: usize = 64 * 1024;
// Not unbounded: a pooled stack keeps the pages it touched, so this caps what
// idle stacks hold while still covering the fiber-per-iteration loop.
const POOL: usize = 8;

const CREATED: u64 = 0;
const RESUMED: u64 = 1;
const SUSPENDED: u64 = 2;
const DONE: u64 = 3;

#[repr(C)]
struct Context {
    sp: usize,
    top: *mut Frame,
    end: usize,
    // Not shared: `$!` belongs to the fiber that is inside the `rescue`.
    errinfo: *mut Header,
}

#[repr(C)]
pub struct RFiber {
    header: Header,
    proc_: *mut Header,
    resumer: *mut RFiber,
    // Not mapped before the first resume: an unresumed fiber costs no stack.
    base: *mut u8,
    state: u64,
    ctx: Context,
}

struct Globals {
    current: *mut RFiber,
    root: Context,
    passed: u64,
    // Not unmapped yet: mmap + mprotect + munmap per fiber cost more than the
    // switch. The guard page stays intact in a pooled mapping.
    pool: [*mut u8; POOL],
    pooled: usize,
}

struct Global(UnsafeCell<Globals>);

// SAFETY: generated programs are single-threaded.
unsafe impl Sync for Global {}

static G: Global = Global(UnsafeCell::new(Globals {
    current: null_mut(),
    root: Context {
        sp: 0,
        top: null_mut(),
        end: 0,
        errinfo: null_mut(),
    },
    passed: TAG_NIL,
    pool: [null_mut(); POOL],
    pooled: 0,
}));

fn g() -> *mut Globals {
    G.0.get()
}

/// # Safety
/// `proc_` must be a live closure that takes no arguments and returns a tagged word.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_fiber_new(proc_: *mut Header) -> *mut RFiber {
    let f = gc::alloc(Layout::new::<RFiber>(), false, &[proc_.cast_const()])
        .as_ptr()
        .cast::<RFiber>();
    // SAFETY: a fresh allocation sized for an `RFiber`.
    unsafe {
        f.write(RFiber {
            header: Header {
                class_id: CLASS_FIBER,
                flags: 0,
                class: core::ptr::null(),
            },
            proc_,
            resumer: null_mut(),
            base: null_mut(),
            state: CREATED,
            ctx: Context {
                sp: 0,
                top: null_mut(),
                end: 0,
                errinfo: null_mut(),
            },
        });
    }
    f
}

/// # Safety
/// `f` must be a live fiber; `site` and `frame` as for `crate::raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_fiber_resume(
    f: *mut RFiber,
    site: *const Site,
    frame: *const NativeFrame,
) -> u64 {
    // SAFETY: the caller passes a live fiber; single-threaded.
    unsafe {
        if (*f).state != SUSPENDED && ((*f).state != CREATED || !start(f)) {
            refuse(f, site, frame);
            return TAG_NIL;
        }
        (*f).resumer = (*g()).current;
        (*f).state = RESUMED;
        transfer(f);
        // Not left to the collector: fibers kept in an Array would run the
        // process out of mappings long before they are collected.
        if (*f).state == DONE {
            unmap(f);
        }
        (*g()).passed
    }
}

// Not returning a value: `resume` takes no arguments, so `Fiber.yield` gives nil.
/// # Safety
/// `value` must be a tagged word; `site` and `frame` as for `crate::raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_fiber_yield(
    value: u64,
    site: *const Site,
    frame: *const NativeFrame,
) {
    // SAFETY: single-threaded; the current fiber is live while it runs.
    unsafe {
        let f = (*g()).current;
        if f.is_null() {
            let msg = "attempt to yield on a not resumed fiber";
            raise_kind(site, frame, KIND_FIBER, format_args!("{msg}"));
            return;
        }
        (*f).state = SUSPENDED;
        let to = core::mem::replace(&mut (*f).resumer, null_mut());
        (*g()).passed = value;
        transfer(to);
    }
}

// Not returning: a fiber runs its block from here, on its own stack, and
// nothing below this frame on that stack is a caller.
extern "C" fn entry() -> ! {
    // SAFETY: `resume` made this fiber current, and its block is a closure.
    unsafe {
        let f = (*g()).current;
        let p = (*f).proc_;
        let call = p
            .cast::<u8>()
            .add(crate::CLOSURE_FN as usize)
            .cast::<extern "C" fn(*mut Header) -> u64>()
            .read();
        let value = call(p);
        (*f).state = DONE;
        // Not the block's result after a raise: it is whatever the block
        // left, and the raise goes on in the resumer.
        let raised = crate::exc::pleon_rt_exc_class.load(Ordering::Relaxed) != 0;
        (*g()).passed = if raised { TAG_NIL } else { value };
        let to = core::mem::replace(&mut (*f).resumer, null_mut());
        transfer(to);
    }
    unreachable!("a finished fiber was resumed");
}

// Not inlined into `resume`: its register pressure would be paid on every
// switch, and a refusal is the rare path.
// SAFETY: `f` must be a live fiber that failed to be resumed or start.
#[cold]
#[inline(never)]
unsafe fn refuse(f: *mut RFiber, site: *const Site, frame: *const NativeFrame) {
    // SAFETY: `f` is live; single-threaded.
    unsafe {
        let msg = match (*f).state {
            DONE => "attempt to resume a terminated fiber",
            RESUMED if (*g()).current == f => "attempt to resume the current fiber",
            RESUMED => "attempt to resume a resuming fiber",
            _ => "can't alloc machine stack to fiber",
        };
        raise_kind(site, frame, KIND_FIBER, format_args!("{msg}"));
    }
}

// SAFETY: `f` must be a live fiber that has not started.
#[cold]
#[inline(never)]
unsafe fn start(f: *mut RFiber) -> bool {
    let page = crate::overflow::page_size();
    // SAFETY: a pooled stack is an unowned mapping with its guard in place;
    // otherwise a fresh anonymous mapping whose first page becomes the guard.
    unsafe {
        let gl = g();
        if (*gl).pooled > 0 {
            (*gl).pooled -= 1;
            let base = (*gl).pool[(*gl).pooled];
            let end = base.add(page + STACK_SIZE) as usize;
            (*f).base = base;
            (*f).ctx = Context {
                sp: initial_sp(end),
                top: null_mut(),
                end,
                errinfo: null_mut(),
            };
            gc::account(STACK_ACCOUNTED);
            return true;
        }
        let flags = libc::MAP_PRIVATE | libc::MAP_ANON | map_extra();
        let base = libc::mmap(
            null_mut(),
            STACK_SIZE + page,
            libc::PROT_READ | libc::PROT_WRITE,
            flags,
            -1,
            0,
        );
        if base == libc::MAP_FAILED {
            return false;
        }
        if libc::mprotect(base, page, libc::PROT_NONE) != 0 {
            libc::munmap(base, STACK_SIZE + page);
            return false;
        }
        let base = base.cast::<u8>();
        let end = base.add(page + STACK_SIZE) as usize;
        (*f).base = base;
        (*f).ctx = Context {
            sp: initial_sp(end),
            top: null_mut(),
            end,
            errinfo: null_mut(),
        };
    }
    gc::account(STACK_ACCOUNTED);
    true
}

#[cfg(target_os = "linux")]
fn map_extra() -> libc::c_int {
    libc::MAP_NORESERVE | libc::MAP_STACK
}

#[cfg(not(target_os = "linux"))]
fn map_extra() -> libc::c_int {
    0
}

// Not inlined: the switch must be a real call, so the compiler keeps only
// callee-saved registers live across it.
// SAFETY: `to` must be null (the root) or a fiber started and not running.
#[inline(never)]
unsafe fn transfer(to: *mut RFiber) {
    // SAFETY: single-threaded; both contexts belong to live fibers or the root.
    unsafe {
        let g = g();
        let from = match (*g).current {
            f if f.is_null() => &raw mut (*g).root,
            f => &raw mut (*f).ctx,
        };
        let into = match to {
            f if f.is_null() => &raw mut (*g).root,
            f => &raw mut (*f).ctx,
        };
        (*from).top = pleon_gc_top.load(Ordering::Relaxed);
        (*from).end = STACK_END.load(Ordering::Relaxed);
        (*from).errinfo = crate::exc::pleon_rt_errinfo_get();
        (*g).current = to;
        pleon_gc_top.store((*into).top, Ordering::Relaxed);
        STACK_END.store((*into).end, Ordering::Relaxed);
        crate::exc::pleon_rt_errinfo_set((*into).errinfo);
        switch(&raw mut (*from).sp, (*into).sp);
    }
}

// Not a random frame pointer: a zero one ends backtraces at `entry`.
#[cfg(target_arch = "x86_64")]
fn initial_sp(end: usize) -> usize {
    // Not `end - 56`: `entry` starts as if called, with `rsp + 8` 16-aligned.
    let sp = (end & !15) - 64;
    // SAFETY: the words lie in the fresh stack.
    unsafe {
        core::ptr::write_bytes(sp as *mut usize, 0, 8);
        (sp as *mut usize).add(6).write(entry as *const () as usize);
    }
    sp
}

#[cfg(target_arch = "aarch64")]
fn initial_sp(end: usize) -> usize {
    let sp = (end & !15) - 160;
    // SAFETY: the words lie in the fresh stack.
    unsafe {
        core::ptr::write_bytes(sp as *mut usize, 0, 20);
        (sp as *mut usize)
            .add(11)
            .write(entry as *const () as usize);
    }
    sp
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
unsafe extern "C" fn switch(from: *mut usize, to: usize) {
    core::arch::naked_asm!(
        "push rbp",
        "push rbx",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "mov [rdi], rsp",
        "mov rsp, rsi",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rbx",
        "pop rbp",
        "ret",
    )
}

#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
unsafe extern "C" fn switch(from: *mut usize, to: usize) {
    core::arch::naked_asm!(
        "sub sp, sp, #160",
        "stp x19, x20, [sp, #0]",
        "stp x21, x22, [sp, #16]",
        "stp x23, x24, [sp, #32]",
        "stp x25, x26, [sp, #48]",
        "stp x27, x28, [sp, #64]",
        "stp x29, x30, [sp, #80]",
        "stp d8, d9, [sp, #96]",
        "stp d10, d11, [sp, #112]",
        "stp d12, d13, [sp, #128]",
        "stp d14, d15, [sp, #144]",
        "mov x2, sp",
        "str x2, [x0]",
        "mov sp, x1",
        "ldp x19, x20, [sp, #0]",
        "ldp x21, x22, [sp, #16]",
        "ldp x23, x24, [sp, #32]",
        "ldp x25, x26, [sp, #48]",
        "ldp x27, x28, [sp, #64]",
        "ldp x29, x30, [sp, #80]",
        "ldp d8, d9, [sp, #96]",
        "ldp d10, d11, [sp, #112]",
        "ldp d12, d13, [sp, #128]",
        "ldp d14, d15, [sp, #144]",
        "add sp, sp, #160",
        "ret",
    )
}

// Not the running fiber's frames: `pleon_gc_top` holds those.
pub fn roots(mut mark: impl FnMut(*mut Header)) {
    // SAFETY: single-threaded; the root's saved chain is live while away.
    unsafe {
        let g = g();
        if !(*g).current.is_null() {
            mark((*g).current.cast());
            chain((*g).root.top, &mut mark);
            marked((*g).root.errinfo, &mut mark);
        }
    }
}

/// # Safety
/// `f` must be a live fiber.
pub unsafe fn trace(f: *mut Header, mut mark: impl FnMut(*mut Header)) {
    // SAFETY: the caller passes a live fiber.
    unsafe {
        let f = f.cast::<RFiber>();
        mark((*f).proc_);
        mark((*f).resumer.cast());
        let away = matches!((*f).state, RESUMED | SUSPENDED) && (*g()).current != f;
        if away {
            chain((*f).ctx.top, &mut mark);
            marked((*f).ctx.errinfo, &mut mark);
        }
    }
}

fn marked(p: *mut Header, mark: &mut impl FnMut(*mut Header)) {
    if !p.is_null() {
        mark(p);
    }
}

// SAFETY: `top` must be null or a saved shadow-stack chain.
unsafe fn chain(mut top: *mut Frame, mark: &mut impl FnMut(*mut Header)) {
    while !top.is_null() {
        // SAFETY: each frame lists its slots and links the one below.
        unsafe {
            let slots = core::slice::from_raw_parts((*top).slots.as_ptr(), (*top).len);
            for &p in slots {
                mark(p);
            }
            top = (*top).prev;
        }
    }
}

pub fn owned_bytes(f: *mut Header) -> usize {
    // SAFETY: the caller passes a live fiber.
    let started = unsafe { !(*f.cast::<RFiber>()).base.is_null() };
    if started { STACK_ACCOUNTED } else { 0 }
}

/// # Safety
/// Nothing may reach `f` any more, and it must not be running.
pub unsafe fn release(f: *mut Header) {
    // SAFETY: the caller owns the dead fiber.
    unsafe {
        unmap(f.cast());
    }
}

// SAFETY: `f` must be a live fiber that is not running on its stack.
unsafe fn unmap(f: *mut RFiber) {
    // SAFETY: the caller guarantees nothing runs on the stack.
    unsafe {
        let base = (*f).base;
        if !base.is_null() {
            let gl = g();
            if (*gl).pooled < POOL {
                (*gl).pool[(*gl).pooled] = base;
                (*gl).pooled += 1;
            } else {
                libc::munmap(base.cast(), STACK_SIZE + crate::overflow::page_size());
            }
            (*f).base = null_mut();
        }
    }
}

pub fn in_guard(addr: usize) -> bool {
    // SAFETY: single-threaded; read from the fault handler of this thread.
    unsafe {
        let f = (*g()).current;
        if f.is_null() {
            return false;
        }
        let base = (*f).base as usize;
        (base..base + crate::overflow::page_size()).contains(&addr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::gc::tests::SERIAL;

    #[repr(C)]
    struct Closure {
        header: Header,
        call: extern "C" fn(*mut Header) -> u64,
    }

    static NO_SLOTS: [u32; 1] = [0];

    fn closure(call: extern "C" fn(*mut Header) -> u64) -> *mut Header {
        Box::into_raw(Box::new(Closure {
            header: Header {
                class_id: crate::CLASS_PROC,
                flags: crate::FLAG_STATIC,
                class: NO_SLOTS.as_ptr(),
            },
            call,
        }))
        .cast()
    }

    fn int(n: u64) -> u64 {
        (n << 1) | 1
    }

    extern "C" fn counts(_: *mut Header) -> u64 {
        let mut sum = 0;
        for i in 1..=3 {
            sum += i;
            // SAFETY: called inside a fiber.
            unsafe { pleon_rt_fiber_yield(int(i), core::ptr::null(), core::ptr::null()) };
        }
        int(sum * 10)
    }

    #[test]
    fn resume_runs_until_each_yield_then_returns_the_result() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let f = unsafe { pleon_rt_fiber_new(closure(counts)) };
        let none = core::ptr::null();
        let got: Vec<u64> = (0..4)
            .map(|_| unsafe { pleon_rt_fiber_resume(f, none, none.cast()) })
            .collect();
        assert_eq!(got, [int(1), int(2), int(3), int(60)]);
        assert_eq!(unsafe { (*f).state }, DONE);
        assert!(unsafe { (*g()).current }.is_null());
        assert!(unsafe { (*f).base }.is_null());
        unsafe { release(f.cast()) };
    }

    extern "C" fn returns(_: *mut Header) -> u64 {
        int(1)
    }

    #[test]
    fn finished_fibers_give_their_stacks_back_at_once() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let none = core::ptr::null();
        let c = closure(returns);
        for _ in 0..70_000 {
            // SAFETY: the fiber is live until the next allocation.
            unsafe {
                let f = pleon_rt_fiber_new(c);
                assert_eq!(pleon_rt_fiber_resume(f, none, none.cast()), int(1));
                assert!((*f).base.is_null());
                // Pooled, not mapped afresh: the next fiber reuses it.
                assert!((*g()).pooled >= 1);
            }
        }
    }

    extern "C" fn nested(_: *mut Header) -> u64 {
        let none = core::ptr::null();
        // SAFETY: the inner fiber is live, and this runs inside a fiber.
        unsafe {
            let inner = pleon_rt_fiber_new(closure(counts));
            let first = pleon_rt_fiber_resume(inner, none, none.cast());
            pleon_rt_fiber_yield(first, none, none.cast());
            let second = pleon_rt_fiber_resume(inner, none, none.cast());
            release(inner.cast());
            second
        }
    }

    #[test]
    fn a_fiber_resumes_another_and_yields_back_to_its_own_resumer() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let none = core::ptr::null();
        let outer = unsafe { pleon_rt_fiber_new(closure(nested)) };
        let a = unsafe { pleon_rt_fiber_resume(outer, none, none.cast()) };
        let b = unsafe { pleon_rt_fiber_resume(outer, none, none.cast()) };
        assert_eq!((a, b), (int(1), int(2)));
        unsafe { release(outer.cast()) };
    }

    #[test]
    fn a_running_fiber_roots_the_roots_shadow_stack() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        extern "C" fn roots_seen(_: *mut Header) -> u64 {
            let mut seen = Vec::new();
            roots(|p| seen.push(p as usize));
            int(seen.len() as u64)
        }
        let none = core::ptr::null();
        let f = unsafe { pleon_rt_fiber_new(closure(roots_seen)) };
        let got = unsafe { pleon_rt_fiber_resume(f, none, none.cast()) };
        assert_eq!(got, int(1));
        unsafe { release(f.cast()) };
    }
}
