use alloc::alloc::Layout;
use core::cmp::Ordering;
use core::fmt::Write as _;

use dashu_int::ops::{Abs, BitTest, DivRem};
use dashu_int::{IBig, Sign};

use crate::prelude::*;
use crate::{
    BIT_AND, BIT_OR, CLASS_FLOAT, CLASS_INTEGER, ELEM_TAGGED, FIXNUM_MAX, FIXNUM_MIN, FLAG_BIG,
    FLAG_FROZEN, FLONUM_MASK, Header, KIND_ARGUMENT, KIND_FLOAT_DOMAIN, KIND_RANGE,
    KIND_ZERO_DIVISION, NativeFrame, RFloat, RString, Site, StrBuf, StringObj, TAG_FLONUM, TAG_INT,
    from_flonum, gc, raise_kind, with_stdout,
};

#[repr(C)]
pub struct RBignum {
    header: Header,
    value: IBig,
}

// Not thread-local: generated code reads and writes it with plain accesses.
#[allow(non_upper_case_globals)]
#[unsafe(no_mangle)]
pub static pleon_rt_slow_ran: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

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

unsafe fn big<'a>(word: u64) -> &'a IBig {
    unsafe { &(*(word as usize as *const RBignum)).value }
}

pub fn is_big(obj: *const Header) -> bool {
    unsafe { (*obj).class_id == CLASS_INTEGER && (*obj).flags & FLAG_BIG != 0 }
}

// Not two cases per op: a fixnum operand becomes an inline IBig, which
// allocates nothing below 128 bits.
unsafe fn with<R>(word: u64, f: impl FnOnce(&IBig) -> R) -> R {
    match fixnum(word) {
        Some(n) => f(&IBig::from(n)),
        None => f(unsafe { big(word) }),
    }
}

