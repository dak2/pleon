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

mod fiber;

mod trace;

pub use trace::NativeFrame;

mod inspect;

mod bignum;

mod string;

mod format;

mod symbol;

pub mod kernel;

pub mod io;

use exc::{
    KIND_ARGUMENT, KIND_FLOAT_DOMAIN, KIND_INDEX, KIND_RANGE, KIND_TYPE, KIND_ZERO_DIVISION,
    raise_kind,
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

impl core::fmt::Write for Stdout {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.write_all(s.as_bytes());
        Ok(())
    }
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
    #[allow(clippy::new_ret_no_self)]
    fn new_known(parts: &[&[u8]], pins: &[*const Header], ascii: bool) -> *mut RString;
}

impl StringObj for RString {
    unsafe fn bytes<'a>(s: *const RString) -> &'a [u8] {
        // SAFETY: the caller passes a live string, whose `ptr` covers `len` bytes.
        unsafe { core::slice::from_raw_parts((*s).ptr, (*s).len) }
    }

    // Not borrowed from live strings by callers that allocate first: a
    // collection may free them, so callers pin what `parts` points into.
    fn new(parts: &[&[u8]], pins: &[*const Header]) -> *mut RString {
        Self::new_known(parts, pins, false)
    }

    // Not a scan when `ascii` is set: the caller already knows the bytes are ASCII.
    fn new_known(parts: &[&[u8]], pins: &[*const Header], ascii: bool) -> *mut RString {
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
            let bytes_are_ascii = ascii || core::slice::from_raw_parts(data, len).is_ascii();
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
/// `raise_kind`.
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
    keep_freed_pages();
    // SAFETY: the caller passes `main`'s arguments.
    unsafe { kernel::init(argc, argv) };
    overflow::init();
}

// Not glibc's defaults: a sweep frees buffers in a batch, glibc trims the heap
// top, and the next allocations fault every page back in (so_lists: 16k faults).
// Not a 32 MiB mmap threshold: realloc of 128K-32M buffers loses mremap and
// copies; two arrays grown alternately ran 68% slower.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn keep_freed_pages() {
    // SAFETY: mallopt only changes glibc's tunables.
    unsafe {
        libc::mallopt(libc::M_TRIM_THRESHOLD, 64 << 20);
        libc::mallopt(libc::M_TOP_PAD, 1 << 20);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn keep_freed_pages() {}

// Not zeroed past the header: compiled code clears the fields itself with a
// constant-size store LLVM merges with the initializing stores, and nothing can
// collect in between. Not inlined into compiled code: LLVM deletes an unused
// object only through a call it knows allocates, and a tail call keeps the
// slow path out of this one's frame.
#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_alloc(size: i64, class_id: i64, class: *const u32) -> *mut Header {
    match gc::take_small(size as usize) {
        Some(p) => with_header(p.as_ptr(), class_id, class),
        None => alloc_slow(size, class_id, class),
    }
}

// Not returning to the fast path: a tail call leaves it without a frame.
#[cold]
#[inline(never)]
fn alloc_slow(size: i64, class_id: i64, class: *const u32) -> *mut Header {
    let layout = usize::try_from(size)
        .ok()
        .and_then(|s| Layout::from_size_align(s, align_of::<u64>()).ok())
        .filter(|l| l.size() >= size_of::<Header>())
        .unwrap_or_else(|| capacity_overflow());
    with_header(gc::alloc(layout, false, &[]).as_ptr(), class_id, class)
}

#[inline(always)]
fn with_header(obj: *mut Header, class_id: i64, class: *const u32) -> *mut Header {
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

#[cfg(test)]
pub fn alloc_zeroed(size: i64, class_id: i64, class: *const u32) -> *mut Header {
    let obj = pleon_rt_alloc(size, class_id, class);
    unsafe {
        obj.add(1)
            .cast::<u8>()
            .write_bytes(0, size as usize - size_of::<Header>());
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
/// `arr` must be a live array and `0 < k < len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_array_rotate(arr: *mut RArray, k: i64) {
    unsafe { core::slice::from_raw_parts_mut((*arr).ptr, (*arr).len as usize) }
        .rotate_left(k as usize);
}

/// # Safety
/// `arr` must be a live array with at least one element.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_array_fill_first(arr: *mut RArray) {
    let slots = unsafe { core::slice::from_raw_parts_mut((*arr).ptr, (*arr).len as usize) };
    let v = slots[0];
    slots.fill(v);
}

/// # Safety
/// `arr` and `other` must be live arrays of one element type, and
/// `start <= stop <= len`. `other` may be `arr`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_array_splice(
    arr: *mut RArray,
    start: i64,
    stop: i64,
    other: *const RArray,
) {
    unsafe {
        let (start, stop) = (start as usize, stop as usize);
        let len = (*arr).len as usize;
        let m = (*other).len as usize;
        // Not read in place when it is `arr`: reserving may move the buffer
        // and the tail move overwrites it.
        let copy: Vec<u64>;
        let src: &[u64] = if core::ptr::eq(arr, other) {
            copy = core::slice::from_raw_parts((*other).ptr, m).to_vec();
            &copy
        } else {
            core::slice::from_raw_parts((*other).ptr, m)
        };
        let new_len = len - (stop - start) + m;
        reserve(arr, new_len);
        let ptr = (*arr).ptr;
        core::ptr::copy(ptr.add(stop), ptr.add(start + m), len - stop);
        core::ptr::copy_nonoverlapping(src.as_ptr(), ptr.add(start), m);
        (*arr).len = new_len as i64;
    }
}

/// # Safety
/// `arr` must be a live array and `n * len` must not overflow a buffer size.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_array_times(
    arr: *const RArray,
    n: i64,
    elem: i64,
) -> *mut RArray {
    let len = unsafe { (*arr).len } as usize;
    let total = len
        .checked_mul(n as usize)
        .unwrap_or_else(|| capacity_overflow());
    let out = array_pinned(total as i64, elem, &[arr.cast()]);
    // SAFETY: `out` was reserved for `total` slots, `arr` holds `len`, and a
    // collection in between cannot free `arr`, which was pinned.
    unsafe {
        let from = (*arr).ptr;
        let to = (*out).ptr;
        if len == 1 {
            core::slice::from_raw_parts_mut(to, total).fill(*from);
        } else if total > 0 {
            core::ptr::copy_nonoverlapping(from, to, len);
            let mut filled = len;
            while filled < total {
                let step = filled.min(total - filled);
                core::ptr::copy_nonoverlapping(to, to.add(filled), step);
                filled += step;
            }
        }
        (*out).len = total as i64;
    }
    out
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
            // Not `==` on the holes: they are nil, and nil equals nil.
            ELEM_FLOAT => x.iter().zip(y).all(|(p, q)| {
                p == q && *p == HOLE_FLOAT || f64::from_bits(*p) == f64::from_bits(*q)
            }),
            ELEM_STRING => x.iter().zip(y).all(|(p, q)| {
                p == q
                    || *p != 0 && *q != 0 && string::eq(*p as *const RString, *q as *const RString)
            }),
            ELEM_ARRAY => (x.iter().zip(y)).all(|(p, q)| {
                p == q || *p != 0 && *q != 0 && array_eq(*p as *const RArray, *q as *const RArray)
            }),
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
    match (bignum::is_big(a), bignum::is_big(b)) {
        (true, true) => return unsafe { bignum::pleon_rt_int_eq(p, q) },
        (false, false) => {}
        _ => return false,
    }
    unsafe { string::eq(p as *const RString, q as *const RString) }
}

