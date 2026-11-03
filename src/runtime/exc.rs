// The exception being raised, while `rescue` and `ensure` look for it.
//
// Not setjmp/longjmp: a raise records itself here and returns, and generated
// code tests `pleon_rt_exc_class` after each call that may raise, so locals
// stay in registers and frames unlink as functions return.

use std::alloc::Layout;
use std::cell::UnsafeCell;
use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::{
    ELEM_INT, Frame, Header, RArray, RString, Site, SiteFrame, array_pinned, c_str, class_name, gc,
    report,
};

// The errors the runtime raises itself, by kind: the glue lists each one's
// class, which the program numbers.
pub const EXC_KINDS: [&str; 9] = [
    "RangeError",
    "ZeroDivisionError",
    "IndexError",
    "KeyError",
    "ArgumentError",
    "FloatDomainError",
    "Math::DomainError",
    "RuntimeError",
    "SystemExit",
];
pub const KIND_RANGE: usize = 0;
pub const KIND_ZERO_DIVISION: usize = 1;
pub const KIND_INDEX: usize = 2;
pub const KIND_KEY: usize = 3;
pub const KIND_ARGUMENT: usize = 4;
pub const KIND_FLOAT_DOMAIN: usize = 5;
pub const KIND_MATH_DOMAIN: usize = 6;
pub const KIND_RUNTIME: usize = 7;
pub const KIND_SYSTEM_EXIT: usize = 8;

// Byte offsets of `Exception`'s `@message`, `@__backtrace` and `@__cause`.
pub const MESSAGE_OFFSET: u32 = 16;
pub const BACKTRACE_OFFSET: u32 = 24;
pub const CAUSE_OFFSET: u32 = 32;
// `SystemExit`'s `@status`, its first ivar after `Exception`'s.
pub const STATUS_OFFSET: u32 = 40;

/// What the runtime needs to build an exception of one kind.
#[repr(C)]
pub struct ExcKind {
    pub class_id: u64,
    pub size: u64,
    pub class: *const u32,
}

// SAFETY: the glue's table is read-only.
unsafe impl Sync for ExcKind {}

#[cfg(not(test))]
unsafe extern "C" {
    static pleon_rescue: u8;
    static pleon_exc_kinds: [ExcKind; EXC_KINDS.len()];
}

#[cfg(test)]
#[unsafe(no_mangle)]
static pleon_rescue: u8 = 0;
#[cfg(test)]
#[unsafe(no_mangle)]
static pleon_exc_kinds: [ExcKind; EXC_KINDS.len()] = [const {
    ExcKind {
        class_id: 0,
        size: 0,
        class: std::ptr::null(),
    }
}; EXC_KINDS.len()];

/// The pending exception's class ID, 0 when there is none. Generated code
/// reads it after calls that may raise and clears it where `rescue` lands.
// Not thread-local: generated code reads it with a plain load.
#[allow(non_upper_case_globals)]
#[unsafe(no_mangle)]
pub static pleon_rt_exc_class: AtomicU32 = AtomicU32::new(0);

// Not the object for the runtime's own errors: most are rescued without
// reading it, so it is built only when a clause binds it.
struct Pending {
    obj: *mut Header,
    // `$!`: what the innermost running clause or `ensure` handles, or null.
    errinfo: *mut Header,
    // For a runtime error without its object yet.
    cause: *mut Header,
    kind: usize,
    // The exit status, when `kind` is `KIND_SYSTEM_EXIT`.
    status: i64,
    message: String,
    note: *const u8,
    frames: Vec<*const SiteFrame>,
}

struct Global(UnsafeCell<Pending>);

// SAFETY: generated programs are single-threaded.
unsafe impl Sync for Global {}

static PENDING: Global = Global(UnsafeCell::new(Pending {
    obj: std::ptr::null_mut(),
    errinfo: std::ptr::null_mut(),
    cause: std::ptr::null_mut(),
    kind: 0,
    status: 0,
    message: String::new(),
    note: std::ptr::null(),
    frames: Vec::new(),
}));

