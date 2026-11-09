#![cfg_attr(not(test), no_std)]

extern crate alloc;

use alloc::alloc::{Layout, alloc, handle_alloc_error};
use core::cell::UnsafeCell;
use core::ffi::c_char;
use core::fmt::Write as _;

use crate::prelude::*;

// Not std's prelude: the runtime is `no_std` outside tests.
mod prelude {
    pub use alloc::boxed::Box;
    pub use alloc::string::{String, ToString};
    pub use alloc::vec::Vec;
    pub use alloc::{format, vec};
}

// Not std's handler: it pulls std's backtrace printer into every program.
#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    // Not the heap: the panic may come from a failed allocation.
    let mut msg = PanicBuf {
        buf: [0; 256],
        len: 0,
    };
    let _ = writeln!(msg, "pleon: internal runtime error: {info}");
    write_fd(2, &msg.buf[..msg.len]);
    // SAFETY: aborting needs no state.
    unsafe { libc::abort() }
}

#[cfg(not(test))]
struct PanicBuf {
    buf: [u8; 256],
    len: usize,
}

#[cfg(not(test))]
impl core::fmt::Write for PanicBuf {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let n = s.len().min(self.buf.len() - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

// Not a lang item: the precompiled `alloc` still references it under `panic = "abort"`.
#[cfg(not(test))]
#[unsafe(no_mangle)]
pub extern "C" fn rust_eh_personality() {}

// Not mimalloc: its static heap tables cost ~440 dyld fixups and its init
// runs at every startup, while objects now come from the collector's pages
// and only array and hash buffers reach this allocator.
struct Malloc;

const MALLOC_ALIGN: usize = 16;

unsafe impl alloc::alloc::GlobalAlloc for Malloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe {
            if layout.align() <= MALLOC_ALIGN {
                return libc::malloc(layout.size()).cast();
            }
            let mut p = core::ptr::null_mut();
            let align = layout.align().max(size_of::<usize>());
            if libc::posix_memalign(&mut p, align, layout.size()) != 0 {
                return core::ptr::null_mut();
            }
            p.cast()
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if layout.align() <= MALLOC_ALIGN {
            return unsafe { libc::calloc(1, layout.size()) }.cast();
        }
        let p = unsafe { self.alloc(layout) };
        if !p.is_null() {
            unsafe { p.write_bytes(0, layout.size()) };
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, _: Layout) {
        unsafe { libc::free(p.cast()) }
    }

    unsafe fn realloc(&self, p: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if layout.align() <= MALLOC_ALIGN {
            return unsafe { libc::realloc(p.cast(), new_size) }.cast();
        }
        unsafe {
            let new = self.alloc(Layout::from_size_align_unchecked(new_size, layout.align()));
            if !new.is_null() {
                new.copy_from_nonoverlapping(p, layout.size().min(new_size));
                self.dealloc(p, layout);
            }
            new
        }
    }
}

#[global_allocator]
static GLOBAL: Malloc = Malloc;

mod gc;

pub use gc::{FLAG_MARK, Frame, pleon_gc_top, pleon_rt_gc_root};

pub mod hash;

pub mod exc;

mod overflow;

mod trace;

pub use trace::NativeFrame;

mod inspect;

mod bignum;

mod string;

pub mod kernel;

pub mod io;

use exc::{
    KIND_ARGUMENT, KIND_FLOAT_DOMAIN, KIND_INDEX, KIND_RANGE, KIND_ZERO_DIVISION, raise_kind,
};

pub use pleon_abi::*;

// Not std's stdout: it is line-buffered even when piped, and a `BufWriter`
// over it pays a lock and an `io::Result` per `puts`. The generated `main`
// never goes through Rust's runtime, so nothing flushes this on exit except
// `pleon_rt_shutdown`.
const STDOUT_CAP: usize = 8192;

struct Stdout {
    buf: [u8; STDOUT_CAP],
    len: usize,
}

impl Stdout {
    fn write_all(&mut self, bytes: &[u8]) {
        if bytes.len() > STDOUT_CAP - self.len {
            self.flush();
            if bytes.len() >= STDOUT_CAP {
                write_fd(1, bytes);
                return;
            }
        }
        self.buf[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
    }

    #[inline]
    fn write_byte(&mut self, byte: u8) {
        if self.len == STDOUT_CAP {
            self.flush();
        }
        self.buf[self.len] = byte;
        self.len += 1;
    }

    fn write_line(&mut self, bytes: &[u8]) {
        let needs_newline = bytes.last() != Some(&b'\n');
        if bytes.len() < STDOUT_CAP - self.len {
            self.buf[self.len..self.len + bytes.len()].copy_from_slice(bytes);
            self.len += bytes.len();
            if needs_newline {
                self.buf[self.len] = b'\n';
                self.len += 1;
            }
        } else {
            self.write_all(bytes);
            if needs_newline {
                self.write_all(b"\n");
            }
        }
    }

    fn flush(&mut self) {
        if self.len > 0 {
            write_fd(1, &self.buf[..self.len]);
            self.len = 0;
        }
    }
}

fn write_fd(fd: libc::c_int, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        // SAFETY: `bytes` is valid for its length.
        let n = unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) };
        if n > 0 {
            bytes = &bytes[n as usize..];
        } else if n == 0 || errno() != libc::EINTR {
            return;
        }
    }
}

fn write_fd_line(fd: libc::c_int, bytes: &[u8]) {
    let iov = [
        libc::iovec {
            iov_base: bytes.as_ptr().cast_mut().cast(),
            iov_len: bytes.len(),
        },
        libc::iovec {
            iov_base: b"\n".as_ptr().cast_mut().cast(),
            iov_len: 1,
        },
    ];
    // SAFETY: both iovecs describe live buffers that `writev` only reads.
    let n = unsafe { libc::writev(fd, iov.as_ptr(), 2) };
    let done = usize::try_from(n).unwrap_or(0);
    if done < bytes.len() {
        write_fd(fd, &bytes[done..]);
        write_fd(fd, b"\n");
    } else if done == bytes.len() {
        write_fd(fd, b"\n");
    }
}

fn errno() -> libc::c_int {
    // SAFETY: the thread's errno location is always valid.
    unsafe {
        #[cfg(target_vendor = "apple")]
        return *libc::__error();
        #[cfg(not(target_vendor = "apple"))]
        return *libc::__errno_location();
    }
}

fn exit(status: libc::c_int) -> ! {
    // SAFETY: plain libc call.
    unsafe { libc::exit(status) }
}

struct StdoutCell(UnsafeCell<Stdout>);

// Not a lock: generated programs are single-threaded, and the overflow handler
// must flush even when the fault hits inside `with_stdout`.
unsafe impl Sync for StdoutCell {}

static STDOUT: StdoutCell = StdoutCell(UnsafeCell::new(Stdout {
    buf: [0; STDOUT_CAP],
    len: 0,
}));

fn with_stdout(f: impl FnOnce(&mut Stdout)) {
    // SAFETY: the program is single-threaded and no caller re-enters.
    f(unsafe { &mut *STDOUT.0.get() });
}

pub(crate) unsafe fn flush_stdout_from_signal() {
    // SAFETY: the caller's thread is the only one; a write it interrupted
    // is abandoned, so the aliasing is never observed.
    unsafe { (*STDOUT.0.get()).flush() };
}

