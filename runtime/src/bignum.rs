use alloc::alloc::Layout;
use core::cmp::Ordering;
use core::fmt::Write as _;

use dashu_int::ops::{Abs, BitTest};
use dashu_int::{IBig, Sign};

use crate::prelude::*;
use crate::{
    CLASS_INTEGER, CLASS_RANGE, ELEM_TAGGED, FIXNUM_MAX, FIXNUM_MIN, FLAG_BIG, FLAG_FROZEN, Header,
    KIND_ARGUMENT, KIND_FLOAT_DOMAIN, KIND_RANGE, KIND_ZERO_DIVISION, NativeFrame, RANGE_SIZE,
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
    word_pinned(value, &[])
}

fn word_pinned(value: IBig, pins: &[*const Header]) -> u64 {
    if let Some(w) = i64::try_from(&value).ok().and_then(tag) {
        return w;
    }
    let obj = gc::alloc(Layout::new::<RBignum>(), false, pins)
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

// Not dashu's `/` and `%`: they truncate, and Ruby floors.
fn floor_div_rem(a: &IBig, b: &IBig) -> (IBig, IBig) {
    let (mut q, mut r) = (a / b, a % b);
    if r != IBig::ZERO && (r < IBig::ZERO) != (*b < IBig::ZERO) {
        q -= IBig::ONE;
        r += b;
    }
    (q, r)
}

/// # Safety
/// `a` and `b` must be tagged Integers, and `b` not zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_div(a: u64, b: u64) -> u64 {
    word(unsafe { with(a, |a| with(b, |b| floor_div_rem(a, b).0)) })
}

/// # Safety
/// `a` and `b` must be tagged Integers, and `b` not zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_mod(a: u64, b: u64) -> u64 {
    word(unsafe { with(a, |a| with(b, |b| floor_div_rem(a, b).1)) })
}

fn even(a: &IBig) -> bool {
    a.as_sign_words().1.first().is_none_or(|w| w & 1 == 0)
}

// Not past CRuby's limit: a result over 16 GiB raises instead of allocating.
const POW_BITS_LIMIT: u128 = 1 << 34;

/// # Safety
/// `a` and `b` must be tagged Integers; `site` and `frame` as for `pleon_rt_integer_of`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_pow(
    a: u64,
    b: u64,
    site: *const Site,
    frame: *const NativeFrame,
) -> u64 {
    let raise = |kind, msg: &str| {
        unsafe { raise_kind(site, frame, kind, format_args!("{msg}")) };
        1
    };
    let (x, y) = unsafe { (with(a, IBig::clone), with(b, IBig::clone)) };
    if x == IBig::ONE || y == IBig::ZERO {
        return word(IBig::ONE);
    }
    if x == -IBig::ONE {
        return word(if even(&y) { IBig::ONE } else { -IBig::ONE });
    }
    if y < IBig::ZERO {
        if x == IBig::ZERO {
            return raise(KIND_ZERO_DIVISION, "divided by 0");
        }
        return raise(
            KIND_RANGE,
            "Integer ** a negative Integer is a Rational, which is not supported yet",
        );
    }
    if x == IBig::ZERO {
        return word(IBig::ZERO);
    }
    let Ok(e) = usize::try_from(&y) else {
        return raise(KIND_ARGUMENT, "exponent is too large");
    };
    if x.bit_len() as u128 * e as u128 > POW_BITS_LIMIT {
        return raise(KIND_ARGUMENT, "exponent is too large");
    }
    word(x.pow(e))
}

/// # Safety
/// `a` and `b` must be tagged Integers; `site` and `frame` as for `pleon_rt_integer_of`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_shift(
    a: u64,
    b: u64,
    left: i64,
    site: *const Site,
    frame: *const NativeFrame,
) -> u64 {
    let (x, y) = unsafe { (with(a, IBig::clone), with(b, IBig::clone)) };
    let left = (left != 0) == (y >= IBig::ZERO);
    let y = y.abs();
    if x == IBig::ZERO {
        return word(IBig::ZERO);
    }
    if !left {
        return match usize::try_from(&y) {
            Ok(n) => word(x >> n),
            Err(_) if x < IBig::ZERO => word(-IBig::ONE),
            Err(_) => word(IBig::ZERO),
        };
    }
    match usize::try_from(&y)
        .ok()
        .filter(|&n| (n as u128) < POW_BITS_LIMIT)
    {
        Some(n) => word(x << n),
        None => {
            unsafe { raise_kind(site, frame, KIND_RANGE, format_args!("shift width too big")) };
            1
        }
    }
}

/// # Safety
/// `a` must be a tagged Integer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_to_f(a: u64) -> f64 {
    match fixnum(a) {
        Some(n) => n as f64,
        None => unsafe { big(a) }.to_f64().value(),
    }
}