// Not a scratch pointer the caller may write through: `pleon_rt_array_slot`
// is `dereferenceable`, so after a raise it returns this instead of null.
struct Scratch(UnsafeCell<u64>);

// SAFETY: as for `Global`.
unsafe impl Sync for Scratch {}

static SCRATCH: Scratch = Scratch(UnsafeCell::new(0));

pub fn scratch_slot() -> *mut u64 {
    SCRATCH.0.get()
}

// Not a `&mut`: a collection reads the pending object while a raise builds it.
fn pending() -> *mut Pending {
    PENDING.0.get()
}

#[cfg_attr(test, allow(unused_unsafe))]
pub fn rescuing() -> bool {
    // SAFETY: the glue defines it as a constant.
    unsafe { pleon_rescue != 0 }
}

#[cfg_attr(test, allow(unused_unsafe))]
fn kind_class(kind: usize) -> u32 {
    // SAFETY: the glue emits one entry per kind.
    unsafe { pleon_exc_kinds[kind].class_id as u32 }
}

fn class_word() -> u32 {
    pleon_rt_exc_class.load(Ordering::Relaxed)
}

/// The pending exception, for the collector.
pub fn roots(mut mark: impl FnMut(*mut Header)) {
    // SAFETY: single-threaded; nothing writes `Pending` while the collector runs.
    let p = unsafe { &*pending() };
    if class_word() != 0 {
        for obj in [p.obj, p.cause] {
            if !obj.is_null() {
                mark(obj);
            }
        }
    }
    if !p.errinfo.is_null() {
        mark(p.errinfo);
    }
}

/// `$!`.
#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_errinfo_get() -> *mut Header {
    // SAFETY: single-threaded.
    unsafe { (*pending()).errinfo }
}

/// Sets `$!`, as a clause or `ensure` does on entry and undoes on exit.
#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_errinfo_set(obj: *mut Header) {
    // SAFETY: single-threaded.
    unsafe { (*pending()).errinfo = obj }
}

struct FrameSink<'a>(&'a mut Vec<*const SiteFrame>);

impl<'a, 'b> Extend<&'a SiteFrame> for FrameSink<'b> {
    fn extend<I: IntoIterator<Item = &'a SiteFrame>>(&mut self, iter: I) {
        self.0.extend(iter.into_iter().map(std::ptr::from_ref));
    }
}

// SAFETY: `site` and `frame` as for `crate::raise_at`.
unsafe fn capture(site: *const Site, frame: *const Frame) {
    // SAFETY: single-threaded, and capturing never collects.
    let p = unsafe { &mut *pending() };
    p.frames.clear();
    // SAFETY: the caller passes its site and frame.
    unsafe {
        p.note = if site.is_null() {
            std::ptr::null()
        } else {
            (*site).note
        };
        crate::backtrace_into(site, frame, &mut FrameSink(&mut p.frames));
    }
}

/// Records a runtime error of `kind` as pending and returns, or reports it
/// and exits when the program has no `rescue` or the class is missing.
///
/// # Safety
/// `site` and `frame` as for `crate::raise_at`.
#[cold]
#[inline(never)]
pub unsafe fn raise_kind(
    site: *const Site,
    frame: *const Frame,
    kind: usize,
    msg: std::fmt::Arguments<'_>,
) {
    let class_id = kind_class(kind);
    if !rescuing() || class_id == 0 {
        // SAFETY: the caller passes its site and frame.
        unsafe { crate::raise_at(site, frame, EXC_KINDS[kind], msg) }
    }
    // SAFETY: single-threaded, and formatting never collects.
    unsafe {
        let p = &mut *pending();
        p.obj = std::ptr::null_mut();
        p.cause = p.errinfo;
        p.kind = kind;
        p.message.clear();
        let _ = p.message.write_fmt(msg);
        capture(site, frame);
    }
    pleon_rt_exc_class.store(class_id, Ordering::Relaxed);
}