// Not `partial_cmp` alone: NaN makes it non-total, and `sort_by` may panic then.
// Not `total_cmp` alone: it orders -0.0 before 0.0, where Ruby ties them.
fn float_key_order(x: f64, y: f64) -> core::cmp::Ordering {
    x.partial_cmp(&y).unwrap_or_else(|| x.total_cmp(&y))
}

// SAFETY: `v` must be a tagged Integer or Float.
unsafe fn tagged_float(v: u64) -> Option<f64> {
    if v & TAG_INT != 0 {
        return None;
    }
    if v & FLONUM_MASK == TAG_FLONUM {
        return Some(from_flonum(v));
    }
    let obj = v as usize as *const Header;
    // SAFETY: a word that is not a fixnum or flonum is a live object.
    unsafe { ((*obj).class_id == CLASS_FLOAT).then(|| (*obj.cast::<RFloat>()).value) }
}

// Not `int_ordering` alone: an `Integer | Float` key mixes both, and NaN
// sorts as `float_key_order` puts it.
// SAFETY: `a` and `b` must be tagged Integers or Floats.
unsafe fn num_ordering(a: u64, b: u64) -> core::cmp::Ordering {
    use core::cmp::Ordering;
    let int_float = |i: u64, f: f64| match unsafe { bignum::pleon_rt_int_float_cmp_tagged(i, f) } {
        -1 => Ordering::Less,
        0 => Ordering::Equal,
        1 => Ordering::Greater,
        // SAFETY: `i` is a tagged Integer.
        _ => float_key_order(unsafe { bignum::pleon_rt_int_to_f(i) }, f),
    };
    match unsafe { (tagged_float(a), tagged_float(b)) } {
        (None, None) => unsafe { bignum::int_ordering(a, b) },
        (Some(x), Some(y)) => float_key_order(x, y),
        (None, Some(y)) => int_float(a, y),
        (Some(x), None) => int_float(b, x).reverse(),
    }
}

