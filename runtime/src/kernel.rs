use core::sync::atomic::{AtomicPtr, Ordering};

use crate::exc::{KIND_ARGUMENT, KIND_RANGE, raise_kind};
use crate::prelude::*;
use crate::{
    ELEM_STRING, Header, NativeFrame, RArray, RString, Site, StringObj, array_with_capacity,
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

#[cold]
#[inline(never)]
pub(crate) fn invalid_error(bytes: &[u8], site: *const Site, frame: *const NativeFrame) -> i64 {
    let mut shown = Vec::new();
    crate::inspect::string(&mut shown, bytes);
    let shown = String::from_utf8_lossy(&shown);
    let msg = format_args!("invalid value for Integer(): {shown}");
    unsafe { raise_kind(site, frame, KIND_ARGUMENT, msg) };
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_print_i64(value: i64) {
    let mut buf = itoa::Buffer::new();
    let digits = buf.format(value).as_bytes();
    crate::with_stdout(|out| out.write_all(digits));
}

/// # Safety
/// `s` must point to a live `RString`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_print_str(s: *const RString) {
    // SAFETY: generated code passes only live strings.
    let bytes = unsafe { RString::bytes(s) };
    crate::with_stdout(|out| out.write_all(bytes));
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_print_f64(value: f64) {
    let s = crate::format_float(value);
    crate::with_stdout(|out| out.write_all(s.as_bytes()));
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_print_bool(value: u8) {
    crate::with_stdout(|out| out.write_all(if value != 0 { b"true" } else { b"false" }));
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_putc_i64(value: i64) {
    crate::with_stdout(|out| out.write_byte(value as u8));
}

/// # Safety
/// `s` must point to a live `RString`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_putc_str(s: *const RString) {
    // SAFETY: generated code passes only live strings.
    let bytes = unsafe { RString::bytes(s) };
    // Not the first byte: CRuby writes the first character.
    let n = match bytes.first() {
        None => 0,
        Some(&b) if b < 0xc0 => 1,
        Some(&b) if b < 0xe0 => 2,
        Some(&b) if b < 0xf0 => 3,
        Some(_) => 4,
    };
    crate::with_stdout(|out| out.write_all(&bytes[..n.min(bytes.len())]));
}

// Not read from Rust: generated code indexes the exported table.
#[allow(dead_code)]
pub(crate) struct Chars<const N: usize>(pub(crate) [RString; N]);

// SAFETY: the strings are static and never written.
unsafe impl<const N: usize> Sync for Chars<N> {}

static BYTES: [u8; 256] = {
    let mut b = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        b[i] = i as u8;
        i += 1;
    }
    b
};

const fn char_table<const N: usize>(low: u32) -> Chars<N> {
    let mut c = [const {
        RString {
            header: Header {
                class_id: crate::CLASS_STRING,
                flags: 0,
                class: core::ptr::null(),
            },
            len: 1,
            ptr: core::ptr::null(),
            cap: 0,
        }
    }; N];
    let mut i = 0;
    while i < N {
        c[i].ptr = &BYTES[i];
        c[i].header.flags = if i > 127 {
            crate::FLAG_STATIC | crate::FLAG_FROZEN | crate::FLAG_BINARY
        } else {
            crate::FLAG_STATIC | crate::FLAG_FROZEN | low
        };
        let hash = pleon_abi::string_hash(&[i as u8]);
        c[i].header.class = core::ptr::without_provenance(hash as usize);
        i += 1;
    }
    Chars(c)
}

// Not allocated per call: `print n.chr` in a loop would allocate every byte.
// Not UTF-8 above 127: CRuby's `chr` there is a one-byte binary String.
#[unsafe(export_name = "pleon_rt_chars")]
pub(crate) static CHARS: Chars<256> = char_table(crate::FLAG_ASCII);

// Not CHARS for a binary String's ASCII byte: its encoding is binary.
#[unsafe(export_name = "pleon_rt_binary_chars")]
pub(crate) static BINARY_CHARS: Chars<256> = char_table(crate::FLAG_ASCII | crate::FLAG_BINARY);

const LEAD_CHUNK: usize = 32;

fn is_lead(b: &&u8) -> bool {
    **b & 0xc0 != 0x80
}

pub(crate) fn nth_lead(bytes: &[u8], mut n: usize) -> Option<usize> {
    let mut base = 0;
    for chunk in bytes.chunks_exact(LEAD_CHUNK) {
        let leads = chunk.iter().filter(is_lead).count();
        if n < leads {
            break;
        }
        n -= leads;
        base += LEAD_CHUNK;
    }
    bytes[base..]
        .iter()
        .enumerate()
        .filter(|(_, b)| is_lead(b))
        .nth(n)
        .map(|(i, _)| base + i)
}

fn nth_lead_back(bytes: &[u8], mut n: usize) -> Option<usize> {
    let mut end = bytes.len();
    for chunk in bytes.rchunks_exact(LEAD_CHUNK) {
        let leads = chunk.iter().filter(is_lead).count();
        if n < leads {
            break;
        }
        n -= leads;
        end -= LEAD_CHUNK;
    }
    bytes[..end]
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, b)| is_lead(b))
        .nth(n)
        .map(|(i, _)| i)
}

fn char_offset(index: i64, len: usize) -> Option<usize> {
    let at = if index < 0 { index + len as i64 } else { index };
    usize::try_from(at).ok()
}