// Not through f64 arithmetic: the integral part of a finite f64 is exact as
// mantissa times a power of two.
fn trunc_of(f: f64) -> IBig {
    let bits = f.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i64;
    if exp == 0 {
        return IBig::ZERO;
    }
    let mantissa = IBig::from((bits & ((1 << 52) - 1)) | (1 << 52));
    let shift = exp - 1075;
    let mag = match shift {
        s if s >= 0 => mantissa << s as usize,
        s if s > -53 => mantissa >> (-s) as usize,
        _ => IBig::ZERO,
    };
    if bits >> 63 == 1 { -mag } else { mag }
}

/// # Safety
/// `a` must be a tagged Integer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_float_cmp_tagged(a: u64, f: f64) -> i64 {
    if let Some(n) = fixnum(a) {
        return crate::pleon_rt_int_float_cmp(n, f);
    }
    if f.is_nan() {
        return 2;
    }
    if f.is_infinite() {
        return if f > 0.0 { -1 } else { 1 };
    }
    let t = trunc_of(f);
    match unsafe { big(a) }.cmp(&t) {
        Ordering::Less => -1,
        Ordering::Greater => 1,
        Ordering::Equal => 0,
    }
}

/// # Safety
/// `site` and `frame` as for `pleon_rt_integer_of`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_float_to_int(
    f: f64,
    site: *const Site,
    frame: *const NativeFrame,
) -> u64 {
    if f.is_finite() {
        return word(trunc_of(f));
    }
    let shown = crate::format_float(f);
    let shown = String::from_utf8_lossy(shown.as_bytes());
    unsafe { raise_kind(site, frame, KIND_FLOAT_DOMAIN, format_args!("{shown}")) };
    1
}

fn from_digits(neg: bool, radix: u32, digits: &[u8]) -> IBig {
    let digits: Vec<u8> = digits.iter().copied().filter(|&b| b != b'_').collect();
    let text = core::str::from_utf8(&digits).unwrap_or("0");
    let mag = IBig::from_str_radix(text, radix).unwrap_or(IBig::ZERO);
    if neg { -mag } else { mag }
}

/// # Safety
/// `s` must be a live String of decimal digits, with an optional `-`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_from_decimal(s: *const RString) -> u64 {
    let bytes = unsafe { RString::bytes(s) };
    let (neg, digits) = match bytes.split_first() {
        Some((b'-', rest)) => (true, rest),
        _ => (false, bytes),
    };
    word(from_digits(neg, 10, digits))
}

/// # Safety
/// `s` must be a live String; `site` and `frame` as for `pleon_rt_integer_of`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_integer_of_str_tagged(
    s: *const RString,
    site: *const Site,
    frame: *const NativeFrame,
) -> u64 {
    let bytes = unsafe { RString::bytes(s) };
    match pleon_abi::kernel::parse(bytes) {
        Ok(n) => word(IBig::from(n)),
        Err(pleon_abi::kernel::Bad::Overflow) => match pleon_abi::kernel::split(bytes) {
            Ok((neg, radix, digits)) => word(from_digits(neg, radix, digits)),
            Err(_) => unreachable!("an overflowing literal has digits"),
        },
        Err(pleon_abi::kernel::Bad::Invalid) => {
            unsafe { crate::kernel::pleon_rt_integer_of_str(s, site, frame) };
            1
        }
    }
}

/// # Safety
/// `s` must be a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_to_i_tagged(s: *const RString) -> u64 {
    let bytes = unsafe { RString::bytes(s) };
    let mut at = bytes
        .iter()
        .take_while(|&&b| crate::string::is_space(b))
        .count();
    let neg = match bytes.get(at) {
        Some(b'-') => {
            at += 1;
            true
        }
        Some(b'+') => {
            at += 1;
            false
        }
        _ => false,
    };
    // Not a digit buffer and an IBig per call: most numbers fit an i64.
    let mut acc: Option<i64> = Some(0);
    let mut j = at;
    while let Some(&b) = bytes.get(j) {
        match b {
            b'0'..=b'9' => {
                let d = i64::from(b - b'0');
                acc = acc.and_then(|a| a.checked_mul(10)?.checked_add(if neg { -d } else { d }));
            }
            b'_' if j > at
                && bytes[j - 1].is_ascii_digit()
                && bytes.get(j + 1).is_some_and(u8::is_ascii_digit) => {}
            _ => break,
        }
        j += 1;
    }
    if let Some(w) = acc.and_then(tag) {
        return w;
    }
    let mut digits = Vec::new();
    while let Some(&b) = bytes.get(at) {
        match b {
            b'0'..=b'9' => digits.push(b),
            // Not two in a row, nor first: CRuby stops the number there.
            b'_' if !digits.is_empty() && bytes.get(at + 1).is_some_and(u8::is_ascii_digit) => {}
            _ => break,
        }
        at += 1;
    }
    if digits.is_empty() {
        return word(IBig::ZERO);
    }
    word(from_digits(neg, 10, &digits))
}

// Not dashu's bit ops on magnitudes: Ruby's `& | ^` act on two's complement.
fn bits(a: &IBig, b: &IBig, op: i64) -> IBig {
    match op {
        0 => a & b,
        1 => a | b,
        _ => a ^ b,
    }
}