fn float_slot_order(a: u64, b: u64) -> core::cmp::Ordering {
    float_key_order(f64::from_bits(a), f64::from_bits(b))
}

// SAFETY: both must be live Strings.
unsafe fn string_slot_order(a: u64, b: u64) -> core::cmp::Ordering {
    // SAFETY: the caller passes live strings.
    unsafe { RString::bytes(a as *const RString).cmp(RString::bytes(b as *const RString)) }
}

// SAFETY: the slots must be keys of kind `elem`, without holes.
unsafe fn sort_slots(slots: &mut [u64], elem: u32, fixnums: bool) {
    match elem {
        // Not `sort_unstable`: -0.0 and 0.0, equal Strings and equal Bignums
        // tie yet can be told apart.
        ELEM_FLOAT => slots.sort_by(|&a, &b| float_slot_order(a, b)),
        // SAFETY: String slots hold live strings.
        ELEM_STRING => slots.sort_by(|&a, &b| unsafe { string_slot_order(a, b) }),
        // Equal fixnums are one word, and tagging keeps their order.
        ELEM_TAGGED if fixnums => slots.sort_unstable_by_key(|&x| x as i64),
        // SAFETY: tagged slots hold Integers or Floats.
        ELEM_TAGGED => slots.sort_by(|&a, &b| unsafe { num_ordering(a, b) }),
        _ => slots.sort_unstable_by_key(|&x| x as i64),
    }
}

