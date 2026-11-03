// Deep recursion ends with CRuby's `stack level too deep` report instead of
// a bare SIGSEGV.
//
// Not rescuable: pending exceptions have no landing point in a signal
// handler, and adding one (setjmp per `begin`) costs every program.

use std::io::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::gc::{Frame, pleon_gc_top};
use crate::{SiteFrame, c_str, site_frames};

const ALT_STACK: usize = 64 * 1024;
// CRuby's TRACE_HEAD, TRACE_TAIL and TRACE_MAX, counted in frames.
const HEAD: usize = 9;
const TAIL: usize = 4;
const MAX: usize = 18;
const RING: usize = MAX - HEAD;

static STACK_TOP: AtomicUsize = AtomicUsize::new(0);
static STACK_LIMIT: AtomicUsize = AtomicUsize::new(0);
static STACK_END: AtomicUsize = AtomicUsize::new(0);
static PAGE: AtomicUsize = AtomicUsize::new(4096);
// How far above the fault the caller's frame may sit.
const SCAN: usize = 64 * 1024;
// Not the exact base: `STACK_TOP` is a local of `pleon_rt_init`, and the
// outermost frame sits near it, above or below.
const BASE_SLACK: usize = 1 << 20;

pub fn init() {
    let probe = 0u8;
    STACK_TOP.store(std::ptr::from_ref(&probe) as usize, Ordering::Relaxed);
    // SAFETY: plain libc calls on locals; the alternate stack is leaked so it
    // outlives every signal.
    unsafe {
        let mut lim: libc::rlimit = std::mem::zeroed();
        let limit = if libc::getrlimit(libc::RLIMIT_STACK, &mut lim) == 0
            && lim.rlim_cur != libc::RLIM_INFINITY
        {
            lim.rlim_cur as usize
        } else {
            8 << 20
        };
        STACK_LIMIT.store(limit, Ordering::Relaxed);
        let end = stack_end().unwrap_or(std::ptr::from_ref(&probe) as usize);
        STACK_END.store(end, Ordering::Relaxed);
        let page = libc::sysconf(libc::_SC_PAGESIZE);
        if page > 0 {
            PAGE.store(page as usize, Ordering::Relaxed);
        }
        let stack = Box::leak(vec![0u8; ALT_STACK].into_boxed_slice());
        let ss = libc::stack_t {
            ss_sp: stack.as_mut_ptr().cast(),
            ss_flags: 0,
            ss_size: ALT_STACK,
        };
        if libc::sigaltstack(&ss, std::ptr::null_mut()) != 0 {
            return;
        }
        let mut act: libc::sigaction = std::mem::zeroed();
        act.sa_sigaction = on_fault as *const () as usize;
        act.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
        libc::sigemptyset(&mut act.sa_mask);
        libc::sigaction(libc::SIGSEGV, &act, std::ptr::null_mut());
        libc::sigaction(libc::SIGBUS, &act, std::ptr::null_mut());
    }
}

// The highest address of the main thread's stack: frames are read up to it.
#[cfg(target_os = "macos")]
fn stack_end() -> Option<usize> {
    // SAFETY: queries the calling thread.
    let end = unsafe { libc::pthread_get_stackaddr_np(libc::pthread_self()) } as usize;
    (end != 0).then_some(end)
}