// SAFETY: `obj` must be a live exception.
unsafe fn slot(obj: *mut Header, offset: u32) -> *mut *mut Header {
    // SAFETY: exceptions keep `@message` and `@__backtrace` at these offsets.
    unsafe { obj.cast::<u8>().add(offset as usize).cast() }
}

/// # Safety
/// `obj` must be a live exception, and `site` and `frame` as for
/// `crate::raise_at`.
// Not a fresh backtrace for an object raised before: like CRuby, it keeps
// where it was first raised.
pub unsafe fn raise_object(obj: *mut Header, site: *const Site, frame: *const Frame) {
    // SAFETY: the caller passes a live exception.
    unsafe {
        if !(*slot(obj, BACKTRACE_OFFSET)).is_null() {
            return pleon_rt_exc_restore(obj);
        }
        let errinfo = (*pending()).errinfo;
        let cause = slot(obj, CAUSE_OFFSET);
        if !errinfo.is_null() && errinfo != obj && (*cause).is_null() {
            *cause = errinfo;
        }
        (*pending()).obj = obj;
        capture(site, frame);
        pleon_rt_exc_class.store((*obj).class_id, Ordering::Relaxed);
    }
}

// SAFETY: there must be a pending exception.
unsafe fn materialize() -> *mut Header {
    let p = pending();
    // SAFETY: the pending object, when there is one, is live and rooted, and
    // the glue describes each kind. No reference into `Pending` lives across
    // an allocation, which may collect.
    unsafe {
        if (*p).obj.is_null() {
            let k = &pleon_exc_kinds[(*p).kind];
            let layout = Layout::from_size_align(k.size as usize, align_of::<u64>())
                .expect("the glue gives a valid size");
            let obj = gc::alloc(layout, true, &[]).as_ptr();
            obj.write(Header {
                class_id: k.class_id as u32,
                flags: 0,
                class: k.class,
            });
            (*p).obj = obj;
            let message = std::mem::take(&mut (*p).message);
            let msg = RString::new(&[message.as_bytes()], &[obj]);
            (*p).message = message;
            *slot(obj, MESSAGE_OFFSET) = msg.cast();
            *slot(obj, CAUSE_OFFSET) = std::mem::replace(&mut (*p).cause, std::ptr::null_mut());
            if (*p).kind == KIND_SYSTEM_EXIT {
                *obj.cast::<u8>().add(STATUS_OFFSET as usize).cast::<i64>() = (*p).status;
            }
        }
        let obj = (*p).obj;
        if (*slot(obj, BACKTRACE_OFFSET)).is_null() {
            let n = (*p).frames.len() + 1;
            let arr = array_pinned(n as i64, i64::from(ELEM_INT), &[obj]);
            let words = std::slice::from_raw_parts_mut((*arr).ptr, n);
            words[0] = (*p).note as u64;
            for (w, &f) in words[1..].iter_mut().zip(&(*p).frames) {
                *w = f as u64;
            }
            (*arr).len = n as i64;
            *slot(obj, BACKTRACE_OFFSET) = arr.cast();
        }
        obj
    }
}

/// The pending exception as an object, which stops pending: `rescue => e`
/// binds it, and `ensure` keeps it while it runs.
///
/// # Safety
/// There must be a pending exception.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_exc_take() -> *mut Header {
    // SAFETY: the caller checked that one is pending.
    let obj = unsafe { materialize() };
    pleon_rt_exc_class.store(0, Ordering::Relaxed);
    obj
}

/// Makes an object `pleon_rt_exc_take` gave pending again, as `ensure` does
/// once it has run.
///
/// # Safety
/// `obj` must be an exception `pleon_rt_exc_take` returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_exc_restore(obj: *mut Header) {
    // SAFETY: single-threaded, and restoring never collects. A taken
    // exception has its backtrace.
    unsafe {
        let p = &mut *pending();
        p.obj = obj;
        p.frames.clear();
        let arr = (*slot(obj, BACKTRACE_OFFSET)).cast::<RArray>();
        let words = std::slice::from_raw_parts((*arr).ptr, (*arr).len as usize);
        p.note = words[0] as usize as *const u8;
        p.frames
            .extend(words[1..].iter().map(|&w| w as usize as *const SiteFrame));
        pleon_rt_exc_class.store((*obj).class_id, Ordering::Relaxed);
    }
}