/// # Safety
/// `keys` must point to a live array of Integers, Floats or Strings, and
/// `src` to a live array of the same length; `site` and `frame` as for
/// `raise_kind`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_array_sort_by(
    src: *const RArray,
    keys: *const RArray,
    site: *const Site,
    frame: *const NativeFrame,
) -> *mut RArray {
    // SAFETY: the caller passes live arrays, whose `ptr` covers `len` slots.
    let (slots, elem) = unsafe {
        (
            core::slice::from_raw_parts((*keys).ptr, (*keys).len as usize),
            ((*keys).header.flags >> ELEM_SHIFT) & 0xff,
        )
    };
    let fixnums = elem == ELEM_TAGGED && slots.iter().all(|&x| x & 1 == 1);
    // Not left to the comparators: they read a String or Integer hole as a
    // pointer. `sort` passes the receiver as the keys, so it may have holes.
    // Not scanned for fixnums: nil is no fixnum, and they hold no Float.
    let hole = !fixnums
        && matches!(elem, ELEM_STRING | ELEM_TAGGED)
        && slots.len() > 1
        && slots.contains(&TAG_NIL);
    // A Float hole is a NaN too, so one scan finds both. A lone key is never
    // compared.
    let unordered = match elem {
        ELEM_FLOAT => slots.len() > 1 && slots.iter().any(|&x| f64::from_bits(x).is_nan()),
        // SAFETY: without a hole, tagged slots hold Integers or Floats.
        ELEM_TAGGED => {
            !fixnums
                && !hole
                && slots.len() > 1
                && slots
                    .iter()
                    .any(|&x| unsafe { tagged_float(x) }.is_some_and(f64::is_nan))
        }
        _ => false,
    };
    if hole || unordered {
        let other = match elem {
            ELEM_FLOAT if slots.contains(&HOLE_FLOAT) => "NilClass with Float",
            ELEM_FLOAT | ELEM_TAGGED if unordered => "Float with NaN",
            ELEM_STRING => "NilClass with String",
            _ => "NilClass with Integer",
        };
        let msg = format_args!("comparison of {other} failed");
        // SAFETY: the caller passes its site and frame.
        unsafe { raise_kind(site, frame, KIND_ARGUMENT, msg) };
        return array_pinned(0, i64::from(ELEM_INT), &[]);
    }
    // SAFETY: `src` is live.
    let src_elem = unsafe { i64::from(((*src).header.flags >> ELEM_SHIFT) & 0xff) };
    if core::ptr::eq(src, keys) {
        let out = array_pinned(slots.len() as i64, src_elem, &[src.cast()]);
        // SAFETY: `out` was reserved for `slots.len()` slots, which `src`,
        // pinned through the allocation, still holds.
        unsafe {
            core::ptr::copy_nonoverlapping(slots.as_ptr(), (*out).ptr, slots.len());
            (*out).len = slots.len() as i64;
            sort_slots(
                core::slice::from_raw_parts_mut((*out).ptr, slots.len()),
                elem,
                fixnums,
            );
        }
        return out;
    }
    let mut order: Vec<(u64, u32)> = slots.iter().copied().zip(0u32..).collect();
    match elem {
        // Fixnum words keep their order. Not `sort_unstable` with an index
        // tiebreak: it loses to the stable sort on keys made of sorted runs.
        ELEM_TAGGED if fixnums => order.sort_by_key(|p| p.0 as i64),
        // Not `sort_unstable`: equal keys keep their order, so output never
        // depends on the algorithm.
        ELEM_FLOAT => order.sort_by(|a, b| float_slot_order(a.0, b.0)),
        // SAFETY: String slots hold live strings.
        ELEM_STRING => order.sort_by(|a, b| unsafe { string_slot_order(a.0, b.0) }),
        // SAFETY: tagged slots hold Integers or Floats.
        ELEM_TAGGED => order.sort_by(|a, b| unsafe { num_ordering(a.0, b.0) }),
        _ => order.sort_by_key(|p| p.0 as i64),
    }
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

/// # Safety
/// `arr` must point to a live array of Integers; `site` and `frame` as for
/// `raise_kind`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_array_pack_bytes(
    arr: *const RArray,
    site: *const Site,
    frame: *const NativeFrame,
) -> *mut RString {
    // SAFETY: the caller passes a live array, whose `ptr` covers `len` slots.
    let (slots, elem) = unsafe {
        (
            core::slice::from_raw_parts((*arr).ptr, (*arr).len as usize),
            ((*arr).header.flags >> ELEM_SHIFT) & 0xff,
        )
    };
    // Not into the String as it is read: collected first, so `arr` needs no
    // pin across the allocation.
    let mut bytes = Vec::with_capacity(slots.len());
    for &x in slots {
        let n = match elem {
            ELEM_TAGGED if x == TAG_NIL => {
                let msg = format_args!("no implicit conversion of nil into Integer");
                // SAFETY: the caller passes its site and frame.
                unsafe { raise_kind(site, frame, KIND_TYPE, msg) };
                return string::new_as(&[], &[], FLAG_BINARY | FLAG_ASCII);
            }
            // SAFETY: the other slots hold tagged Integers.
            ELEM_TAGGED => unsafe { bignum::pleon_rt_int_low_word(x) },
            _ => x as i64,
        };
        bytes.push(n as u8);
    }
    let ascii = if bytes.is_ascii() { FLAG_ASCII } else { 0 };
    string::new_as(&[&bytes], &[], FLAG_BINARY | ascii)
}