#[cfg(target_os = "linux")]
fn stack_end() -> Option<usize> {
    // SAFETY: the attribute object is initialized by the first call and
    // destroyed after it is read.
    unsafe {
        let mut attr: libc::pthread_attr_t = std::mem::zeroed();
        if libc::pthread_getattr_np(libc::pthread_self(), &mut attr) != 0 {
            return None;
        }
        let (mut low, mut size) = (std::ptr::null_mut(), 0);
        let ok = libc::pthread_attr_getstack(&attr, &mut low, &mut size) == 0;
        libc::pthread_attr_destroy(&mut attr);
        ok.then(|| low as usize + size)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn stack_end() -> Option<usize> {
    None
}

// Not every fault: only one near the end of the main stack is recursion.
fn overflowed(addr: usize) -> bool {
    let (top, limit) = (
        STACK_TOP.load(Ordering::Relaxed),
        STACK_LIMIT.load(Ordering::Relaxed),
    );
    addr < top && (limit / 2..limit.saturating_mul(2)).contains(&(top - addr))
}

// Not `report`: it allocates, and the fault may have hit inside the allocator.
struct Sink {
    first: [*const SiteFrame; HEAD],
    last: [*const SiteFrame; RING],
    n: usize,
}

impl<'a> Extend<&'a SiteFrame> for Sink {
    fn extend<I: IntoIterator<Item = &'a SiteFrame>>(&mut self, iter: I) {
        for f in iter {
            if self.n < HEAD {
                self.first[self.n] = f;
            }
            self.last[self.n % RING] = f;
            self.n += 1;
        }
    }
}

struct Buf {
    bytes: [u8; 4096],
    len: usize,
}

impl Buf {
    fn push(&mut self, s: &[u8]) {
        let n = s.len().min(self.bytes.len() - self.len);
        self.bytes[self.len..self.len + n].copy_from_slice(&s[..n]);
        self.len += n;
    }

    fn num(&mut self, n: u64) {
        self.push(itoa::Buffer::new().format(n).as_bytes());
    }

    // SAFETY: `f` must be a compiler-emitted frame.
    unsafe fn frame(&mut self, f: *const SiteFrame) {
        // SAFETY: the caller passes a compiler-emitted frame.
        let f = unsafe { &*f };
        // SAFETY: its strings are NUL-terminated and static.
        let (file, label) = unsafe { (c_str(f.file), c_str(f.label)) };
        self.push(file);
        self.push(b":");
        self.num(f.line);
        self.push(b":in '");
        self.push(label);
        self.push(b"'");
    }
}

// One frame's own fields: above the fault, below the stack base, linked to
// an older (higher) frame or none, with a sane slot count and site.
// SAFETY: `f` must lie between `floor` and `hi`, which are mapped.
unsafe fn sane(f: *const Frame, floor: usize, hi: usize) -> bool {
    let at = f as usize;
    if at <= floor || at >= hi || at % align_of::<Frame>() != 0 {
        return false;
    }
    // SAFETY: `f` is mapped, between the fault and the stack base.
    let (prev, len, site) = unsafe { ((*f).prev, (*f).len, (*f).site) };
    let site = site as usize;
    let site_ok = site == 0 || (site % align_of::<usize>() == 0 && !(floor..hi).contains(&site));
    let prev_ok = prev.is_null() || (prev as usize > at && (prev as usize) < hi);
    len <= 1 << 16 && site_ok && prev_ok
}

// Whether every frame from `f` is sane and the last is the outermost one,
// which sits near where the runtime started.
// SAFETY: as for `sane`.
unsafe fn reaches_base(f: *const Frame, floor: usize, hi: usize) -> bool {
    let base = STACK_TOP.load(Ordering::Relaxed).saturating_sub(BASE_SLACK);
    let mut f = f;
    // SAFETY: each frame is checked before its link is followed.
    unsafe {
        while sane(f, floor, hi) {
            let prev = (*f).prev;
            if prev.is_null() {
                return f as usize >= base;
            }
            f = prev;
        }
    }
    false
}

// Not `backtrace_into`: the backend may publish a frame before writing it, so
// the newest one can sit in the faulting page with no link yet. The walk then
// starts from its caller's frame, the first full chain found above the fault.
// SAFETY: `floor` must be the last byte of the faulting page.
unsafe fn walk(floor: usize, sink: &mut Sink) {
    let hi = STACK_END.load(Ordering::Relaxed);
    let mut f: *const Frame = pleon_gc_top.load(Ordering::Relaxed);
    // SAFETY: frames are read only once `sane` placed them in the stack.
    unsafe {
        if !reaches_base(f, floor, hi) {
            let start = (floor + 1).next_multiple_of(align_of::<Frame>());
            f = (start..hi.min(start + SCAN))
                .step_by(align_of::<Frame>())
                .map(|at| at as *const Frame)
                .filter(|&c| {
                    sane(c, floor, hi) && ((*c).prev.is_null() || sane((*c).prev, floor, hi))
                })
                .find(|&c| reaches_base(c, floor, hi))
                .unwrap_or(std::ptr::null());
        }
        while !f.is_null() {
            sink.extend(site_frames((*f).site));
            f = (*f).prev;
        }
    }
}

extern "C" fn on_fault(sig: libc::c_int, info: *mut libc::siginfo_t, _: *mut libc::c_void) {
    // SAFETY: the kernel passes a valid `siginfo_t`.
    let addr = unsafe { (*info).si_addr() } as usize;
    if !overflowed(addr) {
        // SAFETY: returning re-runs the faulting instruction under the default action.
        unsafe { libc::signal(sig, libc::SIG_DFL) };
        return;
    }
    // Not `STDOUT.try_lock`: the fault may hit inside `with_stdout`, which
    // holds the lock, and the buffered output would be lost.
    let out = crate::STDOUT_WRITER.load(Ordering::Relaxed);
    if !out.is_null() {
        // SAFETY: the program is single-threaded and exits right after, so the
        // aliasing of the locked writer is never observed.
        let _ = unsafe { (*out).flush() };
    }
    let mut sink = Sink {
        first: [std::ptr::null(); HEAD],
        last: [std::ptr::null(); RING],
        n: 0,
    };
    // SAFETY: `walk` reads only frames above the faulting page.
    unsafe { walk(addr | (PAGE.load(Ordering::Relaxed) - 1), &mut sink) };
    let mut buf = Buf {
        bytes: [0; 4096],
        len: 0,
    };
    let n = sink.n;
    // SAFETY: every frame the sink kept is compiler-emitted.
    unsafe {
        if n > 0 {
            buf.frame(sink.first[0]);
            buf.push(b": ");
        }
        buf.push(b"stack level too deep (SystemStackError)\n");
        let head = n.min(HEAD);
        for &f in &sink.first[1.min(head)..head] {
            buf.push(b"\tfrom ");
            buf.frame(f);
            buf.push(b"\n");
        }
        let tail = if n > MAX {
            buf.push(b"\t ... ");
            buf.num((n - HEAD - TAIL) as u64);
            buf.push(b" levels...\n");
            TAIL
        } else {
            n - head
        };
        for i in n - tail..n {
            buf.push(b"\tfrom ");
            buf.frame(sink.last[i % RING]);
            buf.push(b"\n");
        }
        libc::write(2, buf.bytes.as_ptr().cast(), buf.len);
        libc::_exit(1);
    }
}