/// The status an uncaught exception ends the process with, if it is a
/// `SystemExit`, which exits without a report.
///
/// # Safety
/// `obj` must be a live exception.
// Not its subclasses: a program would have to declare them, and none does yet.
pub unsafe fn exit_status(obj: *mut Header) -> Option<i64> {
    let id = kind_class(KIND_SYSTEM_EXIT);
    // SAFETY: the caller passes a live exception; a SystemExit has `@status`.
    unsafe {
        (!obj.is_null() && id != 0 && (*obj).class_id == id)
            .then(|| *obj.cast::<u8>().add(STATUS_OFFSET as usize).cast::<i64>())
    }
}

fn exit_now(status: i64) -> ! {
    crate::pleon_rt_shutdown();
    std::process::exit(status as i32)
}

/// `exit(status)`: raises SystemExit so `ensure` runs and `rescue
/// SystemExit` may catch it.
///
/// # Safety
/// `site` and `frame` as for `crate::raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_exit(status: i64, site: *const Site, frame: *const Frame) {
    if !rescuing() || kind_class(KIND_SYSTEM_EXIT) == 0 {
        exit_now(status);
    }
    // SAFETY: single-threaded; the caller passes its site and frame.
    unsafe {
        (*pending()).status = status;
        raise_kind(site, frame, KIND_SYSTEM_EXIT, format_args!("exit"));
    }
}

/// `abort(msg)`: prints `msg`, then exits with status 1 the way `exit` does.
///
/// # Safety
/// `msg` must be null or a String, and `site` and `frame` as for `crate::raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_abort(
    msg: *const RString,
    site: *const Site,
    frame: *const Frame,
) {
    let text: std::borrow::Cow<'_, str> = if msg.is_null() {
        // SAFETY: `$!` is null or a live exception.
        let errinfo = unsafe { (*pending()).errinfo };
        if !errinfo.is_null() {
            let mut out = Vec::new();
            // SAFETY: `errinfo` is a live exception.
            unsafe { report_cause(errinfo, &mut out) };
            let _ = std::io::stderr().write_all(&out);
        }
        "exit".into()
    } else {
        // SAFETY: the caller passes a String.
        let bytes = unsafe { RString::bytes(msg) };
        let mut err = std::io::stderr().lock();
        let _ = err.write_all(bytes);
        let _ = err.write_all(b"\n");
        String::from_utf8_lossy(bytes)
    };
    if !rescuing() || kind_class(KIND_SYSTEM_EXIT) == 0 {
        exit_now(1);
    }
    // SAFETY: single-threaded; the caller passes its site and frame.
    unsafe {
        (*pending()).status = 1;
        raise_kind(site, frame, KIND_SYSTEM_EXIT, format_args!("{text}"));
    }
}

/// `exit!(status)`: no `ensure`, no flush.
#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_exit_now(status: i64) -> ! {
    // SAFETY: ends the process.
    unsafe { libc::_exit(status as i32) }
}

/// Bare `raise`: `$!` again, or a RuntimeError when nothing is handled.
///
/// # Safety
/// `site` and `frame` as for `crate::raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_reraise(site: *const Site, frame: *const Frame) {
    let errinfo = pleon_rt_errinfo_get();
    // SAFETY: `$!` is a raised exception, and the caller passes its site and frame.
    unsafe {
        if errinfo.is_null() {
            raise_kind(site, frame, KIND_RUNTIME, format_args!(""));
        } else {
            raise_object(errinfo, site, frame);
        }
    }
}