/// # Safety
/// `arr` must point to a live array of arrays whose element kind is `elem`;
/// `site` and `frame` as for `raise_kind`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_array_transpose(
    arr: *const RArray,
    elem: i64,
    site: *const Site,
    frame: *const NativeFrame,
) -> *mut RArray {
    // SAFETY: the caller passes a live array, whose `ptr` covers `len` slots.
    let rows = unsafe { core::slice::from_raw_parts((*arr).ptr, (*arr).len as usize) };
    let empty = || array_pinned(0, i64::from(ELEM_ARRAY), &[]);
    let mut width = None;
    for &row in rows {
        if row == TAG_NIL {
            let msg = format_args!("no implicit conversion of nil into Array");
            // SAFETY: the caller passes its site and frame.
            unsafe { raise_kind(site, frame, KIND_TYPE, msg) };
            return empty();
        }
        // SAFETY: a slot that is not nil holds a live array.
        let len = unsafe { (*(row as *const RArray)).len };
        let n = *width.get_or_insert(len);
        if len != n {
            let msg = format_args!("element size differs ({len} should be {n})");
            // SAFETY: the caller passes its site and frame.
            unsafe { raise_kind(site, frame, KIND_INDEX, msg) };
            return empty();
        }
    }
    let n = width.unwrap_or(0);
    let out = array_pinned(n, i64::from(ELEM_ARRAY), &[arr.cast()]);
    for j in 0..n as usize {
        let column = array_pinned(rows.len() as i64, elem, &[arr.cast(), out.cast()]);
        // SAFETY: `column` was reserved for one slot per row, and each row
        // holds `n` slots. `arr`, pinned through every allocation, keeps the
        // rows alive, and `out` its columns; `out` was reserved for `n`.
        unsafe {
            for (i, &row) in rows.iter().enumerate() {
                *(*column).ptr.add(i) = *(*(row as *const RArray)).ptr.add(j);
            }
            (*column).len = rows.len() as i64;
            *(*out).ptr.add(j) = column as u64;
            (*out).len = j as i64 + 1;
        }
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

// Not thread-local: generated code reads it with plain loads.
#[allow(non_upper_case_globals)]
#[unsafe(no_mangle)]
pub static pleon_rt_holes: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// # Safety
/// `arr` must be a live array; `site` and `frame` as for `raise_kind`.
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
            let elem = (*arr).header.flags >> ELEM_SHIFT & 0xff;
            let fill = if pad != 0 {
                Some(TAG_NIL)
            } else {
                hole_word(elem)
            };
            // Not Ruby's padding: only an internal raw Integer array has no hole word.
            if at > len && fill.is_none() {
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
            if at > len && pad == 0 {
                pleon_rt_holes.store(1, core::sync::atomic::Ordering::Relaxed);
            }
            reserve(arr, need);
            core::slice::from_raw_parts_mut((*arr).ptr.add(len as usize), (at - len) as usize)
                .fill(fill.unwrap_or(TAG_NIL));
            (*arr).len = need as i64;
        }
        (*arr).ptr.add(at as usize)
    }
}

/// # Safety
/// `site` and `frame` as for `raise_kind`.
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
/// `site` and `frame` as for `raise_kind`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_hole_error(
    index: i64,
    site: *const Site,
    frame: *const NativeFrame,
) {
    let msg = format_args!("element {index} is nil, which the element type cannot hold");
    unsafe { raise_kind(site, frame, KIND_TYPE, msg) }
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
                out.write_all(match slot as u8 {
                    0 => b"false\n",
                    1 => b"true\n",
                    _ => b"\n",
                });
            }
        }
        ELEM_STRING => {
            for &slot in slots {
                if slot == TAG_NIL {
                    out.write_all(b"\n");
                    continue;
                }
                let bytes = unsafe { RString::bytes(slot as usize as *const RString) };
                out.write_line(bytes);
            }
        }
        ELEM_ARRAY => {
            for &slot in slots {
                if slot == TAG_NIL {
                    out.write_all(b"\n");
                    continue;
                }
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
                if slot == HOLE_FLOAT {
                    out.write_all(b"\n");
                    continue;
                }
                let mut line = format_float(f64::from_bits(slot));
                line.push(b'\n');
                out.write_all(line.as_bytes());
            }
        }
        _ => unreachable!("the checker rejects `puts` of objects"),
    }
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
                    CLASS_INTEGER => {
                        debug_assert!(bignum::is_big(obj));
                        bignum::write_decimal_to(out, v);
                        out.write_all(b"\n");
                    }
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
    unsafe {
        let (ab, bb) = (RString::bytes(a), RString::bytes(b));
        let encoding = string::joined_binary((*a).header.flags, ab, (*b).header.flags, bb);
        string::new_as(&[ab, bb], &[a.cast(), b.cast()], encoding)
    }
}