// Not inherent: `RString` is defined in pleon-abi.
pub(crate) trait StringObj {
    unsafe fn bytes<'a>(s: *const RString) -> &'a [u8];
    // Not `Self`: a string lives in the collector's heap, not by value.
    #[allow(clippy::new_ret_no_self)]
    fn new(parts: &[&[u8]], pins: &[*const Header]) -> *mut RString;
}

impl StringObj for RString {
    unsafe fn bytes<'a>(s: *const RString) -> &'a [u8] {
        // SAFETY: the caller passes a live string, whose `ptr` covers `len` bytes.
        unsafe { core::slice::from_raw_parts((*s).ptr, (*s).len) }
    }

    // Not borrowed from live strings by callers that allocate first: a
    // collection may free them, so callers pin what `parts` points into.
    fn new(parts: &[&[u8]], pins: &[*const Header]) -> *mut RString {
        let len: usize = parts.iter().map(|p| p.len()).sum();
        let layout = Layout::from_size_align(size_of::<RString>() + len, align_of::<RString>())
            .unwrap_or_else(|_| capacity_overflow());
        let obj = gc::alloc(layout, false, pins).as_ptr().cast::<RString>();
        // SAFETY: `obj` is a fresh allocation sized for the header plus `len` bytes.
        unsafe {
            let data = obj.add(1).cast::<u8>();
            let mut at = data;
            for p in parts {
                core::ptr::copy_nonoverlapping(p.as_ptr(), at, p.len());
                at = at.add(p.len());
            }
            let bytes_are_ascii = core::slice::from_raw_parts(data, len).is_ascii();
            obj.write(RString {
                header: Header {
                    class_id: CLASS_STRING,
                    flags: if bytes_are_ascii { FLAG_ASCII } else { 0 },
                    class: core::ptr::null(),
                },
                len,
                ptr: data,
                cap: 0,
            });
        }
        obj
    }
}

/// One frame of a backtrace line: `file:line:in 'label'`, as C strings.
#[repr(C)]
pub struct SiteFrame {
    pub file: *const u8,
    pub label: *const u8,
    pub line: u64,
}

/// Where a call or a raise is: its frames, innermost first, as inlining
/// left them, and what error_highlight would append to the message.
// Not a table index: a site is a read-only global of the unit that owns it,
// so units need no shared numbering.
#[repr(C)]
pub struct Site {
    pub len: u64,
    pub note: *const u8,
    pub frames: [SiteFrame; 0],
}

// SAFETY: `p` must be null or a NUL-terminated string that outlives the result.
unsafe fn c_str<'a>(p: *const u8) -> &'a [u8] {
    if p.is_null() {
        return b"";
    }
    // SAFETY: the caller passes a NUL-terminated string.
    unsafe { core::ffi::CStr::from_ptr(p.cast()).to_bytes() }
}

// SAFETY: `site` must be null or a site the compiler emitted.
pub(crate) unsafe fn site_frames<'a>(site: *const Site) -> &'a [SiteFrame] {
    if site.is_null() {
        return &[];
    }
    // SAFETY: a site holds `len` frames after its header.
    unsafe { core::slice::from_raw_parts((*site).frames.as_ptr(), (*site).len as usize) }
}

// SAFETY: `site` and `frame` must be null or what the raising function passed.
unsafe fn backtrace_into<'a>(
    site: *const Site,
    frame: *const NativeFrame,
    out: &mut impl Extend<&'a SiteFrame>,
) {
    // SAFETY: sites are compiler-emitted, and `frame` is the raiser's.
    unsafe {
        out.extend(site_frames(site));
        trace::walk(frame, |s| out.extend(site_frames(s)));
    }
}

/// Prints the error the way CRuby reports an uncaught exception, then exits.
///
/// # Safety
/// `site` must be null or a compiler-emitted site, and `frame` null or the
/// raising function's frame pointer.
#[cold]
#[inline(never)]
pub unsafe fn raise_at(
    site: *const Site,
    frame: *const NativeFrame,
    class: &str,
    msg: core::fmt::Arguments<'_>,
) -> ! {
    let message = msg.to_string().into_bytes();
    let blank = message.is_empty();
    // SAFETY: the caller passes its own site and frame.
    unsafe { raise_with(site, frame, class, message, blank) }
}

// SAFETY: `site` and `frame` as for `raise_at`.
#[cold]
#[inline(never)]
unsafe fn raise_with(
    site: *const Site,
    frame: *const NativeFrame,
    class: &str,
    mut message: Vec<u8>,
    blank: bool,
) -> ! {
    exc::fail_report();
    pleon_rt_shutdown();
    // SAFETY: the caller passes its own site and frame.
    let frames = unsafe {
        if !site.is_null() {
            message.extend_from_slice(c_str((*site).note));
        }
        let mut frames = Vec::new();
        backtrace_into(site, frame, &mut frames);
        frames
    };
    let out = report(&frames, class, &message, blank);
    write_fd(2, &out);
    exit(1);
}

// Not in a table the runtime owns: classes are the program's, so the glue
// object lists their names by class ID.
#[cfg(not(test))]
unsafe extern "C" {
    static pleon_class_names: [usize; 0];
    static pleon_class_count: u64;
    static pleon_class_sizes: [u32; 0];
    static pleon_statics: [usize; 0];
    static pleon_static_count: u64;
    static pleon_gvars: [usize; 0];
    static pleon_gvar_count: u64;
}

#[cfg(test)]
#[unsafe(no_mangle)]
static pleon_class_names: [usize; 0] = [];
#[cfg(test)]
#[unsafe(no_mangle)]
static pleon_class_count: u64 = 0;
#[cfg(test)]
#[unsafe(no_mangle)]
static pleon_class_sizes: [u32; 0] = [];
#[cfg(test)]
#[unsafe(no_mangle)]
static pleon_statics: [usize; 0] = [];
#[cfg(test)]
#[unsafe(no_mangle)]
static pleon_static_count: u64 = 0;
#[cfg(test)]
#[unsafe(no_mangle)]
static pleon_gvars: [usize; 0] = [];
#[cfg(test)]
#[unsafe(no_mangle)]
static pleon_gvar_count: u64 = 0;

pub(crate) fn gvars() -> &'static [*const *mut Header] {
    unsafe {
        core::slice::from_raw_parts(
            core::ptr::addr_of!(pleon_gvars).cast::<*const *mut Header>(),
            pleon_gvar_count as usize,
        )
    }
}

pub(crate) fn statics() -> &'static [*mut Header] {
    // SAFETY: the glue emits `pleon_static_count` pointers.
    unsafe {
        core::slice::from_raw_parts(
            core::ptr::addr_of!(pleon_statics).cast::<*mut Header>(),
            pleon_static_count as usize,
        )
    }
}

// SAFETY: `class_id` must be that of a live object.
unsafe fn class_name<'a>(class_id: u32) -> &'a str {
    let at = u64::from(class_id.wrapping_sub(FIRST_USER_CLASS));
    // SAFETY: the glue emits `pleon_class_count` names.
    let name = unsafe {
        if at < pleon_class_count {
            c_str(*pleon_class_names.as_ptr().add(at as usize) as *const u8)
        } else {
            b""
        }
    };
    core::str::from_utf8(name).unwrap_or("Object")
}

// SAFETY: `class_id` must be that of a live user-class object.
pub(crate) unsafe fn class_size(class_id: u32) -> usize {
    let at = class_id.wrapping_sub(FIRST_USER_CLASS) as usize;
    // SAFETY: the glue emits `pleon_class_count` sizes.
    unsafe { *pleon_class_sizes.as_ptr().add(at) as usize }
}