pub(crate) unsafe fn ibig_of(word: u64) -> IBig {
    unsafe { with(word, IBig::clone) }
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

pub unsafe fn drop_big(obj: *mut Header) {
    unsafe { core::ptr::drop_in_place(&raw mut (*obj.cast::<RBignum>()).value) };
}

pub unsafe fn owned_bytes(obj: *const Header) -> usize {
    let (_, words) = unsafe { (*obj.cast::<RBignum>()).value.as_sign_words() };
    // Not capacity: dashu does not expose it, so len approximates.
    // Not counted below three words: those are inline.
    if words.len() > 2 { words.len() * 8 } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_int_from_i64(n: i64) -> u64 {
    word(IBig::from(n))
}

// Not CRuby's counter for objects: the collector never moves an object, so
// its address names it while it lives. Integers and the special constants
// get CRuby's ids, which no aligned address takes.
#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_object_id(v: u64) -> u64 {
    let id = match v {
        crate::TAG_NIL => 4,
        crate::TAG_FALSE => 0,
        crate::TAG_TRUE => 20,
        v => return tag(v as i64).unwrap_or_else(|| word(IBig::from(v as i64))),
    };
    tag(id).expect("a small id")
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_add(a: u64, b: u64) -> u64 {
    word(unsafe { with(a, |a| with(b, |b| a + b)) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_sub(a: u64, b: u64) -> u64 {
    word(unsafe { with(a, |a| with(b, |b| a - b)) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_mul(a: u64, b: u64) -> u64 {
    word(unsafe { with(a, |a| with(b, |b| a * b)) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_neg(a: u64) -> u64 {
    word(unsafe { with(a, |a| -a) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_abs(a: u64) -> u64 {
    if fixnum(a).is_none() && unsafe { big(a) }.as_sign_words().0 == Sign::Positive {
        return a;
    }
    word(unsafe { with(a, |a| a.clone().abs()) })
}

#[inline]
pub(crate) unsafe fn int_ordering(a: u64, b: u64) -> Ordering {
    match (fixnum(a), fixnum(b)) {
        (Some(x), Some(y)) => x.cmp(&y),
        _ => unsafe { with(a, |a| with(b, |b| a.cmp(b))) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_cmp(a: u64, b: u64) -> i64 {
    match unsafe { int_ordering(a, b) } {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_eq(a: u64, b: u64) -> bool {
    a == b || fixnum(a).is_none() && fixnum(b).is_none() && unsafe { big(a) == big(b) }
}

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

pub unsafe fn write_decimal(out: &mut Vec<u8>, a: u64) {
    unsafe { write_decimal_to(&mut Bytes(out), a) };
}

pub unsafe fn write_decimal_to(out: &mut impl core::fmt::Write, a: u64) {
    let _ = match fixnum(a) {
        Some(n) => out.write_str(itoa::Buffer::new().format(n)),
        None => write!(out, "{}", unsafe { big(a) }),
    };
}

struct Bytes<'a>(&'a mut Vec<u8>);

impl core::fmt::Write for Bytes<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_to_s_tagged(a: u64) -> *mut RString {
    if let Some(n) = fixnum(a) {
        return crate::pleon_rt_int_to_s(n);
    }
    // Not exact: 20 digits per 64-bit word is an upper bound that avoids regrowing.
    let words = unsafe { big(a) }.as_sign_words().1.len();
    let mut out = Vec::with_capacity(words * 20);
    unsafe { write_decimal(&mut out, a) };
    RString::new(&[&out], &[])
}

/// # Safety
/// `a` is a tagged Integer; `site` and `frame` as for `raise_kind`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_to_s_radix(
    a: u64,
    base: i64,
    site: *const Site,
    frame: *const NativeFrame,
) -> *mut RString {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if !(2..=36).contains(&base) {
        unsafe {
            raise_kind(
                site,
                frame,
                KIND_ARGUMENT,
                format_args!("invalid radix {base}"),
            )
        };
        return RString::new(&[], &[]);
    }
    let Some(n) = fixnum(a) else {
        let mut text = String::new();
        let _ = write!(text, "{}", unsafe { big(a) }.in_radix(base as u8));
        return RString::new(&[text.as_bytes()], &[]);
    };
    // Not a division per bit: one pass over the digits, 63 at most in base 2.
    let mut buf = [0u8; 65];
    let mut at = buf.len();
    let mut m = n.unsigned_abs();
    loop {
        at -= 1;
        buf[at] = DIGITS[(m % base as u64) as usize];
        m /= base as u64;
        if m == 0 {
            break;
        }
    }
    if n < 0 {
        at -= 1;
        buf[at] = b'-';
    }
    RString::new(&[&buf[at..]], &[])
}

// Not `int_float_cmp` alone: either side may be either class, and 2 means NaN.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_num_cmp(a: u64, b: u64) -> i64 {
    match (unsafe { float_of(a) }, unsafe { float_of(b) }) {
        (None, None) => unsafe { pleon_rt_int_cmp(a, b) },
        (Some(x), Some(y)) => x.partial_cmp(&y).map_or(2, |o| o as i64),
        (None, Some(y)) => unsafe { pleon_rt_int_float_cmp_tagged(a, y) },
        (Some(x), None) => match unsafe { pleon_rt_int_float_cmp_tagged(b, x) } {
            2 => 2,
            c => -c,
        },
    }
}

unsafe fn float_of(word: u64) -> Option<f64> {
    if word & FLONUM_MASK == TAG_FLONUM {
        return Some(from_flonum(word));
    }
    if word & TAG_INT != 0 {
        return None;
    }
    let obj = word as usize as *const Header;
    unsafe { ((*obj).class_id == CLASS_FLOAT).then(|| (*obj.cast::<RFloat>()).value) }
}

/// # Safety
/// `x` and `y` are tagged Integers or Floats; `site` and `frame` as for `raise_kind`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_cmp_fail(
    x: u64,
    y: u64,
    site: *const Site,
    frame: *const NativeFrame,
) {
    let class = match unsafe { float_of(x) } {
        Some(_) => "Float",
        None => "Integer",
    };
    // Not inspected for a Bignum: CRuby names the class of anything not immediate.
    let mut shown = String::new();
    match unsafe { float_of(y) } {
        Some(f) => shown.push_str(&String::from_utf8_lossy(crate::format_float(f).as_bytes())),
        None if fixnum(y).is_some() => {
            let mut digits = Vec::new();
            unsafe { write_decimal(&mut digits, y) };
            shown.push_str(&String::from_utf8_lossy(&digits));
        }
        None => shown.push_str("Integer"),
    }
    let msg = format_args!("comparison of {class} with {shown} failed");
    unsafe { raise_kind(site, frame, KIND_ARGUMENT, msg) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_puts_int_tagged(a: u64) {
    if let Some(n) = fixnum(a) {
        return crate::pleon_rt_puts_i64(n);
    }
    with_stdout(|o| {
        unsafe { write_decimal_to(o, a) };
        o.write_all(b"\n");
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_print_int_tagged(a: u64) {
    if let Some(n) = fixnum(a) {
        return crate::kernel::pleon_rt_print_i64(n);
    }
    with_stdout(|o| unsafe { write_decimal_to(o, a) });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_strbuf_push_int_tagged(buf: *mut StrBuf, a: u64) {
    unsafe { write_decimal(&mut (*buf).0, a) };
}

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
    let (mut q, mut r) = a.div_rem(b);
    if r != IBig::ZERO && (r < IBig::ZERO) != (*b < IBig::ZERO) {
        q -= IBig::ONE;
        r += b;
    }
    (q, r)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_div(a: u64, b: u64) -> u64 {
    word(unsafe { with(a, |a| with(b, |b| floor_div_rem(a, b).0)) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_mod(a: u64, b: u64) -> u64 {
    word(unsafe { with(a, |a| with(b, |b| floor_div_rem(a, b).1)) })
}

fn even(a: &IBig) -> bool {
    a.as_sign_words().1.first().is_none_or(|w| w & 1 == 0)
}

// Not unbounded: a result over 2^34 bits (2 GiB) raises instead of allocating.
const POW_BITS_LIMIT: u128 = 1 << 34;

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
    unsafe { with(a, |x| with(b, |y| pow(x, y, &raise))) }
}

fn pow(x: &IBig, y: &IBig, raise: &impl Fn(usize, &str) -> u64) -> u64 {
    if *x == IBig::ONE || *y == IBig::ZERO {
        return word(IBig::ONE);
    }
    if *x == -IBig::ONE {
        return word(if even(y) { IBig::ONE } else { -IBig::ONE });
    }
    if *y < IBig::ZERO {
        if *x == IBig::ZERO {
            return raise(KIND_ZERO_DIVISION, "divided by 0");
        }
        return raise(
            KIND_RANGE,
            "Integer ** a negative Integer is a Rational, which is not supported yet",
        );
    }
    if *x == IBig::ZERO {
        return word(IBig::ZERO);
    }
    let Ok(e) = usize::try_from(y) else {
        return raise(KIND_ARGUMENT, "exponent is too large");
    };
    if x.bit_len() as u128 * e as u128 > POW_BITS_LIMIT {
        return raise(KIND_ARGUMENT, "exponent is too large");
    }
    word(x.pow(e))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_shift(
    a: u64,
    b: u64,
    left: i64,
    site: *const Site,
    frame: *const NativeFrame,
) -> u64 {
    let raise = || {
        unsafe { raise_kind(site, frame, KIND_RANGE, format_args!("shift width too big")) };
        1
    };
    unsafe { with(a, |x| with(b, |y| shift(x, y, left != 0, raise))) }
}

fn shift(x: &IBig, y: &IBig, left: bool, raise: impl FnOnce() -> u64) -> u64 {
    let left = left == (*y >= IBig::ZERO);
    let y = y.clone().abs();
    if *x == IBig::ZERO {
        return word(IBig::ZERO);
    }
    if !left {
        return match usize::try_from(&y) {
            Ok(n) => word(x >> n),
            Err(_) if *x < IBig::ZERO => word(-IBig::ONE),
            Err(_) => word(IBig::ZERO),
        };
    }
    match usize::try_from(&y)
        .ok()
        .filter(|&n| (n as u128) < POW_BITS_LIMIT)
    {
        Some(n) => word(x << n),
        None => raise(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_to_f(a: u64) -> f64 {
    match fixnum(a) {
        Some(n) => n as f64,
        None => unsafe { big(a) }.to_f64().value(),
    }
}

// Not through f64 arithmetic: the integral part of a finite f64 is exact as
// mantissa times a power of two.
pub(crate) fn trunc_of(f: f64) -> IBig {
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

pub(crate) fn from_digits(neg: bool, radix: u32, digits: &[u8]) -> IBig {
    let clean: Vec<u8>;
    let digits = if digits.contains(&b'_') {
        clean = digits.iter().copied().filter(|&b| b != b'_').collect();
        &clean[..]
    } else {
        digits
    };
    let text = core::str::from_utf8(digits).unwrap_or("0");
    let mag = IBig::from_str_radix(text, radix).unwrap_or(IBig::ZERO);
    if neg { -mag } else { mag }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_from_decimal(s: *const RString) -> u64 {
    let bytes = unsafe { RString::bytes(s) };
    let (neg, digits) = match bytes.split_first() {
        Some((b'-', rest)) => (true, rest),
        _ => (false, bytes),
    };
    word(from_digits(neg, 10, digits))
}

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
            crate::kernel::invalid_error(bytes, site, frame);
            1
        }
    }
}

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
    let start = at;
    // Not a digit buffer and an IBig per call: most numbers fit an i64.
    let mut small: Option<i64> = Some(0);
    while let Some(&b) = bytes.get(at) {
        match b {
            b'0'..=b'9' => {
                let d = i64::from(b - b'0');
                small = small.and_then(|a| a.checked_mul(10)?.checked_sub(d));
            }
            // Not two in a row, nor first: CRuby stops the number there.
            b'_' if at > start && bytes.get(at + 1).is_some_and(u8::is_ascii_digit) => {}
            _ => break,
        }
        at += 1;
    }
    let small = if neg {
        small
    } else {
        small.and_then(i64::checked_neg)
    };
    if let Some(w) = small.and_then(tag) {
        return w;
    }
    word(from_digits(neg, 10, &bytes[start..at]))
}

fn bits(a: &IBig, b: &IBig, op: i64) -> IBig {
    match op {
        BIT_AND => a & b,
        BIT_OR => a | b,
        _ => a ^ b,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_bits(a: u64, b: u64, op: i64) -> u64 {
    word(unsafe { with(a, |a| with(b, |b| bits(a, b, op))) })
}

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

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_int_even(a: u64) -> bool {
    match fixnum(a) {
        Some(n) => n & 1 == 0,
        None => even(unsafe { big(a) }),
    }
}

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

fn range_count(first: &IBig, max: &IBig) -> IBig {
    let n = max - first + IBig::ONE;
    if n < IBig::ZERO { IBig::ZERO } else { n }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_range_to_a_tagged(
    first: u64,
    max: u64,
    site: *const Site,
    frame: *const NativeFrame,
) -> *mut crate::RArray {
    if let (Some(x), Some(m)) = (fixnum(first), fixnum(max)) {
        let len = (m - x + 1).max(0);
        let arr = crate::array_pinned(len, i64::from(ELEM_TAGGED), &[]);
        for i in 0..len {
            unsafe {
                *(*arr).ptr.add(i as usize) = (((x + i) << 1) | 1) as u64;
            }
        }
        unsafe { (*arr).len = len };
        return arr;
    }
    let x = unsafe { with(first, IBig::clone) };
    let Ok(len) = i64::try_from(&unsafe { with(max, |m| range_count(&x, m)) }) else {
        let msg = format_args!("bignum too big to convert into 'long'");
        unsafe { raise_kind(site, frame, KIND_RANGE, msg) };
        return crate::array_pinned(0, i64::from(ELEM_TAGGED), &[]);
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

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_range_sum_tagged(first: u64, max: u64) -> u64 {
    if let (Some(x), Some(m)) = (fixnum(first), fixnum(max)) {
        let n = i128::from((m - x + 1).max(0));
        let sum = (i128::from(x) + i128::from(m)) * n / 2;
        return match i64::try_from(sum).ok().and_then(tag) {
            Some(w) => w,
            None => word(IBig::from(sum)),
        };
    }
    let (x, m) = unsafe { (with(first, IBig::clone), with(max, IBig::clone)) };
    let n = range_count(&x, &m);
    word(((x + m) * n) >> 1)
}

/// # Safety
/// `value` must be a tagged value of a live member; `site` and `frame` as
/// for `crate::raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_to_i_tagged(
    value: u64,
    site: *const Site,
    frame: *const NativeFrame,
) -> u64 {
    use crate::exc::KIND_NO_METHOD;
    use crate::{CLASS_ARRAY, CLASS_FLOAT, CLASS_STRING, CLASS_SYMBOL, FLONUM_MASK};
    use crate::{RFloat, TAG_FLONUM};
    let float = |f: f64| unsafe { pleon_rt_float_to_int(f, site, frame) };
    let receiver = match value {
        crate::TAG_NIL => return 1,
        crate::TAG_TRUE => "true",
        crate::TAG_FALSE => "false",
        v if v & TAG_INT != 0 => return v,
        v if v & FLONUM_MASK == TAG_FLONUM => return float(crate::from_flonum(v)),
        v => {
            let obj = v as usize as *const Header;
            // SAFETY: any other word is a live object of a member.
            match unsafe { (*obj).class_id } {
                CLASS_INTEGER => return v,
                CLASS_FLOAT => return float(unsafe { (*obj.cast::<RFloat>()).value }),
                CLASS_STRING => return unsafe { pleon_rt_str_to_i_tagged(obj.cast()) },
                CLASS_SYMBOL => "an instance of Symbol",
                CLASS_ARRAY => "an instance of Array",
                c => unreachable!("class {c} is not a member of a `to_i` union"),
            }
        }
    };
    // SAFETY: the caller passes its site and frame.
    unsafe {
        raise_kind(
            site,
            frame,
            KIND_NO_METHOD,
            format_args!("undefined method 'to_i' for {receiver}"),
        )
    };
    1
}