/// # Safety
/// `a` and `b` must point to live `RString`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_eq(a: *const RString, b: *const RString) -> u8 {
    // SAFETY: generated code passes only live strings.
    unsafe { u8::from(string::eq(a, b)) }
}

/// # Safety
/// `s` must point to a live `RString`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_length(s: *const RString) -> i64 {
    // SAFETY: generated code passes only live strings.
    let (bytes, flags) = unsafe { (RString::bytes(s), (*s).header.flags) };
    if string::bytewise(flags) {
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

pub struct StrBuf(Vec<u8>, u32);

const SPARE_CAP_MAX: usize = 1 << 16;

#[cfg(not(test))]
struct SpareBuf(core::cell::UnsafeCell<Option<Box<StrBuf>>>);

// Not a lock: generated programs are single-threaded.
#[cfg(not(test))]
unsafe impl Sync for SpareBuf {}

// Not a fresh builder per interpolation: its malloc, growth and free cost as much as the string work.
#[cfg(not(test))]
static SPARE: SpareBuf = SpareBuf(core::cell::UnsafeCell::new(None));

#[cfg(not(test))]
fn with_spare<R>(f: impl FnOnce(&mut Option<Box<StrBuf>>) -> R) -> R {
    f(unsafe { &mut *SPARE.0.get() })
}

// Not the static: Rust's test threads must not share a slot.
#[cfg(test)]
std::thread_local! {
    static SPARE: core::cell::RefCell<Option<Box<StrBuf>>> = const { core::cell::RefCell::new(None) };
}

#[cfg(test)]
fn with_spare<R>(f: impl FnOnce(&mut Option<Box<StrBuf>>) -> R) -> R {
    SPARE.with_borrow_mut(f)
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_strbuf_new(cap: i64) -> *mut StrBuf {
    let mut buf = with_spare(Option::take).unwrap_or_else(|| Box::new(StrBuf(Vec::new(), 0)));
    buf.0.reserve(cap as usize);
    buf.1 = FLAG_ASCII;
    Box::into_raw(buf)
}

/// # Safety
/// `buf` must come from `pleon_rt_strbuf_new` and not be finished; `s` must be a live `RString`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_strbuf_push_str(buf: *mut StrBuf, s: *const RString) {
    // SAFETY: generated code passes a live builder and string.
    unsafe {
        let (have, add) = ((*buf).1, (*s).header.flags);
        (*buf).1 = string::joined_binary(have, &(*buf).0, add, RString::bytes(s));
        (*buf).0.extend_from_slice(RString::bytes(s));
    }
}

/// # Safety
/// `buf` must come from `pleon_rt_strbuf_new` and not be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_strbuf_finish(buf: *mut StrBuf) -> *mut RString {
    // SAFETY: the builder was boxed by `pleon_rt_strbuf_new` and is consumed here.
    let mut buf = unsafe { Box::from_raw(buf) };
    let s = string::new_as(&[&buf.0], &[], buf.1);
    if buf.0.capacity() <= SPARE_CAP_MAX {
        buf.0.clear();
        with_spare(|slot| {
            if slot.is_none() {
                *slot = Some(buf);
            }
        });
    }
    s
}

/// # Safety
/// `site` and `frame` as for `raise_kind`.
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