/// # Safety
/// `exception` must be an instance of a class below `Exception` whose first
/// instance variable is its message, and `site` and `frame` as for
/// `pleon_rt_integer_overflow`.
// Not the class name for an empty message: only a missing one defaults to it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_raise_object(
    exception: *mut Header,
    site: *const Site,
    frame: *const NativeFrame,
) {
    // SAFETY: the caller passes an exception whose message is nil or a String.
    unsafe {
        if exc::rescuing() {
            return exc::raise_object(exception, site, frame);
        }
        exc::fail_report();
        exc::raise_object(exception, site, frame);
        exc::pleon_rt_uncaught()
    }
}

// Not the class after the whole message: CRuby puts it after the first line.
fn report(frames: &[&SiteFrame], class: &str, message: &[u8], blank: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(128);
    report_into(&mut out, frames, class, message, blank, false);
    out
}

fn frame_line(out: &mut Vec<u8>, f: &SiteFrame) {
    // SAFETY: compiler-emitted frames hold NUL-terminated strings.
    let (file, label) = unsafe { (c_str(f.file), c_str(f.label)) };
    out.extend_from_slice(file);
    out.push(b':');
    out.extend_from_slice(itoa::Buffer::new().format(f.line).as_bytes());
    out.extend_from_slice(b":in '");
    out.extend_from_slice(label);
    out.push(b'\'');
}

// Not CRuby's own escapes for every shape: the multi-line tail is bold as a whole.
fn report_into(
    out: &mut Vec<u8>,
    frames: &[&SiteFrame],
    class: &str,
    message: &[u8],
    blank: bool,
    highlight: bool,
) {
    let (bold, under, reset): (&[u8], &[u8], &[u8]) = if highlight {
        (b"\x1b[1m", b"\x1b[1;4m", b"\x1b[m")
    } else {
        (b"", b"", b"")
    };
    if let Some(first) = frames.first() {
        frame_line(out, first);
        out.extend_from_slice(b": ");
    }
    if blank {
        // Not the class for every blank message: only RuntimeError's is generic.
        let head = if class == "RuntimeError" {
            "unhandled exception"
        } else {
            class
        };
        out.extend_from_slice(under);
        out.extend_from_slice(head.as_bytes());
        out.extend_from_slice(reset);
        out.extend_from_slice(message);
    } else {
        let (head, tail) = match message.iter().position(|&b| b == b'\n') {
            Some(at) => message.split_at(at),
            None => (message, &[][..]),
        };
        out.extend_from_slice(bold);
        out.extend_from_slice(head);
        out.extend_from_slice(b" (");
        out.extend_from_slice(under);
        out.extend_from_slice(class.as_bytes());
        out.extend_from_slice(reset);
        out.extend_from_slice(bold);
        out.push(b')');
        out.extend_from_slice(reset);
        if !tail.is_empty() {
            out.extend_from_slice(bold);
            out.extend_from_slice(tail);
            out.extend_from_slice(reset);
        }
    }
    out.push(b'\n');
    for f in frames.iter().skip(1) {
        out.extend_from_slice(b"\tfrom ");
        frame_line(out, f);
        out.push(b'\n');
    }
}

fn raise(class: &str, msg: core::fmt::Arguments<'_>) -> ! {
    // SAFETY: a null site and frame stand for "wherever the stack says".
    unsafe { raise_at(core::ptr::null(), core::ptr::null(), class, msg) }
}

pub(crate) fn capacity_overflow() -> ! {
    raise("NoMemoryError", format_args!("failed to allocate memory"))
}

/// # Safety
/// `argv` must hold `argc` C strings, as `main` receives them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_init(argc: i64, argv: *const *const c_char) {
    gc::init();
    // SAFETY: the caller passes `main`'s arguments.
    unsafe { kernel::init(argc, argv) };
    overflow::init();
}

/// A zeroed instance of a user class. `class` is the compiler's read-only
/// descriptor: the count of pointer slots, then each slot's index after the header.
// Not registered per allocation: the descriptor is static, so the collector
// reads it through the object.
#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_alloc(size: i64, class_id: i64, class: *const u32) -> *mut Header {
    let layout = usize::try_from(size)
        .ok()
        .and_then(|s| Layout::from_size_align(s, align_of::<u64>()).ok())
        .filter(|l| l.size() >= size_of::<Header>())
        .unwrap_or_else(|| capacity_overflow());
    let obj = gc::alloc(layout, true, &[]).as_ptr();
    // SAFETY: `obj` is a fresh allocation that starts with a header.
    unsafe {
        obj.write(Header {
            class_id: class_id as u32,
            flags: 0,
            class,
        });
    }
    obj
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_array_new(cap: i64, elem: i64) -> *mut RArray {
    let arr = array_with_capacity(cap, elem);
    // SAFETY: `arr` is a fresh array with room for `cap` slots, and the
    // literal that asked for them stores each before its next collecting call.
    unsafe { (*arr).len = cap.max(0) };
    arr
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_array_with_capacity(cap: i64, elem: i64) -> *mut RArray {
    array_with_capacity(cap, elem)
}

/// # Safety
/// `arr` must be a live array with at least `start + count` elements, or
/// null when `count` is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_array_slice(
    arr: *const RArray,
    start: i64,
    count: i64,
    elem: i64,
) -> *mut RArray {
    let count = count.max(0);
    let pins: &[*const Header] = if arr.is_null() { &[] } else { &[arr.cast()] };
    let out = array_pinned(count, elem, pins);
    // SAFETY: the caller passes `count` elements of `arr` from `start`, and
    // `out` was reserved for `count`.
    unsafe {
        if count > 0 {
            let from = (*arr).ptr.add(start as usize);
            core::ptr::copy_nonoverlapping(from, (*out).ptr, count as usize);
        }
        (*out).len = count;
    }
    out
}

fn array_with_capacity(cap: i64, elem: i64) -> *mut RArray {
    array_pinned(cap, elem, &[])
}

pub(crate) fn array_pinned(cap: i64, elem: i64, pins: &[*const Header]) -> *mut RArray {
    let arr = gc::alloc(Layout::new::<RArray>(), false, pins)
        .as_ptr()
        .cast::<RArray>();
    // SAFETY: `arr` is a fresh allocation sized for an `RArray`. Reserving
    // never collects, so it needs no root yet.
    unsafe {
        arr.write(RArray {
            header: Header {
                class_id: CLASS_ARRAY,
                flags: (elem as u32) << ELEM_SHIFT,
                class: core::ptr::null(),
            },
            len: 0,
            cap: 0,
            ptr: core::ptr::NonNull::dangling().as_ptr(),
        });
        reserve(arr, cap.max(0) as usize);
    }
    arr
}