/// # Safety
/// `a` and `b` must be tagged Integers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_bits(a: u64, b: u64, op: i64) -> u64 {
    word(unsafe { with(a, |a| with(b, |b| bits(a, b, op))) })
}

/// # Safety
/// `a` must be a tagged Integer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_low_word(a: u64) -> i64 {
    match fixnum(a) {
        Some(n) => n,
        None => {
            let (sign, words) = unsafe { big(a) }.as_sign_words();
            let low = words.first().copied().unwrap_or(0) as i64;
            if sign == Sign::Negative {
                low.wrapping_neg()
            } else {
                low
            }
        }
    }
}

/// # Safety
/// `a` must be a tagged Integer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_even(a: u64) -> bool {
    match fixnum(a) {
        Some(n) => n & 1 == 0,
        None => even(unsafe { big(a) }),
    }
}

/// # Safety
/// `s` must be a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_bytes_tagged(s: *const RString) -> *mut crate::RArray {
    unsafe {
        let len = (*s).len;
        let arr = crate::array_pinned(len as i64, i64::from(ELEM_TAGGED), &[s.cast()]);
        let slots = core::slice::from_raw_parts_mut((*arr).ptr, len);
        for (slot, &b) in slots.iter_mut().zip(RString::bytes(s)) {
            *slot = (u64::from(b) << 1) | 1;
        }
        (*arr).len = len as i64;
        arr
    }
}

// Not the generated layout's descriptor: a Range made here holds tagged
// ends, which the collector must trace.
static RANGE_SLOTS: [u32; 4] = [3, 0, 1, 2];

/// # Safety
/// `first`, `last` and `max` must be tagged Integers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_range_new_tagged(first: u64, last: u64, max: u64) -> *mut Header {
    let pins = [first, last, max].map(|w| w as usize as *const Header);
    let pins: Vec<*const Header> = pins
        .into_iter()
        .filter(|&p| crate::is_object(p as u64))
        .collect();
    let layout = Layout::from_size_align(RANGE_SIZE as usize, 8).expect("a Range layout");
    let obj = gc::alloc(layout, false, &pins).as_ptr();
    unsafe {
        obj.write(Header {
            class_id: CLASS_RANGE,
            flags: FLAG_BIG,
            class: RANGE_SLOTS.as_ptr(),
        });
        let slots = obj.add(1).cast::<u64>();
        slots.write(first);
        slots.add(1).write(last);
        slots.add(2).write(max);
    }
    obj
}

/// # Safety
/// `obj` must be a live Range.
pub unsafe fn has_tagged_ends(obj: *const Header) -> bool {
    unsafe { (*obj).flags & FLAG_BIG != 0 }
}

fn range_count(first: &IBig, max: &IBig) -> IBig {
    let n = max - first + IBig::ONE;
    if n < IBig::ZERO { IBig::ZERO } else { n }
}

/// # Safety
/// `first` and `max` must be tagged Integers; `site` and `frame` as for `pleon_rt_integer_of`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_range_to_a_tagged(
    first: u64,
    max: u64,
    site: *const Site,
    frame: *const NativeFrame,
) -> *mut crate::RArray {
    // Not through IBig for fixnum ends: every element would be a Bignum add.
    if let (Some(a), Some(b)) = (fixnum(first), fixnum(max)) {
        let len = (b - a + 1).max(0);
        let arr = crate::array_pinned(len, i64::from(ELEM_TAGGED), &[]);
        for i in 0..len {
            unsafe { *(*arr).ptr.add(i as usize) = (((a + i) << 1) as u64) | TAG_INT };
        }
        unsafe { (*arr).len = len };
        return arr;
    }
    let (x, m) = unsafe { (with(first, IBig::clone), with(max, IBig::clone)) };
    let Ok(len) = i64::try_from(&range_count(&x, &m)) else {
        let msg = format_args!("bignum too big to convert into 'long'");
        unsafe { raise_kind(site, frame, KIND_RANGE, msg) };
        return core::ptr::null_mut();
    };
    let arr = crate::array_pinned(len, i64::from(ELEM_TAGGED), &[]);
    let mut at = x;
    for i in 0..len as usize {
        let w = word_pinned(at.clone(), &[arr.cast()]);
        unsafe {
            *(*arr).ptr.add(i) = w;
            (*arr).len = i as i64 + 1;
        }
        at += IBig::ONE;
    }
    arr
}

/// # Safety
/// `first` and `max` must be tagged Integers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_range_sum_tagged(first: u64, max: u64) -> u64 {
    if let (Some(a), Some(b)) = (fixnum(first), fixnum(max)) {
        let n = (i128::from(b) - i128::from(a) + 1).max(0);
        return word(IBig::from((i128::from(a) + i128::from(b)) * n / 2));
    }
    let (x, m) = unsafe { (with(first, IBig::clone), with(max, IBig::clone)) };
    let n = range_count(&x, &m);
    word((x + m) * n / IBig::from(2))
}