/// `Exception#message`: the message, or the class name without one.
///
/// # Safety
/// `obj` must be a live exception.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_exc_message(obj: *mut Header) -> *mut RString {
    // SAFETY: the caller passes a live exception.
    unsafe {
        let msg = *slot(obj, MESSAGE_OFFSET);
        if !msg.is_null() {
            return msg.cast();
        }
        let name = class_name((*obj).class_id);
        RString::new(&[name.as_bytes()], &[obj])
    }
}

/// Reports the pending exception the way CRuby reports an uncaught one,
/// then exits.
#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_uncaught() -> ! {
    // SAFETY: single-threaded, and reporting never collects.
    let p = unsafe { &*pending() };
    if p.obj.is_null() && p.kind == KIND_SYSTEM_EXIT {
        exit_now(p.status);
    }
    // SAFETY: the pending object is null or a live exception.
    if let Some(status) = unsafe { exit_status(p.obj) } {
        exit_now(status);
    }
    let (class, mut message, blank) = if p.obj.is_null() {
        (
            EXC_KINDS[p.kind],
            p.message.clone().into_bytes(),
            p.message.is_empty(),
        )
    } else {
        // SAFETY: the pending object is a live exception.
        unsafe {
            let class = class_name((*p.obj).class_id);
            let msg = (*slot(p.obj, MESSAGE_OFFSET)).cast::<RString>();
            if msg.is_null() {
                (class, class.as_bytes().to_vec(), false)
            } else {
                let bytes = RString::bytes(msg).to_vec();
                let blank = bytes.is_empty();
                (class, bytes, blank)
            }
        }
    };
    // SAFETY: notes are compiler-emitted C strings.
    message.extend_from_slice(unsafe { c_str(p.note) });
    // SAFETY: captured frames are compiler-emitted and static.
    let frames: Vec<&SiteFrame> = p.frames.iter().map(|&f| unsafe { &*f }).collect();
    crate::pleon_rt_shutdown();
    let mut out = report(&frames, class, &message, blank);
    let mut cause = if p.obj.is_null() {
        p.cause
    } else {
        // SAFETY: the pending object is a live exception.
        unsafe { *slot(p.obj, CAUSE_OFFSET) }
    };
    let mut shown: Vec<*mut Header> = Vec::new();
    while !cause.is_null() && !shown.contains(&cause) {
        shown.push(cause);
        // SAFETY: causes are live exceptions that were raised.
        unsafe {
            report_cause(cause, &mut out);
            cause = *slot(cause, CAUSE_OFFSET);
        }
    }
    let _ = std::io::stderr().write_all(&out);
    std::process::exit(1);
}

// Like CRuby, a cause is reported the way it would be if it were uncaught.
// SAFETY: `obj` must be a live exception.
unsafe fn report_cause(obj: *mut Header, out: &mut Vec<u8>) {
    // SAFETY: the caller passes a live exception; its backtrace, when it has
    // one, holds its site note and then compiler-emitted frames.
    unsafe {
        let class = class_name((*obj).class_id);
        let msg = (*slot(obj, MESSAGE_OFFSET)).cast::<RString>();
        let (mut message, blank) = if msg.is_null() {
            (class.as_bytes().to_vec(), false)
        } else {
            let bytes = RString::bytes(msg).to_vec();
            let blank = bytes.is_empty();
            (bytes, blank)
        };
        let arr = (*slot(obj, BACKTRACE_OFFSET)).cast::<RArray>();
        let words: &[u64] = if arr.is_null() {
            &[]
        } else {
            std::slice::from_raw_parts((*arr).ptr, (*arr).len as usize)
        };
        if let Some(&note) = words.first() {
            message.extend_from_slice(c_str(note as usize as *const u8));
        }
        let frames: Vec<&SiteFrame> = (words.iter().skip(1))
            .map(|&w| &*(w as usize as *const SiteFrame))
            .collect();
        out.extend_from_slice(&report(&frames, class, &message, blank));
    }
}