// SAFETY: `arr` must be a live array.
unsafe fn reserve(arr: *mut RArray, need: usize) {
    // SAFETY: the caller passes a live array.
    let a = unsafe { &mut *arr };
    if need <= a.cap as usize {
        return;
    }
    let gap = array_gap(a.header.flags);
    // Not compacted on every refill: moving `len` slots is paid for by the
    // shifts only when they dropped at least as many.
    if gap >= a.len as usize && gap > 0 {
        // SAFETY: the buffer starts `gap` slots before `ptr` and holds `len`
        // live slots from `ptr`.
        unsafe {
            let base = a.ptr.sub(gap);
            core::ptr::copy(a.ptr, base, a.len as usize);
            a.ptr = base;
        }
        a.cap += gap as i64;
        a.header.flags &= !(ARRAY_GAP_MAX << ARRAY_GAP_SHIFT);
        if need <= a.cap as usize {
            return;
        }
    }
    let gap = array_gap(a.header.flags);
    let held = a.cap as usize + gap;
    let cap = need.max(held * 2).max(4);
    let layout = Layout::array::<u64>(cap).unwrap_or_else(|_| capacity_overflow());
    // SAFETY: the layout is non-zero, and the old buffer, when there is one,
    // came from this allocator with `held` slots, starting `gap` before `ptr`.
    let base = unsafe {
        if held == 0 {
            alloc(layout)
        } else {
            let old = Layout::array::<u64>(held).unwrap_or_else(|_| capacity_overflow());
            alloc::alloc::realloc(a.ptr.sub(gap).cast(), old, layout.size())
        }
    };
    if base.is_null() {
        handle_alloc_error(layout);
    }
    let base: *mut u64 = base.cast();
    if gap > 0 {
        // SAFETY: the `len` live slots sit `gap` slots into the new buffer.
        unsafe { core::ptr::copy(base.add(gap), base, a.len as usize) };
        a.header.flags &= !(ARRAY_GAP_MAX << ARRAY_GAP_SHIFT);
    }
    gc::account((cap - held) * size_of::<u64>());
    a.ptr = base;
    a.cap = cap as i64;
}

/// # Safety
/// `arr` must point to a live, nonempty `RArray`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_array_shift(arr: *mut RArray) {
    // SAFETY: the caller passes a live array with at least one slot.
    let a = unsafe { &mut *arr };
    let gap = array_gap(a.header.flags);
    if gap == ARRAY_GAP_MAX as usize {
        // SAFETY: `len` slots live from `ptr`, and the buffer starts `gap` slots before.
        unsafe {
            let base = a.ptr.sub(gap);
            core::ptr::copy(a.ptr.add(1), base, a.len as usize - 1);
            a.ptr = base;
        }
        a.cap += gap as i64;
        a.header.flags &= !(ARRAY_GAP_MAX << ARRAY_GAP_SHIFT);
    } else {
        // SAFETY: the array holds a slot at `ptr`, so the next one is in the buffer.
        a.ptr = unsafe { a.ptr.add(1) };
        a.cap -= 1;
        a.header.flags += 1 << ARRAY_GAP_SHIFT;
    }
    a.len -= 1;
}

/// # Safety
/// `arr` must point to a live `RArray`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_array_reverse(arr: *mut RArray) {
    // SAFETY: the caller passes a live array, whose `ptr` covers `len` slots.
    unsafe { core::slice::from_raw_parts_mut((*arr).ptr, (*arr).len as usize).reverse() };
}

/// # Safety
/// `a` and `b` must point to live `RArray`s of one element type.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_array_eq(a: *const RArray, b: *const RArray) -> u8 {
    // SAFETY: the caller passes live arrays.
    u8::from(unsafe { array_eq(a, b) })
}

// SAFETY: `a` and `b` must be live arrays of one element type.
unsafe fn array_eq(a: *const RArray, b: *const RArray) -> bool {
    // SAFETY: the caller passes live arrays, whose `ptr` covers `len` slots.
    unsafe {
        if a == b {
            return true;
        }
        if (*a).len != (*b).len {
            return false;
        }
        let x = core::slice::from_raw_parts((*a).ptr, (*a).len as usize);
        let y = core::slice::from_raw_parts((*b).ptr, (*b).len as usize);
        match ((*a).header.flags >> ELEM_SHIFT) & 0xff {
            ELEM_FLOAT => x
                .iter()
                .zip(y)
                .all(|(p, q)| f64::from_bits(*p) == f64::from_bits(*q)),
            ELEM_STRING => x.iter().zip(y).all(|(p, q)| {
                p == q
                    || RString::bytes(*p as *const RString) == RString::bytes(*q as *const RString)
            }),
            ELEM_ARRAY => {
                (x.iter().zip(y)).all(|(p, q)| array_eq(*p as *const RArray, *q as *const RArray))
            }
            ELEM_TAGGED => x.iter().zip(y).all(|(p, q)| tagged_eq(*p, *q)),
            _ => x == y,
        }
    }
}

// SAFETY: object words must point to live Strings.
unsafe fn tagged_eq(p: u64, q: u64) -> bool {
    if p == q {
        return true;
    }
    if !is_object(p) || !is_object(q) {
        return false;
    }
    let (a, b) = (p as *const Header, q as *const Header);
    if bignum::is_big(a) && bignum::is_big(b) {
        // SAFETY: both are live Bignums.
        return unsafe { bignum::pleon_rt_int_eq(p, q) };
    }
    // SAFETY: the checker admits only Strings and Bignums as tagged objects here.
    unsafe { RString::bytes(p as *const RString) == RString::bytes(q as *const RString) }
}

// Not `partial_cmp` alone: NaN makes it non-total, and `sort_by` may panic then.
// Not `total_cmp` alone: it orders -0.0 before 0.0, where Ruby ties them.
fn float_key_order(x: f64, y: f64) -> core::cmp::Ordering {
    x.partial_cmp(&y).unwrap_or_else(|| x.total_cmp(&y))
}

/// # Safety
/// `keys` must point to a live array of Integers, Floats or Strings, and
/// `src` to a live array of the same length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_array_sort_by(
    src: *const RArray,
    keys: *const RArray,
) -> *mut RArray {
    // SAFETY: the caller passes live arrays, whose `ptr` covers `len` slots.
    let (slots, elem) = unsafe {
        (
            core::slice::from_raw_parts((*keys).ptr, (*keys).len as usize),
            ((*keys).header.flags >> ELEM_SHIFT) & 0xff,
        )
    };
    let mut order: Vec<(u64, u32)> = slots.iter().copied().zip(0u32..).collect();
    match elem {
        // Not `sort_unstable`: equal keys keep their order, so output never
        // depends on the algorithm.
        ELEM_FLOAT => {
            order.sort_by(|a, b| float_key_order(f64::from_bits(a.0), f64::from_bits(b.0)))
        }
        // SAFETY: String slots hold live strings.
        ELEM_STRING => order.sort_by(|a, b| unsafe {
            RString::bytes(a.0 as *const RString).cmp(RString::bytes(b.0 as *const RString))
        }),
        // SAFETY: tagged keys here are Integers.
        ELEM_TAGGED => order.sort_by(|a, b| unsafe { bignum::pleon_rt_int_cmp(a.0, b.0).cmp(&0) }),
        _ => order.sort_by_key(|p| p.0 as i64),
    }
    // SAFETY: `src` is live.
    let src_elem = unsafe { i64::from(((*src).header.flags >> ELEM_SHIFT) & 0xff) };
    let out = array_pinned(order.len() as i64, src_elem, &[keys.cast(), src.cast()]);
    // SAFETY: `out` was reserved for `order.len()` slots, and `src` holds as many.
    unsafe {
        let from = (*src).ptr;
        for (i, &(_, at)) in order.iter().enumerate() {
            *(*out).ptr.add(i) = *from.add(at as usize);
        }
        (*out).len = order.len() as i64;
    }
    out
}

/// The slot `<<` appends into when the buffer is full: grows it, and
/// counts the slot in the length.
///
/// # Safety
/// `arr` must point to a live `RArray`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_array_grow(arr: *mut RArray) -> *mut u64 {
    // SAFETY: generated code passes a live array; growing keeps its address,
    // and the new slot is below the new length.
    unsafe {
        let len = (*arr).len;
        reserve(arr, len as usize + 1);
        (*arr).len = len + 1;
        (*arr).ptr.add(len as usize)
    }
}

