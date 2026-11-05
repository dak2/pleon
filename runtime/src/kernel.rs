use core::sync::atomic::{AtomicPtr, Ordering};

use pleon_abi::kernel::Bad::{Invalid, Overflow};
use pleon_abi::kernel::parse;

use crate::exc::{KIND_ARGUMENT, KIND_RANGE, raise_kind};
use crate::prelude::*;
use crate::{
    CLASS_INTEGER, ELEM_STRING, Header, NativeFrame, RArray, RInteger, RString, Site, StringObj,
    TAG_INT, array_with_capacity,
};

// Not rebuilt per read: `ARGV` is one array, and `ARGV.shift` must stick.
// Not mangled: compiled code loads it, since its address never changes.
#[unsafe(export_name = "pleon_argv")]
pub static ARGV: AtomicPtr<RArray> = AtomicPtr::new(core::ptr::null_mut());

pub fn roots(mut mark: impl FnMut(*mut Header)) {
    let argv = ARGV.load(Ordering::Relaxed);
    if !argv.is_null() {
        mark(argv.cast());
    }
}

/// # Safety
/// `argv` must hold `argc` C strings.
pub unsafe fn init(argc: i64, argv: *const *const core::ffi::c_char) {
    let n = argc.max(1) as usize - 1;
    let arr = array_with_capacity(n as i64, i64::from(ELEM_STRING));
    // Not stored last: `RString::new` can collect, and `arr` must be reachable.
    ARGV.store(arr, Ordering::Relaxed);
    for i in 0..n {
        // SAFETY: the caller passes `argc` C strings.
        let arg = unsafe { core::ffi::CStr::from_ptr(*argv.add(i + 1)) };
        let s = RString::new(&[arg.to_bytes()], &[]);
        unsafe {
            *(*arr).ptr.add(i) = s as u64;
            (*arr).len = i as i64 + 1;
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_argv() -> *mut RArray {
    ARGV.load(Ordering::Relaxed)
}

/// # Safety
/// `value` must be a tagged Integer or a live String; `site` and `frame` as
/// for `pleon_rt_integer_overflow`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_integer_of(
    value: u64,
    site: *const Site,
    frame: *const NativeFrame,
) -> i64 {
    if value & TAG_INT != 0 {
        return value as i64 >> 1;
    }
    let obj = value as usize as *const Header;
    unsafe {
        if (*obj).class_id == CLASS_INTEGER {
            return (*obj.cast::<RInteger>()).value;
        }
        pleon_rt_integer_of_str(obj.cast(), site, frame)
    }
}

/// # Safety
/// `s` must be a live String; `site` and `frame` as for `pleon_rt_integer_of`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_integer_of_str(
    s: *const RString,
    site: *const Site,
    frame: *const NativeFrame,
) -> i64 {
    let bytes = unsafe { RString::bytes(s) };
    match parse(bytes) {
        Ok(n) => n,
        Err(Overflow) => overflow_error(site, frame),
        Err(Invalid) => invalid_error(bytes, site, frame),
    }
}

#[cold]
#[inline(never)]
fn overflow_error(site: *const Site, frame: *const NativeFrame) -> i64 {
    unsafe { raise_kind(site, frame, KIND_RANGE, format_args!("integer overflow")) };
    0
}

#[cold]
#[inline(never)]
fn invalid_error(bytes: &[u8], site: *const Site, frame: *const NativeFrame) -> i64 {
    let mut shown = Vec::new();
    crate::inspect::string(&mut shown, bytes);
    let shown = String::from_utf8_lossy(&shown);
    let msg = format_args!("invalid value for Integer(): {shown}");
    unsafe { raise_kind(site, frame, KIND_ARGUMENT, msg) };
    0
}