/// # Safety
/// `s` must point to a live `RString`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_at(s: *const RString, index: i64) -> *const RString {
    // SAFETY: generated code passes only live strings.
    let (bytes, flags) = unsafe { (RString::bytes(s), (*s).header.flags) };
    if flags & crate::FLAG_BINARY != 0 {
        return match char_offset(index, bytes.len()).filter(|&i| i < bytes.len()) {
            Some(i) => &BINARY_CHARS.0[bytes[i] as usize],
            None => core::ptr::null(),
        };
    }
    if flags & crate::FLAG_ASCII != 0 {
        return match char_offset(index, bytes.len()).and_then(|i| bytes.get(i)) {
            Some(&b) => &CHARS.0[b as usize],
            None => core::ptr::null(),
        };
    }
    let start = if index >= 0 {
        usize::try_from(index).ok().and_then(|i| nth_lead(bytes, i))
    } else {
        usize::try_from(index.unsigned_abs() - 1)
            .ok()
            .and_then(|i| nth_lead_back(bytes, i))
    };
    let Some(start) = start else {
        return core::ptr::null();
    };
    let end = (start + 1..bytes.len())
        .find(|&i| bytes[i] & 0xc0 != 0x80)
        .unwrap_or(bytes.len());
    if end - start == 1 && bytes[start].is_ascii() {
        return &CHARS.0[bytes[start] as usize];
    }
    RString::new(&[&bytes[start..end]], &[s.cast()])
}

/// # Safety
/// `s` must point to a live `RString`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_write_str(fd: i64, s: *const RString, line: u8) {
    // SAFETY: generated code passes only live strings.
    let bytes = unsafe { RString::bytes(s) };
    if fd == 1 {
        crate::with_stdout(|out| match line {
            0 => out.write_all(bytes),
            _ => out.write_line(bytes),
        });
        return;
    }
    // Not buffered: Ruby's `$stderr` writes through.
    if line != 0 && bytes.last() != Some(&b'\n') {
        crate::write_fd_line(2, bytes);
    } else {
        crate::write_fd(2, bytes);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_clock_id(clock: i64) -> i64 {
    i64::from(match clock {
        0 => libc::CLOCK_REALTIME,
        1 => libc::CLOCK_MONOTONIC,
        _ => libc::CLOCK_PROCESS_CPUTIME_ID,
    })
}

/// # Safety
/// `site` and `frame` as for `raise_kind`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_chr_error(
    value: i64,
    site: *const Site,
    frame: *const NativeFrame,
) {
    let msg = format_args!("{value} out of char range");
    // SAFETY: the caller passes its site and frame.
    unsafe { raise_kind(site, frame, KIND_RANGE, msg) };
}

/// # Safety
/// `site` and `frame` as for `raise_kind`.
unsafe fn clock_now(
    id: i64,
    site: *const Site,
    frame: *const NativeFrame,
) -> Option<libc::timespec> {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid out-pointer.
    if unsafe { libc::clock_gettime(id as libc::clockid_t, &mut ts) } != 0 {
        let msg = format_args!("Invalid argument - clock_gettime");
        // SAFETY: the caller passes its site and frame.
        unsafe { raise_kind(site, frame, crate::exc::KIND_ARGUMENT, msg) };
        return None;
    }
    Some(ts)
}

/// # Safety
/// `site` and `frame` as for `raise_kind`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_clock_gettime(
    id: i64,
    site: *const Site,
    frame: *const NativeFrame,
) -> f64 {
    // SAFETY: the caller passes its site and frame.
    match unsafe { clock_now(id, site, frame) } {
        Some(ts) => ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9,
        None => 0.0,
    }
}

/// # Safety
/// `site` and `frame` as for `raise_kind`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_clock_gettime_int(
    id: i64,
    div: i64,
    site: *const Site,
    frame: *const NativeFrame,
) -> i64 {
    // SAFETY: the caller passes its site and frame.
    match unsafe { clock_now(id, site, frame) } {
        Some(ts) => (ts.tv_sec * 1_000_000_000 + ts.tv_nsec) / div,
        None => 0,
    }
}

// Not in `libc`: libm, which the link adds.
unsafe extern "C" {
    fn frexp(x: f64, exp: *mut libc::c_int) -> f64;
    fn pow(x: f64, y: f64) -> f64;
    fn round(x: f64) -> f64;
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_float_round(x: f64, ndigits: i64) -> f64 {
    const FLOAT_DIG: i64 = 15 + 2;
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let mut binexp = 0;
    // SAFETY: `binexp` is a valid out-pointer.
    unsafe { frexp(x, &mut binexp) };
    let binexp = i64::from(binexp);
    if ndigits
        >= FLOAT_DIG
            - if binexp > 0 {
                binexp / 4
            } else {
                binexp / 3 - 1
            }
    {
        return x;
    }
    if ndigits
        < -(if binexp > 0 {
            binexp / 3 + 1
        } else {
            binexp / 4
        })
    {
        return 0.0;
    }
    // Not CRuby's Rational path past 14 digits: 10**ndigits is inexact there.
    // SAFETY: libm functions on finite doubles.
    let s = unsafe { pow(10.0, ndigits as f64) };
    // SAFETY: as above.
    let mut f = unsafe { round(x * s) };
    if x > 0.0 {
        if (f + 0.5) / s <= x {
            f += 1.0;
        }
    } else if (f - 0.5) / s >= x {
        f -= 1.0;
    }
    f / s
}