/// The slot `arr[index] = v` stores to, out of line: a negative index, an
/// append, or a gap that `pad` (nonzero for a nilable element) fills with nil.
///
/// # Safety
/// `arr` must be a live array; `site` and `frame` as for `pleon_rt_integer_overflow`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_array_slot(
    arr: *mut RArray,
    index: i64,
    pad: i64,
    site: *const Site,
    frame: *const NativeFrame,
) -> *mut u64 {
    // SAFETY: generated code passes a live array, its site and frame;
    // reserving keeps the array's address.
    unsafe {
        let len = (*arr).len;
        let at = if index < 0 { index + len } else { index };
        if at < 0 {
            raise_kind(
                site,
                frame,
                KIND_INDEX,
                format_args!("index {index} too small for array; minimum: -{len}"),
            );
            return exc::scratch_slot();
        }
        if at >= len {
            // Not Ruby's padding: nil does not fit the element type.
            if at > len && pad == 0 {
                raise_kind(
                    site,
                    frame,
                    KIND_INDEX,
                    format_args!(
                        "index {index} would pad the array with nil, which it cannot hold"
                    ),
                );
                return exc::scratch_slot();
            }
            let need = (at.checked_add(1).and_then(|n| usize::try_from(n).ok()))
                .unwrap_or_else(|| capacity_overflow());
            reserve(arr, need);
            core::slice::from_raw_parts_mut((*arr).ptr.add(len as usize), (at - len) as usize)
                .fill(TAG_NIL);
            (*arr).len = need as i64;
        }
        (*arr).ptr.add(at as usize)
    }
}

/// # Safety
/// `site` and `frame` as for `pleon_rt_integer_overflow`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_index_error(
    index: i64,
    len: i64,
    site: *const Site,
    frame: *const NativeFrame,
) {
    let bounds = format_args!("index {index} outside of array bounds: {}...{len}", -len);
    // SAFETY: the caller passes its site and frame.
    unsafe { raise_kind(site, frame, KIND_INDEX, bounds) }
}

/// # Safety
/// `arr` must point to a live `RArray` whose elements are not objects.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_puts_array(arr: *const RArray) {
    with_stdout(|out| {
        // SAFETY: generated code passes a live array.
        unsafe { puts_array(out, arr) };
    });
}

// SAFETY: `arr` must be a live array whose elements, at any depth, are not objects.
unsafe fn puts_array(out: &mut Stdout, arr: *const RArray) {
    // SAFETY: the caller passes a live array.
    let (a, elem) = unsafe { (&*arr, ((*arr).header.flags >> ELEM_SHIFT) & 0xff) };
    // SAFETY: `ptr` is valid for `len` slots, or dangling and non-null when `len` is 0.
    let slots = unsafe { core::slice::from_raw_parts(a.ptr, a.len as usize) };
    match elem {
        ELEM_INT => {
            let mut buf = itoa::Buffer::new();
            for &slot in slots {
                out.write_all(buf.format(slot as i64).as_bytes());
                out.write_all(b"\n");
            }
        }
        ELEM_BOOL => {
            for &slot in slots {
                out.write_all(if slot as u8 != 0 {
                    b"true\n"
                } else {
                    b"false\n"
                });
            }
        }
        ELEM_STRING => {
            for &slot in slots {
                // SAFETY: each slot holds a live string.
                let bytes = unsafe { RString::bytes(slot as usize as *const RString) };
                out.write_line(bytes);
            }
        }
        ELEM_ARRAY => {
            for &slot in slots {
                // SAFETY: each slot holds a live array of the same kind of elements.
                unsafe { puts_array(out, slot as usize as *const RArray) };
            }
        }
        ELEM_TAGGED => {
            for &slot in slots {
                // SAFETY: each slot holds a tagged value of a printable union.
                unsafe { puts_tagged(out, slot) };
            }
        }
        ELEM_FLOAT => {
            for &slot in slots {
                let mut line = format_float(f64::from_bits(slot));
                line.push(b'\n');
                out.write_all(line.as_bytes());
            }
        }
        _ => unreachable!("the checker rejects `puts` of objects"),
    }
}

// Not called for every tagged Integer: generated code tags those that fit
// in 63 bits inline.
#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_box_int(value: i64) -> *mut RInteger {
    let obj = gc::alloc(Layout::new::<RInteger>(), false, &[])
        .as_ptr()
        .cast::<RInteger>();
    // SAFETY: `obj` is a fresh allocation sized for an `RInteger`.
    unsafe {
        obj.write(RInteger {
            header: Header {
                class_id: CLASS_INTEGER,
                flags: 0,
                class: core::ptr::null(),
            },
            value,
        });
    }
    obj
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_box_float(value: f64) -> *mut RFloat {
    let obj = gc::alloc(Layout::new::<RFloat>(), false, &[])
        .as_ptr()
        .cast::<RFloat>();
    // SAFETY: `obj` is a fresh allocation sized for an `RFloat`.
    unsafe {
        obj.write(RFloat {
            header: Header {
                class_id: CLASS_FLOAT,
                flags: 0,
                class: core::ptr::null(),
            },
            value,
        });
    }
    obj
}

/// # Safety
/// `value` must be a tagged value of a printable union.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_puts_tagged(value: u64) {
    // SAFETY: the caller passes a tagged value of a printable union.
    with_stdout(|out| unsafe { puts_tagged(out, value) });
}

// SAFETY: `value` must be a tagged value of a printable union.
unsafe fn puts_tagged(out: &mut Stdout, value: u64) {
    match value {
        TAG_NIL => out.write_all(b"\n"),
        TAG_FALSE => out.write_all(b"false\n"),
        TAG_TRUE => out.write_all(b"true\n"),
        v if v & TAG_INT != 0 => write_i64_line(out, v as i64 >> 1),
        v if v & FLONUM_MASK == TAG_FLONUM => write_f64_line(out, from_flonum(v)),
        v => {
            let obj = v as usize as *const Header;
            // SAFETY: the word is a live object of a printable member.
            unsafe {
                match (*obj).class_id {
                    CLASS_INTEGER if bignum::is_big(obj) => {
                        let mut line = Vec::new();
                        bignum::write_decimal(&mut line, v);
                        line.push(b'\n');
                        out.write_all(&line);
                    }
                    CLASS_INTEGER => write_i64_line(out, (*obj.cast::<RInteger>()).value),
                    CLASS_FLOAT => write_f64_line(out, (*obj.cast::<RFloat>()).value),
                    CLASS_STRING | CLASS_SYMBOL => out.write_line(RString::bytes(obj.cast())),
                    CLASS_ARRAY => puts_array(out, obj.cast()),
                    c => unreachable!("class {c} is not printable"),
                }
            }
        }
    };
}

fn write_f64_line(out: &mut Stdout, value: f64) {
    let mut line = format_float(value);
    line.push(b'\n');
    out.write_all(line.as_bytes());
}

