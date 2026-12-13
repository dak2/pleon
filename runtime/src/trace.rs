// Not a shadow-stack frame per call: that costs every call five memory
// operations, while this costs nothing until a raise.

use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};

use crate::Site;

#[repr(C)]
pub struct NativeFrame {
    prev: *const NativeFrame,
    ret: usize,
}

#[repr(C)]
struct Call {
    start: usize,
    end: usize,
    site: *const Site,
}

// Not left to generated code: `__start_pleon_bt` must resolve in a program
// that makes no call, and in the runtime's own tests.
#[cfg(not(target_os = "macos"))]
#[used]
#[unsafe(link_section = "pleon_bt")]
static mut NO_CALL: Call = Call {
    start: 0,
    end: 0,
    site: core::ptr::null(),
};

static SORTED: AtomicBool = AtomicBool::new(false);
static CALLS: AtomicPtr<Call> = AtomicPtr::new(core::ptr::null_mut());
static CALLS_LEN: AtomicUsize = AtomicUsize::new(0);

pub(crate) static STACK_END: AtomicUsize = AtomicUsize::new(usize::MAX);

#[cfg(target_os = "macos")]
fn section() -> (*mut Call, usize) {
    unsafe extern "C" {
        static _mh_execute_header: u8;
        fn getsectiondata(
            header: *const u8,
            segment: *const libc::c_char,
            section: *const libc::c_char,
            size: *mut libc::c_ulong,
        ) -> *mut u8;
    }
    let mut size = 0;
    // SAFETY: the main image's header, and NUL-terminated names.
    let at = unsafe {
        getsectiondata(
            &raw const _mh_execute_header,
            c"__DATA".as_ptr(),
            c"__pleon_bt".as_ptr(),
            &mut size,
        )
    };
    (at.cast(), size as usize / size_of::<Call>())
}

#[cfg(not(target_os = "macos"))]
fn section() -> (*mut Call, usize) {
    unsafe extern "C" {
        static mut __start_pleon_bt: Call;
        static mut __stop_pleon_bt: Call;
    }
    let (start, stop) = (&raw mut __start_pleon_bt, &raw mut __stop_pleon_bt);
    (start, (stop as usize - start as usize) / size_of::<Call>())
}

// Not sorted by the linker: entries come in object order, so the first
// lookup sorts them in place, which allocates nothing and so is safe in the
// stack-overflow handler. Not looked up again per frame: on macOS that is a
// call into dyld.
fn calls() -> &'static [Call] {
    if !SORTED.load(Ordering::Acquire) {
        let (at, n) = section();
        if at.is_null() || n == 0 {
            return &[];
        }
        // SAFETY: the section is writable, holds `n` entries, and the program
        // is single-threaded.
        unsafe { core::slice::from_raw_parts_mut(at, n) }.sort_unstable_by_key(|c| c.start);
        CALLS_LEN.store(n, Ordering::Relaxed);
        CALLS.store(at, Ordering::Relaxed);
        SORTED.store(true, Ordering::Release);
    }
    // SAFETY: `CALLS` and `CALLS_LEN` describe the sorted section.
    unsafe {
        core::slice::from_raw_parts(
            CALLS.load(Ordering::Relaxed),
            CALLS_LEN.load(Ordering::Relaxed),
        )
    }
}

fn site_of(ret: usize) -> Option<*const Site> {
    let calls = calls();
    let i = calls.partition_point(|c| c.start < ret).checked_sub(1)?;
    let c = &calls[i];
    (ret <= c.end).then_some(c.site)
}

fn on_stack(f: *const NativeFrame, above: usize) -> bool {
    let at = f as usize;
    at > above
        && at % align_of::<usize>() == 0
        && at.saturating_add(size_of::<NativeFrame>()) <= STACK_END.load(Ordering::Relaxed)
}

/// # Safety
/// `f` must be null or point into the stack below `STACK_END`.
pub(crate) unsafe fn is_frame(f: *const NativeFrame) -> bool {
    if !on_stack(f, 0) {
        return false;
    }
    // SAFETY: `f` lies in the stack.
    let (prev, ret) = unsafe { ((*f).prev, (*f).ret) };
    on_stack(prev, f as usize) && site_of(ret).is_some()
}

/// # Safety
/// `frame` must be null or a frame pointer of the running thread.
pub(crate) unsafe fn walk(frame: *const NativeFrame, mut each: impl FnMut(*const Site)) {
    let mut f = frame;
    // Not trusted past the stack: a frame outside generated code may use its
    // frame pointer register for data, so each link must go up the stack.
    while on_stack(f, 0) {
        // SAFETY: `f` lies in the stack.
        let (prev, ret) = unsafe { ((*f).prev, (*f).ret) };
        if let Some(site) = site_of(ret) {
            each(site);
        }
        if !on_stack(prev, f as usize) {
            break;
        }
        f = prev;
    }
}