/// # Safety
/// `site` and `frame` as for `raise_kind`.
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
/// `site` and `frame` as for `raise_kind`.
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

    #[test]
    fn padding_a_typed_array_fills_its_hole_word() {
        for (elem, hole) in [
            (ELEM_TAGGED, TAG_NIL),
            (ELEM_FLOAT, HOLE_FLOAT),
            (ELEM_BOOL, 2),
        ] {
            let arr = pleon_rt_array_new(0, i64::from(elem));
            unsafe {
                *pleon_rt_array_slot(arr, 2, 0, NO_SITE, NO_FRAME) = 1;
                let a = &*arr;
                let slots = core::slice::from_raw_parts(a.ptr, a.len as usize);
                assert_eq!(slots, [hole, hole, 1]);
            }
        }
        assert_eq!(
            pleon_rt_holes.load(core::sync::atomic::Ordering::Relaxed),
            1
        );
    }

    const NO_SITE: *const Site = core::ptr::null();
    const NO_FRAME: *const NativeFrame = core::ptr::null();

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
            pleon_rt_strbuf_push_str(buf, b);
            pleon_rt_strbuf_finish(buf)
        };
        assert_eq!(text(s), "x=ç");
    }

    #[test]
    fn builder_resets_flag_and_bytes_when_reused() {
        let (wide, plain) = (
            RString::new(&["ç".as_bytes()], &[]),
            RString::new(&[b"ab"], &[]),
        );
        unsafe {
            let buf = pleon_rt_strbuf_new(2);
            pleon_rt_strbuf_push_str(buf, wide);
            let first = pleon_rt_strbuf_finish(buf);
            assert_eq!((*first).header.flags & FLAG_ASCII, 0);
            let buf = pleon_rt_strbuf_new(2);
            pleon_rt_strbuf_push_str(buf, plain);
            let second = pleon_rt_strbuf_finish(buf);
            assert_eq!((*second).header.flags & FLAG_ASCII, FLAG_ASCII);
            assert_eq!(text(second), "ab");
        }
    }

    #[test]
    fn builder_flags_ascii_only_builds_and_not_wide_ones() {
        let (wide, plain) = (
            RString::new(&["ç".as_bytes()], &[]),
            RString::new(&[b"ab"], &[]),
        );
        unsafe {
            let buf = pleon_rt_strbuf_new(2);
            pleon_rt_strbuf_push_str(buf, plain);
            pleon_rt_strbuf_push_float(buf, 1.5);
            bignum::pleon_rt_strbuf_push_int_tagged(buf, 7 << 1 | 1);
            let ascii = pleon_rt_strbuf_finish(buf);
            assert_eq!(text(ascii), "ab1.57");
            assert_eq!((*ascii).header.flags & FLAG_ASCII, FLAG_ASCII);
            let buf = pleon_rt_strbuf_new(2);
            pleon_rt_strbuf_push_str(buf, plain);
            pleon_rt_strbuf_push_str(buf, wide);
            let mixed = pleon_rt_strbuf_finish(buf);
            assert_eq!((*mixed).header.flags & FLAG_ASCII, 0);
            let buf = pleon_rt_strbuf_new(2);
            pleon_rt_strbuf_push_str(buf, plain);
            let again = pleon_rt_strbuf_finish(buf);
            assert_eq!((*again).header.flags & FLAG_ASCII, FLAG_ASCII);
        }
    }

    #[test]
    fn consecutive_builds_reuse_one_builder() {
        let buf = pleon_rt_strbuf_new(2);
        unsafe { pleon_rt_strbuf_finish(buf) };
        let again = pleon_rt_strbuf_new(2);
        assert_eq!(again, buf);
        unsafe { pleon_rt_strbuf_finish(again) };
    }

    #[test]
    fn oversized_builder_is_not_retained() {
        let buf = pleon_rt_strbuf_new((SPARE_CAP_MAX + 1) as i64);
        unsafe { pleon_rt_strbuf_finish(buf) };
        assert!(with_spare(|slot| slot.is_none()));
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
    fn sort_by_fixnum_keys_keeps_ties_in_source_order() {
        let n = 200u64;
        let src = pleon_rt_array_new(0, i64::from(ELEM_INT));
        let keys = pleon_rt_array_new(0, i64::from(ELEM_TAGGED));
        // SAFETY: both arrays are live, and fixnum keys never raise, so the
        // site and frame are not read.
        unsafe {
            for i in 0..n {
                pleon_rt_array_grow(src).write(i);
                pleon_rt_array_grow(keys).write(((i * 7 % 5) << 1) | 1);
            }
            let out = pleon_rt_array_sort_by(src, keys, core::ptr::null(), core::ptr::null());
            let got = core::slice::from_raw_parts((*out).ptr, (*out).len as usize);
            let mut want: Vec<u64> = (0..n).collect();
            want.sort_by_key(|i| i * 7 % 5);
            assert_eq!(got, want);
        }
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