fn write_i64_line(out: &mut Stdout, value: i64) {
    let mut buf = itoa::Buffer::new();
    out.write_all(buf.format(value).as_bytes());
    out.write_all(b"\n");
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_shutdown() {
    io::flush_open_files();
    with_stdout(Stdout::flush);
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_puts_i64(value: i64) {
    let mut buf = itoa::Buffer::new();
    let digits = buf.format(value).as_bytes();
    let mut line = [0u8; 21];
    line[..digits.len()].copy_from_slice(digits);
    line[digits.len()] = b'\n';
    let line = &line[..=digits.len()];
    with_stdout(|out| {
        out.write_all(line);
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_puts_bool(value: u8) {
    with_stdout(|out| {
        out.write_all(if value != 0 { b"true\n" } else { b"false\n" });
    });
}

/// # Safety
/// `s` must point to a live `RString`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_puts_str(s: *const RString) {
    // SAFETY: generated code passes only live strings.
    let bytes = unsafe { RString::bytes(s) };
    with_stdout(|out| {
        out.write_line(bytes);
    });
}

/// # Safety
/// `a` and `b` must point to live `RString`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_concat(
    a: *const RString,
    b: *const RString,
) -> *const RString {
    // SAFETY: generated code passes only live strings.
    let (ab, bb) = unsafe { (RString::bytes(a), RString::bytes(b)) };
    RString::new(&[ab, bb], &[a.cast(), b.cast()])
}

/// # Safety
/// `a` and `b` must point to live `RString`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_eq(a: *const RString, b: *const RString) -> u8 {
    // SAFETY: generated code passes only live strings.
    unsafe { u8::from(RString::bytes(a) == RString::bytes(b)) }
}

/// # Safety
/// `s` must point to a live `RString`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_length(s: *const RString) -> i64 {
    // SAFETY: generated code passes only live strings.
    let (bytes, flags) = unsafe { (RString::bytes(s), (*s).header.flags) };
    if flags & FLAG_ASCII != 0 {
        return bytes.len() as i64;
    }
    bytes.iter().filter(|&&b| b & 0xc0 != 0x80).count() as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_int_to_s(value: i64) -> *mut RString {
    let mut buf = itoa::Buffer::new();
    RString::new(&[buf.format(value).as_bytes()], &[])
}

/// # Safety
/// `sym` must point to a symbol.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_sym_to_s(sym: *const RString) -> *mut RString {
    // SAFETY: generated code passes only symbols, which are static.
    unsafe { string::pleon_rt_str_dup(sym) }
}

/// `Class#name`.
#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_class_name(class_id: i64) -> *mut RString {
    // SAFETY: generated code passes class IDs of the program's classes.
    let name = unsafe { class_name(class_id as u32) };
    RString::new(&[name.as_bytes()], &[])
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_puts_class(class_id: i64) {
    // SAFETY: generated code passes class IDs of the program's classes.
    let name = unsafe { class_name(class_id as u32) };
    with_stdout(|out| {
        out.write_all(name.as_bytes());
        out.write_all(b"\n");
    });
}

pub struct StrBuf(Vec<u8>);

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_strbuf_new(cap: i64) -> *mut StrBuf {
    Box::into_raw(Box::new(StrBuf(Vec::with_capacity(cap as usize))))
}

/// # Safety
/// `buf` must come from `pleon_rt_strbuf_new` and not be finished; `s` must be a live `RString`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_strbuf_push_str(buf: *mut StrBuf, s: *const RString) {
    // SAFETY: generated code passes a live builder and string.
    unsafe { (*buf).0.extend_from_slice(RString::bytes(s)) };
}

/// # Safety
/// `buf` must come from `pleon_rt_strbuf_new` and not be finished.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_strbuf_push_int(buf: *mut StrBuf, value: i64) {
    let mut digits = itoa::Buffer::new();
    // SAFETY: generated code passes a live builder.
    unsafe { (*buf).0.extend_from_slice(digits.format(value).as_bytes()) };
}

/// # Safety
/// `buf` must come from `pleon_rt_strbuf_new` and not be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_strbuf_finish(buf: *mut StrBuf) -> *mut RString {
    // SAFETY: the builder was boxed by `pleon_rt_strbuf_new` and is consumed here.
    let buf = unsafe { Box::from_raw(buf) };
    RString::new(&[&buf.0], &[])
}

/// # Safety
/// `site` and `frame` as for `pleon_rt_integer_overflow`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_zero_division(site: *const Site, frame: *const NativeFrame) {
    // SAFETY: the caller passes its site and frame.
    unsafe {
        raise_kind(
            site,
            frame,
            KIND_ZERO_DIVISION,
            format_args!("divided by 0"),
        )
    }
}

// Not a Vec: the longest output ("-1.2345678901234567e+308") is 24 bytes, so a heap buffer is waste.
pub struct FloatBuf {
    bytes: [u8; 32],
    len: usize,
}

impl FloatBuf {
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    fn push(&mut self, b: u8) {
        self.bytes[self.len] = b;
        self.len += 1;
    }

    fn extend_from_slice(&mut self, s: &[u8]) {
        self.bytes[self.len..self.len + s.len()].copy_from_slice(s);
        self.len += s.len();
    }

    fn push_zeros(&mut self, n: usize) {
        self.bytes[self.len..self.len + n].fill(b'0');
        self.len += n;
    }
}

impl core::fmt::Write for FloatBuf {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        if s.len() > self.bytes.len() - self.len {
            return Err(core::fmt::Error);
        }
        self.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

// Not std's `io::Write` for `Vec<u8>`: the runtime is `no_std`.
pub(crate) struct ByteSink<'a>(pub &'a mut Vec<u8>);

impl core::fmt::Write for ByteSink<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

// Not Rust's `Display`: Ruby switches to exponent form outside 1e-4..1e16
// and always keeps a fractional digit.
pub fn format_float(x: f64) -> FloatBuf {
    let mut out = FloatBuf {
        bytes: [0; 32],
        len: 0,
    };
    write_float(x, &mut out);
    out
}

