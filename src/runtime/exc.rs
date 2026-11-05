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

use smallvec::SmallVec;

use crate::{
    ELEM_INT, ELEM_STRING, Header, NativeFrame, RArray, RString, Site, SiteFrame, array_pinned,
    c_str, class_name, gc,
};

// The errors the runtime raises itself, by kind: the glue lists each one's
// class, which the program numbers.
pub const EXC_KINDS: [&str; 13] = [
    "RangeError",
    "ZeroDivisionError",
    "IndexError",
    "KeyError",
    "ArgumentError",
    "FloatDomainError",
    "Math::DomainError",
    "RuntimeError",
    "SystemExit",
    "NoMatchingPatternError",
    "NoMatchingPatternKeyError",
    "NoMethodError",
    "TypeError",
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
pub const KIND_NO_MATCH: usize = 9;
pub const KIND_NO_MATCH_KEY: usize = 10;
pub const KIND_NO_METHOD: usize = 11;
pub const KIND_TYPE: usize = 12;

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

// What an uncaught report is rendering, so an override of `message` that
// ends the process by raising can be replaced by a blank message.
struct Report {
    root: *mut Header,
    // The exception whose override is running, or null.
    cur: *mut Header,
    failed: Vec<*mut Header>,
}

struct ReportGlobal(UnsafeCell<Report>);

// SAFETY: as for `Global`.
unsafe impl Sync for ReportGlobal {}

static REPORT: ReportGlobal = ReportGlobal(UnsafeCell::new(Report {
    root: std::ptr::null_mut(),
    cur: std::ptr::null_mut(),
    failed: Vec::new(),
}));

fn report() -> *mut Report {
    REPORT.0.get()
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
    // SAFETY: as above.
    let r = unsafe { &*report() };
    for &obj in std::iter::once(&r.root).chain(&r.failed) {
        if !obj.is_null() {
            mark(obj);
        }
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
unsafe fn capture(site: *const Site, frame: *const NativeFrame) {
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
    frame: *const NativeFrame,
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

/// # Safety
/// `subject` must be a live string and `reason` null or one; `site` and
/// `frame` as for `crate::raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_no_match(
    subject: *const crate::RString,
    reason: *const crate::RString,
    key: i64,
    site: *const Site,
    frame: *const NativeFrame,
) {
    let kind = if key != 0 {
        KIND_NO_MATCH_KEY
    } else {
        KIND_NO_MATCH
    };
    // SAFETY: the caller passes live strings and its site and frame.
    unsafe {
        let subject = String::from_utf8_lossy(crate::RString::bytes(subject));
        match reason.is_null() {
            true => raise_kind(site, frame, kind, format_args!("{subject}")),
            false => {
                let reason = String::from_utf8_lossy(crate::RString::bytes(reason));
                raise_kind(site, frame, kind, format_args!("{subject}: {reason}"))
            }
        }
    }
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
pub unsafe fn raise_object(obj: *mut Header, site: *const Site, frame: *const NativeFrame) {
    // SAFETY: the caller passes a live exception.
    unsafe {
        let errinfo = (*pending()).errinfo;
        let cause = slot(obj, CAUSE_OFFSET);
        if !errinfo.is_null() && errinfo != obj && (*cause).is_null() {
            *cause = errinfo;
        }
        if !(*slot(obj, BACKTRACE_OFFSET)).is_null() {
            return pleon_rt_exc_restore(obj);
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
pub unsafe extern "C" fn pleon_rt_exit(status: i64, site: *const Site, frame: *const NativeFrame) {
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
    frame: *const NativeFrame,
) {
    let text: std::borrow::Cow<'_, str> = if msg.is_null() {
        // SAFETY: `$!` is null or a live exception.
        let errinfo = unsafe { (*pending()).errinfo };
        if !errinfo.is_null() {
            // SAFETY: `errinfo` is a live exception.
            let out = unsafe { render(errinfo) };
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
pub unsafe extern "C" fn pleon_rt_reraise(site: *const Site, frame: *const NativeFrame) {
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
    // SAFETY: single-threaded; a pending exception exists.
    let obj = unsafe {
        let p = &*pending();
        if p.obj.is_null() && p.kind == KIND_SYSTEM_EXIT {
            exit_now(p.status);
        }
        if let Some(status) = exit_status(p.obj) {
            exit_now(status);
        }
        materialize()
    };
    // SAFETY: `obj` is a live exception with its backtrace.
    exit_reported(unsafe { render(obj) })
}

fn exit_reported(out: Vec<u8>) -> ! {
    let _ = std::io::stderr().write_all(&out);
    crate::pleon_rt_shutdown();
    std::process::exit(1);
}

// SAFETY: `root` must be a live exception with its backtrace.
unsafe fn render(root: *mut Header) -> Vec<u8> {
    let mut out = Vec::with_capacity(256);
    // SAFETY: single-threaded.
    unsafe {
        (*report()).root = root;
        write_report(root, &mut out, false, None);
        (*report()).root = std::ptr::null_mut();
    }
    out
}

/// Called where a program without `rescue` ends in a raise. While an
/// override of `message` runs under a report, the raise is the override's:
/// the report restarts with that exception's message blank.
pub fn fail_report() {
    // SAFETY: single-threaded.
    let root = unsafe {
        let r = &mut *report();
        if r.cur.is_null() {
            return;
        }
        r.failed
            .push(std::mem::replace(&mut r.cur, std::ptr::null_mut()));
        r.root
    };
    // SAFETY: `root` is the live exception being reported.
    exit_reported(unsafe { render(root) })
}

// Not a failure unless `full` is set: an uncaught report prints a blank
// message for a `message` that raises, while `full_message` propagates it,
// leaving the raised class set. `full` is the call site, which heads the
// report of an exception that was never raised.
// SAFETY: `obj` must be a live exception, and `full` null or a compiler-emitted site.
unsafe fn write_report(
    obj: *mut Header,
    out: &mut Vec<u8>,
    highlight: bool,
    full: Option<*const Site>,
) -> bool {
    let mut shown: SmallVec<[*mut Header; 4]> = SmallVec::new();
    let mut cur = obj;
    let origin = full.and_then(|site| {
        // SAFETY: the caller passes a compiler-emitted site.
        let first = unsafe { crate::site_frames(site) }.first()?;
        Some(SiteFrame {
            file: first.file,
            label: c"full_message".as_ptr().cast(),
            line: first.line,
        })
    });
    // SAFETY: causes are live exceptions; backtraces hold a site note and
    // then compiler-emitted frames.
    unsafe {
        while !cur.is_null() && !shown.contains(&cur) {
            shown.push(cur);
            let class = class_name((*cur).class_id);
            let (mut message, blank) = if full.is_some() {
                match message_of(cur) {
                    Ok(m) => m,
                    Err(raised) => {
                        pleon_rt_exc_class.store(raised, Ordering::Relaxed);
                        return false;
                    }
                }
            } else {
                report_message(cur)
            };
            let (note, frames) = backtrace_of(cur).unwrap_or((std::ptr::null(), &[]));
            let origin_ref = origin.as_ref();
            let origin_frame = origin_ref.as_slice();
            let frames = if frames.is_empty() {
                origin_frame
            } else {
                frames
            };
            message.extend_from_slice(c_str(note));
            crate::report_into(out, frames, class, &message, blank, highlight);
            cur = *slot(cur, CAUSE_OFFSET);
        }
    }
    true
}

// SAFETY: `obj` must be a live exception.
unsafe fn backtrace_of<'a>(obj: *mut Header) -> Option<(*const u8, &'a [&'a SiteFrame])> {
    // SAFETY: as for `write_report`.
    unsafe {
        let arr = (*slot(obj, BACKTRACE_OFFSET)).cast::<RArray>();
        if arr.is_null() {
            return None;
        }
        let words = std::slice::from_raw_parts((*arr).ptr, (*arr).len as usize);
        // A `u64` word holds a frame address, which is what a reference is.
        let frames =
            std::slice::from_raw_parts(words[1..].as_ptr().cast::<&SiteFrame>(), words.len() - 1);
        Some((words[0] as usize as *const u8, frames))
    }
}

type MessageFn = unsafe extern "C" fn(*mut Header) -> *mut RString;

#[repr(transparent)]
struct Overrides(*const Option<MessageFn>);

// SAFETY: the glue's tables are read-only.
unsafe impl Sync for Overrides {}

// Not one table: `message` falls back to `to_s`, which a class may override alone.
#[cfg(not(test))]
unsafe extern "C" {
    static pleon_exc_to_s: Overrides;
    static pleon_exc_message: Overrides;
}

#[cfg(test)]
#[unsafe(no_mangle)]
static pleon_exc_to_s: Overrides = Overrides(std::ptr::null());
#[cfg(test)]
#[unsafe(no_mangle)]
static pleon_exc_message: Overrides = Overrides(std::ptr::null());

#[cfg_attr(test, allow(unused_unsafe))]
unsafe fn overridden(table: &Overrides, obj: *mut Header) -> Option<MessageFn> {
    if table.0.is_null() {
        return None;
    }
    // SAFETY: the glue sizes the table to every class from `FIRST_USER_CLASS`.
    unsafe {
        *table
            .0
            .add(((*obj).class_id - crate::FIRST_USER_CLASS) as usize)
    }
}

/// # Safety
/// `obj` must be a live exception.
#[unsafe(export_name = "_PLEONException.I.initialize")]
pub unsafe extern "C" fn exception_initialize(obj: *mut Header, message: *mut Header, passed: i64) {
    // SAFETY: the caller passes a live exception.
    unsafe {
        *slot(obj, MESSAGE_OFFSET) = if passed > 0 {
            message
        } else {
            std::ptr::null_mut()
        };
    }
}

/// # Safety
/// `obj` must be a live exception.
#[unsafe(export_name = "_PLEONException.I.to_s")]
pub unsafe extern "C" fn exception_to_s(obj: *mut Header) -> *mut RString {
    // SAFETY: the caller passes a live exception.
    unsafe { pleon_rt_exc_message(obj) }
}

/// # Safety
/// `obj` must be a live exception.
#[unsafe(export_name = "_PLEONException.I.message")]
pub unsafe extern "C" fn exception_message(obj: *mut Header) -> *mut RString {
    // SAFETY: the caller passes a live exception; an override takes any.
    unsafe {
        match overridden(&pleon_exc_to_s, obj) {
            Some(to_s) => to_s(obj),
            None => pleon_rt_exc_message(obj),
        }
    }
}

/// # Safety
/// `obj` must be a live `SystemExit`.
#[unsafe(export_name = "_PLEONSystemExit.I.initialize")]
pub unsafe extern "C" fn system_exit_initialize(
    obj: *mut Header,
    message: *mut Header,
    passed: i64,
) {
    // SAFETY: the caller passes a live SystemExit.
    unsafe {
        exception_initialize(obj, message, passed);
        *obj.cast::<u8>().add(STATUS_OFFSET as usize).cast::<i64>() = 0;
    }
}

/// # Safety
/// `obj` must be a live `SystemExit`.
#[unsafe(export_name = "_PLEONSystemExit.I.status")]
pub unsafe extern "C" fn system_exit_status(obj: *mut Header) -> i64 {
    // SAFETY: the caller passes a live SystemExit.
    unsafe { *obj.cast::<u8>().add(STATUS_OFFSET as usize).cast::<i64>() }
}

/// # Safety
/// `obj` must be a live `SystemExit`.
#[unsafe(export_name = "_PLEONSystemExit.I.success$3f$")]
pub unsafe extern "C" fn system_exit_success(obj: *mut Header) -> u8 {
    // SAFETY: the caller passes a live SystemExit.
    u8::from(unsafe { system_exit_status(obj) } == 0)
}

/// The message CRuby prints for `obj`: its `message`, which a program may
/// override, and whether it is blank.
///
/// # Safety
/// `obj` must be a live exception.
// Not the override's own exception if it raises: CRuby reports a blank message.
pub unsafe fn report_message(obj: *mut Header) -> (Vec<u8>, bool) {
    // SAFETY: single-threaded.
    unsafe {
        if (*report()).failed.contains(&obj) {
            return (Vec::new(), true);
        }
        (*report()).cur = obj;
    }
    let saved = pleon_rt_exc_class.load(Ordering::Relaxed);
    // SAFETY: the caller passes a live exception.
    let message = unsafe { message_of(obj) };
    pleon_rt_exc_class.store(saved, Ordering::Relaxed);
    // SAFETY: single-threaded.
    unsafe { (*report()).cur = std::ptr::null_mut() };
    message.unwrap_or((Vec::new(), true))
}

/// Like `report_message`, but the class an override raised is left set.
///
/// # Safety
/// `obj` must be a live exception.
#[cfg_attr(test, allow(unused_unsafe))]
unsafe fn message_of(obj: *mut Header) -> Result<(Vec<u8>, bool), u32> {
    // SAFETY: the caller passes a live exception.
    let overrides =
        unsafe { overridden(&pleon_exc_message, obj).or_else(|| overridden(&pleon_exc_to_s, obj)) };
    let Some(method) = overrides else {
        // SAFETY: the caller passes a live exception; a set `@message` is a String.
        unsafe {
            let msg = (*slot(obj, MESSAGE_OFFSET)).cast::<RString>();
            if msg.is_null() {
                return Ok((class_name((*obj).class_id).as_bytes().to_vec(), false));
            }
            let bytes = RString::bytes(msg).to_vec();
            let blank = bytes.is_empty();
            return Ok((bytes, blank));
        }
    };
    let saved = pleon_rt_exc_class.swap(0, Ordering::Relaxed);
    // Not unrooted while user code runs: `$!` is a root.
    let errinfo = pleon_rt_errinfo_get();
    pleon_rt_errinfo_set(obj);
    // SAFETY: the method takes any exception and returns a String.
    let msg = unsafe { method(obj) };
    let raised = pleon_rt_exc_class.swap(saved, Ordering::Relaxed);
    pleon_rt_errinfo_set(errinfo);
    if raised != 0 || msg.is_null() {
        return Err(raised);
    }
    // SAFETY: `msg` is a String unless the method raised.
    let bytes = unsafe { RString::bytes(msg).to_vec() };
    let blank = bytes.is_empty();
    Ok((bytes, blank))
}

/// `Exception#full_message`: the report CRuby would print if `obj` were
/// uncaught. `highlight` is 0, 1, or -1 for whether stderr is a terminal.
///
/// # Safety
/// `obj` must be a live exception, and `site` as for `crate::raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_exc_full_message(
    obj: *mut Header,
    highlight: i64,
    site: *const Site,
    _frame: *const NativeFrame,
) -> *mut RString {
    let highlight = match highlight {
        // SAFETY: a plain query of fd 2.
        -1 => unsafe { libc::isatty(2) == 1 },
        h => h != 0,
    };
    let mut out = Vec::with_capacity(256);
    // SAFETY: the caller passes a live exception and its site.
    if unsafe { write_report(obj, &mut out, highlight, Some(site)) } {
        RString::new(&[&out], &[obj])
    } else {
        std::ptr::null_mut()
    }
}

/// `Exception#backtrace`: one `file:line:in 'label'` String per frame, or
/// nil before it is raised.
///
/// # Safety
/// `obj` must be a live exception.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_exc_backtrace(obj: *mut Header) -> *mut RArray {
    // SAFETY: the caller passes a live exception.
    let Some((_, frames)) = (unsafe { backtrace_of(obj) }) else {
        return std::ptr::null_mut();
    };
    let n = frames.len();
    let arr = array_pinned(n as i64, i64::from(ELEM_STRING), &[obj]);
    let mut line = Vec::with_capacity(64);
    for (i, f) in frames.iter().enumerate() {
        line.clear();
        crate::frame_line(&mut line, f);
        let s = RString::new(&[&line], &[obj, arr.cast()]);
        // SAFETY: `arr` has room for `n` slots; each is stored before the
        // length covers it, so the collector never reads a stale slot.
        unsafe {
            *(*arr).ptr.add(i) = s as u64;
            (*arr).len = i as i64 + 1;
        }
    }
    arr
}

/// `raise obj, msg`: CRuby's `obj.exception(msg)`, a shallow copy with
/// the new message.
///
/// # Safety
/// `obj` must be a live exception the collector owns, and `msg` a String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_exc_with_message(
    obj: *mut Header,
    msg: *mut RString,
) -> *mut Header {
    // SAFETY: the caller passes a live exception.
    let size = unsafe { crate::class_size((*obj).class_id) };
    let layout =
        Layout::from_size_align(size, align_of::<u64>()).expect("the glue gives a valid size");
    let copy = gc::alloc(layout, false, &[obj, msg.cast()]).as_ptr();
    // SAFETY: both are `size` bytes, and the copy is fresh.
    unsafe {
        std::ptr::copy_nonoverlapping(obj.cast::<u8>(), copy.cast::<u8>(), size);
        (*copy).flags = 0;
        *slot(copy, MESSAGE_OFFSET) = msg.cast();
    }
    copy
}

/// # Safety
/// `msg` must be a live string; `site` and `frame` as for `crate::raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_raise_kind(
    kind: i64,
    msg: *const crate::RString,
    site: *const Site,
    frame: *const NativeFrame,
) {
    unsafe {
        let msg = String::from_utf8_lossy(crate::RString::bytes(msg));
        raise_kind(site, frame, kind as usize, format_args!("{msg}"));
    }
}
