use alloc::alloc::Layout;
use core::cmp::Ordering;
use core::fmt::Write as _;

use dashu_int::ops::Abs;
use dashu_int::{IBig, Sign};

use crate::prelude::*;
use crate::{
    CLASS_INTEGER, FIXNUM_MAX, FIXNUM_MIN, FLAG_BIG, FLAG_FROZEN, Header, KIND_RANGE, NativeFrame,
    RString, Site, StrBuf, StringObj, TAG_INT, gc, raise_kind, with_stdout,
};

#[repr(C)]
pub struct RBignum {
    header: Header,
    value: IBig,
}

#[inline]
fn fixnum(word: u64) -> Option<i64> {
    (word & TAG_INT != 0).then_some(word as i64 >> 1)
}

#[inline]
fn tag(n: i64) -> Option<u64> {
    (FIXNUM_MIN..=FIXNUM_MAX)
        .contains(&n)
        .then_some(((n << 1) | 1) as u64)
}

// SAFETY: `word` must be a tagged fixnum or a live Bignum.
unsafe fn big<'a>(word: u64) -> &'a IBig {
    unsafe { &(*(word as usize as *const RBignum)).value }
}

pub fn is_big(obj: *const Header) -> bool {
    // SAFETY: the caller passes a live object.
    unsafe { (*obj).class_id == CLASS_INTEGER && (*obj).flags & FLAG_BIG != 0 }
}

// Not two cases per op: a fixnum operand becomes an inline IBig, which
// allocates nothing below 128 bits.
// SAFETY: `word` must be a tagged fixnum or a live Bignum.
unsafe fn with<R>(word: u64, f: impl FnOnce(&IBig) -> R) -> R {
    match fixnum(word) {
        Some(n) => f(&IBig::from(n)),
        None => f(unsafe { big(word) }),
    }
}

// Not left as a Bignum when it fits: CRuby normalizes, and `==`, Hash keys
// and the inline fast paths rely on a fixnum being one word.
pub fn word(value: IBig) -> u64 {
    if let Some(w) = i64::try_from(&value).ok().and_then(tag) {
        return w;
    }
    let obj = gc::alloc(Layout::new::<RBignum>(), false, &[])
        .as_ptr()
        .cast::<RBignum>();
    // SAFETY: `obj` is a fresh allocation sized for an `RBignum`.
    unsafe {
        obj.write(RBignum {
            header: Header {
                class_id: CLASS_INTEGER,
                flags: FLAG_BIG | FLAG_FROZEN,
                class: core::ptr::null(),
            },
            value,
        });
    }
    obj as usize as u64
}

/// # Safety
/// `obj` must be a Bignum the collector no longer reaches.
pub unsafe fn drop_big(obj: *mut Header) {
    unsafe { core::ptr::drop_in_place(&raw mut (*obj.cast::<RBignum>()).value) };
}

/// # Safety
/// `obj` must be a live Bignum.
pub unsafe fn owned_bytes(obj: *const Header) -> usize {
    let (_, words) = unsafe { (*obj.cast::<RBignum>()).value.as_sign_words() };
    // Not counted below three words: those are inline.
    if words.len() > 2 { words.len() * 8 } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_int_from_i64(n: i64) -> u64 {
    word(IBig::from(n))
}

/// # Safety
/// `a` and `b` must be tagged Integers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_add(a: u64, b: u64) -> u64 {
    word(unsafe { with(a, |a| with(b, |b| a + b)) })
}

/// # Safety
/// `a` and `b` must be tagged Integers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_sub(a: u64, b: u64) -> u64 {
    word(unsafe { with(a, |a| with(b, |b| a - b)) })
}

/// # Safety
/// `a` and `b` must be tagged Integers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_mul(a: u64, b: u64) -> u64 {
    word(unsafe { with(a, |a| with(b, |b| a * b)) })
}

/// # Safety
/// `a` must be a tagged Integer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_neg(a: u64) -> u64 {
    word(unsafe { with(a, |a| -a) })
}

/// # Safety
/// `a` must be a tagged Integer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_abs(a: u64) -> u64 {
    if fixnum(a).is_none() && unsafe { big(a) }.as_sign_words().0 == Sign::Positive {
        return a;
    }
    word(unsafe { with(a, |a| a.clone().abs()) })
}

/// # Safety
/// `a` and `b` must be tagged Integers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_cmp(a: u64, b: u64) -> i64 {
    match unsafe { with(a, |a| with(b, |b| a.cmp(b))) } {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

/// # Safety
/// `a` and `b` must be tagged Integers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_eq(a: u64, b: u64) -> bool {
    a == b || fixnum(a).is_none() && fixnum(b).is_none() && unsafe { big(a) == big(b) }
}

/// # Safety
/// `a` must be a tagged Integer; `site` and `frame` as for `pleon_rt_integer_of`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_to_long(
    a: u64,
    site: *const Site,
    frame: *const NativeFrame,
) -> i64 {
    if let Some(n) = fixnum(a) {
        return n;
    }
    match i64::try_from(unsafe { big(a) }) {
        Ok(n) => n,
        Err(_) => {
            let msg = format_args!("bignum too big to convert into 'long'");
            unsafe { raise_kind(site, frame, KIND_RANGE, msg) };
            0
        }
    }
}

/// # Safety
/// `a` must be a tagged Integer.
pub unsafe fn write_decimal(out: &mut Vec<u8>, a: u64) {
    match fixnum(a) {
        Some(n) => out.extend_from_slice(itoa::Buffer::new().format(n).as_bytes()),
        None => {
            let _ = write!(Bytes(out), "{}", unsafe { big(a) });
        }
    }
}

struct Bytes<'a>(&'a mut Vec<u8>);

impl core::fmt::Write for Bytes<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

/// # Safety
/// `a` must be a tagged Integer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_to_s_tagged(a: u64) -> *mut RString {
    if let Some(n) = fixnum(a) {
        return crate::pleon_rt_int_to_s(n);
    }
    let mut out = Vec::new();
    unsafe { write_decimal(&mut out, a) };
    RString::new(&[&out], &[])
}

/// # Safety
/// `a` must be a tagged Integer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_puts_int_tagged(a: u64) {
    if let Some(n) = fixnum(a) {
        return crate::pleon_rt_puts_i64(n);
    }
    let mut out = Vec::new();
    unsafe { write_decimal(&mut out, a) };
    out.push(b'\n');
    with_stdout(|o| o.write_all(&out));
}

/// # Safety
/// `a` must be a tagged Integer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_print_int_tagged(a: u64) {
    if let Some(n) = fixnum(a) {
        return crate::kernel::pleon_rt_print_i64(n);
    }
    let mut out = Vec::new();
    unsafe { write_decimal(&mut out, a) };
    with_stdout(|o| o.write_all(&out));
}

/// # Safety
/// `buf` must be a live builder and `a` a tagged Integer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_strbuf_push_int_tagged(buf: *mut StrBuf, a: u64) {
    unsafe { write_decimal(&mut (*buf).0, a) };
}

/// # Safety
/// `a` must be a tagged Integer.
pub unsafe fn hash(a: u64, mix: impl Fn(u64) -> u64) -> u64 {
    if fixnum(a).is_some() {
        return mix(a);
    }
    let (sign, words) = unsafe { big(a) }.as_sign_words();
    let seed = mix(sign as u64 ^ words.len() as u64);
    words.iter().fold(seed, |h, &w| mix(h ^ w))
}