fn write_float(x: f64, out: &mut FloatBuf) {
    if x.is_nan() {
        return out.extend_from_slice(b"NaN");
    }
    if x.is_infinite() {
        return out.extend_from_slice(if x < 0.0 { b"-Infinity" } else { b"Infinity" });
    }
    if x.is_sign_negative() {
        out.push(b'-');
    }
    if x == 0.0 {
        return out.extend_from_slice(b"0.0");
    }
    // Not a String: `{:e}` gives the shortest round-trip digits without one.
    let mut sci = FloatBuf {
        bytes: [0; 32],
        len: 0,
    };
    let _ = write!(sci, "{:e}", x.abs());
    let len = sci.len;
    let sci = sci.as_bytes();
    let e_at = sci.iter().position(|&b| b == b'e').unwrap_or(len);
    let exp_text = sci.get(e_at + 1..).unwrap_or(&[]);
    let (exp_negative, exp_digits) = match exp_text.split_first() {
        Some((b'-', rest)) => (true, rest),
        _ => (false, exp_text),
    };
    let exp_abs = exp_digits
        .iter()
        .fold(0i32, |acc, &b| acc * 10 + i32::from(b - b'0'));
    let exp = if exp_negative { -exp_abs } else { exp_abs };
    let mut digits = [0u8; 20];
    let mut n = 0;
    for &b in sci[..e_at].iter().filter(|b| b.is_ascii_digit()) {
        digits[n] = b;
        n += 1;
    }
    let digits = &digits[..n];
    if (-4..=14).contains(&exp) || (exp == 15 && digits.len() > 16) {
        if exp < 0 {
            out.extend_from_slice(b"0.");
            out.push_zeros((-exp - 1) as usize);
            out.extend_from_slice(digits);
        } else {
            let int_len = exp as usize + 1;
            let (int, frac) = digits.split_at(int_len.min(digits.len()));
            out.extend_from_slice(int);
            out.push_zeros(int_len - int.len());
            out.push(b'.');
            out.extend_from_slice(if frac.is_empty() { b"0" } else { frac });
        }
    } else {
        out.push(digits[0]);
        out.push(b'.');
        out.extend_from_slice(if digits.len() > 1 { &digits[1..] } else { b"0" });
        out.push(b'e');
        out.push(if exp < 0 { b'-' } else { b'+' });
        let mut buf = itoa::Buffer::new();
        let e = buf.format(exp.unsigned_abs());
        if e.len() < 2 {
            out.push(b'0');
        }
        out.extend_from_slice(e.as_bytes());
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_puts_f64(value: f64) {
    with_stdout(|out| write_f64_line(out, value));
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_float_to_s(value: f64) -> *mut RString {
    RString::new(&[format_float(value).as_bytes()], &[])
}

/// # Safety
/// `buf` must come from `pleon_rt_strbuf_new` and not be finished.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_strbuf_push_float(buf: *mut StrBuf, value: f64) {
    // SAFETY: generated code passes a live builder.
    unsafe { (*buf).0.extend_from_slice(format_float(value).as_bytes()) };
}

const I64_END: f64 = 9_223_372_036_854_775_808.0;

/// The error of a Float outside i64 turned into an Integer.
///
/// # Safety
/// `site` and `frame` as for `pleon_rt_integer_overflow`.
// Not Bignum outside i64: like Integer arithmetic, it raises instead (S5).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_float_to_i_error(
    value: f64,
    site: *const Site,
    frame: *const NativeFrame,
) {
    // SAFETY: the caller passes its site and frame.
    unsafe {
        if value.is_nan() || value.is_infinite() {
            let shown = format_float(value);
            let shown = String::from_utf8_lossy(shown.as_bytes());
            raise_kind(site, frame, KIND_FLOAT_DOMAIN, format_args!("{shown}"))
        } else {
            raise_kind(site, frame, KIND_RANGE, format_args!("integer overflow"))
        }
    }
}

// Not `i as f64`: Integers above 2**53 would round to equal a nearby Float.
#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_int_float_cmp(i: i64, f: f64) -> i64 {
    if f.is_nan() {
        return 2;
    }
    if f >= I64_END {
        return -1;
    }
    if f < -I64_END {
        return 1;
    }
    // Not `f.trunc()`: it is std-only, and the cast truncates exactly in this range.
    let ti = f as i64;
    let t = ti as f64;
    match i.cmp(&ti) {
        core::cmp::Ordering::Less => -1,
        core::cmp::Ordering::Greater => 1,
        core::cmp::Ordering::Equal if f > t => -1,
        core::cmp::Ordering::Equal if f < t => 1,
        core::cmp::Ordering::Equal => 0,
    }
}

// Not a value the caller may use: after a raise it only tests for one.
fn overflow(site: *const Site, frame: *const NativeFrame) -> i64 {
    // SAFETY: callers pass the site and frame generated code gave them.
    unsafe { pleon_rt_integer_overflow(site, frame) };
    0
}

// Not a Ruby error: Pleon integers are 64-bit, and a larger count would not fit.
fn range_len(first: i64, max: i64, site: *const Site, frame: *const NativeFrame) -> i64 {
    let len = (i128::from(max) - i128::from(first) + 1).max(0);
    i64::try_from(len).unwrap_or_else(|_| overflow(site, frame))
}

/// # Safety
/// `site` and `frame` as for `pleon_rt_integer_overflow`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_range_to_a(
    first: i64,
    max: i64,
    site: *const Site,
    frame: *const NativeFrame,
) -> *mut RArray {
    let len = range_len(first, max, site, frame);
    let arr = array_with_capacity(len, i64::from(ELEM_INT));
    // SAFETY: `arr` is a fresh array with room for `len` slots.
    unsafe {
        let slots = core::slice::from_raw_parts_mut((*arr).ptr, len as usize);
        for (slot, at) in slots.iter_mut().zip(0..) {
            *slot = (first + at) as u64;
        }
        (*arr).len = len;
    }
    arr
}

/// # Safety
/// `site` and `frame` as for `pleon_rt_integer_overflow`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_range_sum(
    first: i64,
    max: i64,
    site: *const Site,
    frame: *const NativeFrame,
) -> i64 {
    let len = i128::from(range_len(first, max, site, frame));
    let sum = (i128::from(first) + i128::from(max)) * len / 2;
    i64::try_from(sum).unwrap_or_else(|_| overflow(site, frame))
}

/// # Safety
/// `site` and `frame` as for `pleon_rt_integer_overflow`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_step_error(
    step: i64,
    site: *const Site,
    frame: *const NativeFrame,
) {
    let why = if step == 0 { "0" } else { "negative" };
    // SAFETY: the caller passes its site and frame.
    unsafe {
        raise_kind(
            site,
            frame,
            KIND_ARGUMENT,
            format_args!("step can't be {why}"),
        )
    }
}

/// # Safety
/// `site` and `frame` as for `pleon_rt_integer_overflow`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_negative_size(site: *const Site, frame: *const NativeFrame) {
    // SAFETY: the caller passes its site and frame.
    unsafe {
        raise_kind(
            site,
            frame,
            KIND_ARGUMENT,
            format_args!("negative array size"),
        )
    }
}

/// # Safety
/// `site` must be null or the raise's compiler-emitted site, and `frame`
/// null or the raising function's frame pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_integer_overflow(site: *const Site, frame: *const NativeFrame) {
    // SAFETY: the caller passes its site and frame.
    unsafe { raise_kind(site, frame, KIND_RANGE, format_args!("integer overflow")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn array_slots_append_pad_and_count_from_the_end() {
        let arr = pleon_rt_array_new(2, i64::from(ELEM_TAGGED));
        // SAFETY: `arr` is a live array of two slots.
        unsafe {
            *pleon_rt_array_slot(arr, -1, 1, NO_SITE, NO_FRAME) = 7;
            *pleon_rt_array_slot(arr, 2, 0, NO_SITE, NO_FRAME) = 9;
            *pleon_rt_array_slot(arr, 5, 1, NO_SITE, NO_FRAME) = 11;
            let a = &*arr;
            let slots = core::slice::from_raw_parts(a.ptr, a.len as usize);
            assert_eq!(slots[1..], [7, 9, TAG_NIL, TAG_NIL, 11]);
        }
    }

    const NO_SITE: *const Site = core::ptr::null();
    const NO_FRAME: *const NativeFrame = core::ptr::null();

    fn range_sum(first: i64, max: i64) -> i64 {
        // SAFETY: no site and no frame are allowed.
        unsafe { pleon_rt_range_sum(first, max, NO_SITE, NO_FRAME) }
    }

    #[test]
    fn ranges_sum_and_count_without_overflowing_on_the_way() {
        assert_eq!(range_sum(1, 100), 5050);
        assert_eq!(range_sum(5, 4), 0);
        assert_eq!(range_sum(-3, 3), 0);
        assert_eq!(range_sum(i64::MAX - 1, i64::MAX - 1), i64::MAX - 1);
        assert_eq!(range_len(i64::MIN, i64::MIN + 2, NO_SITE, NO_FRAME), 3);
        assert_eq!(range_len(3, 1, NO_SITE, NO_FRAME), 0);
    }

    #[test]
    fn range_to_a_stops_at_the_i64_bound() {
        let arr = unsafe { pleon_rt_range_to_a(i64::MAX - 1, i64::MAX, NO_SITE, NO_FRAME) };
        // SAFETY: `arr` is a live array returned above.
        let (len, slots) = unsafe { ((*arr).len, core::slice::from_raw_parts((*arr).ptr, 2)) };
        assert_eq!(len, 2);
        assert_eq!(slots, [(i64::MAX - 1) as u64, i64::MAX as u64]);
    }

    #[test]
    fn floats_format_like_ruby() {
        let cases = [
            (1.0, "1.0"),
            (100.0, "100.0"),
            (-0.0, "-0.0"),
            (2.5, "2.5"),
            (1.0 / 3.0, "0.3333333333333333"),
            (1e14, "100000000000000.0"),
            (1e15, "1.0e+15"),
            (1234567890123456.8, "1234567890123456.8"),
            (1e15 + 1.0, "1.000000000000001e+15"),
            (1.5e15, "1.5e+15"),
            (1e20, "1.0e+20"),
            (1e100, "1.0e+100"),
            (0.0001, "0.0001"),
            (0.0001234, "0.0001234"),
            (0.00001, "1.0e-05"),
            (1.234e-5, "1.234e-05"),
            (123_456_789.123_456_79, "123456789.12345679"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
        ];
        for (x, want) in cases {
            let out = format_float(x);
            assert_eq!(core::str::from_utf8(out.as_bytes()).unwrap(), want, "{x:?}");
        }
    }

    #[test]
    fn integer_float_comparison_is_exact() {
        assert_eq!(pleon_rt_int_float_cmp(1, 1.0), 0);
        assert_eq!(pleon_rt_int_float_cmp(1, 1.5), -1);
        assert_eq!(pleon_rt_int_float_cmp(-1, -1.5), 1);
        assert_eq!(pleon_rt_int_float_cmp((1 << 53) + 1, 9007199254740992.0), 1);
        assert_eq!(pleon_rt_int_float_cmp(i64::MAX, 9.3e18), -1);
        assert_eq!(pleon_rt_int_float_cmp(0, f64::NAN), 2);
    }

    fn text(s: *const RString) -> String {
        // SAFETY: tests pass strings the runtime just built.
        String::from_utf8(unsafe { RString::bytes(s) }.to_vec()).unwrap()
    }

    #[test]
    fn builds_strings_with_inline_bytes() {
        let s = RString::new(&[b"ab", b"", "çd".as_bytes()], &[]);
        assert_eq!(text(s), "abçd");
        // SAFETY: `s` is live.
        unsafe {
            assert_eq!((*s).header.class_id, CLASS_STRING);
            assert_eq!(pleon_rt_str_length(s), 4);
            assert_eq!(
                pleon_rt_str_eq(s, RString::new(&["abçd".as_bytes()], &[])),
                1
            );
            assert_eq!(text(pleon_rt_str_concat(s, s)), "abçdabçd");
        }
    }

    #[test]
    fn concat_with_an_empty_side_is_still_a_new_string() {
        let (a, e) = (RString::new(&[b"ab"], &[]), RString::new(&[b""], &[]));
        // SAFETY: both strings are live.
        unsafe {
            assert!(!core::ptr::eq(pleon_rt_str_concat(a, e), a));
            assert_eq!(text(pleon_rt_str_concat(e, a)), "ab");
        }
    }

    #[test]
    fn ascii_flag_tracks_the_bytes() {
        let (plain, wide) = (
            RString::new(&[b"ab", b"c"], &[]),
            RString::new(&["ç".as_bytes()], &[]),
        );
        // SAFETY: both strings are live.
        unsafe {
            assert_eq!((*plain).header.flags & FLAG_ASCII, FLAG_ASCII);
            assert_eq!((*wide).header.flags & FLAG_ASCII, 0);
            assert_eq!(pleon_rt_str_length(plain), 3);
            assert_eq!(pleon_rt_str_length(wide), 1);
            assert_eq!(
                (*pleon_rt_int_to_s(-5)).header.flags & FLAG_ASCII,
                FLAG_ASCII
            );
        }
    }

    #[test]
    fn builder_appends_strings_and_integers_into_one_string() {
        let (a, b) = (
            RString::new(&[b"x="], &[]),
            RString::new(&["ç".as_bytes()], &[]),
        );
        let buf = pleon_rt_strbuf_new(2);
        // SAFETY: the builder and strings are live; the builder is finished once.
        let s = unsafe {
            pleon_rt_strbuf_push_str(buf, a);
            pleon_rt_strbuf_push_int(buf, i64::MIN);
            pleon_rt_strbuf_push_str(buf, b);
            pleon_rt_strbuf_finish(buf)
        };
        assert_eq!(text(s), "x=-9223372036854775808ç");
    }

    #[test]
    fn growing_keeps_the_array_and_its_elements() {
        let arr = pleon_rt_array_new(0, i64::from(ELEM_INT));
        // SAFETY: `arr` is live, and each slot written is below the length.
        unsafe {
            assert_eq!((*arr).header.class_id, CLASS_ARRAY);
            assert_eq!((*arr).header.flags >> ELEM_SHIFT, ELEM_INT);
            for i in 0..100 {
                pleon_rt_array_grow(arr).write(i as u64 * 3);
            }
            assert_eq!((*arr).len, 100);
            assert!((*arr).cap >= 100);
            let elems = core::slice::from_raw_parts((*arr).ptr, 100);
            assert!(elems.iter().enumerate().all(|(i, &v)| v == i as u64 * 3));
        }
    }

    #[test]
    fn shifting_then_growing_keeps_the_remaining_elements() {
        let arr = pleon_rt_array_new(0, i64::from(ELEM_INT));
        // SAFETY: `arr` is live, and each slot read or written is below the length.
        unsafe {
            for i in 0..10u64 {
                pleon_rt_array_grow(arr).write(i);
            }
            for _ in 0..3 {
                pleon_rt_array_shift(arr);
            }
            for i in 10..200u64 {
                pleon_rt_array_grow(arr).write(i);
            }
            assert_eq!((*arr).len, 197);
            let elems = core::slice::from_raw_parts((*arr).ptr, 197);
            assert!(elems.iter().enumerate().all(|(i, &v)| v == i as u64 + 3));
            assert_eq!(array_gap((*arr).header.flags), 0);
        }
    }

    #[test]
    fn integer_to_s_covers_the_whole_range() {
        assert_eq!(text(pleon_rt_int_to_s(i64::MIN)), "-9223372036854775808");
        assert_eq!(text(pleon_rt_int_to_s(0)), "0");
    }

    #[test]
    fn float_sort_keys_order_totally_around_nan() {
        use core::cmp::Ordering::{Equal, Greater, Less};
        let nan = f64::NAN;
        assert_eq!(float_key_order(0.0, -0.0), Equal);
        assert_eq!(float_key_order(1.0, 2.0), Less);
        assert_eq!(float_key_order(nan, 1.0), Greater);
        assert_eq!(float_key_order(1.0, nan), Less);
        assert_eq!(float_key_order(nan, nan), Equal);
        let mut keys: Vec<f64> = (0..500)
            .map(|i| if i % 7 == 0 { nan } else { f64::from(i % 13) })
            .collect();
        keys.sort_by(|a, b| float_key_order(*a, *b));
        assert!(keys[..keys.len() - 72].iter().all(|k| !k.is_nan()));
    }
}
