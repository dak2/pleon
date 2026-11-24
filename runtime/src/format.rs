use core::fmt::Write as _;

use dashu_int::IBig;
use smallvec::{SmallVec, smallvec};

use crate::exc::{KIND_ARGUMENT, KIND_FLOAT_DOMAIN, KIND_RANGE, KIND_TYPE, raise_kind};
use crate::prelude::*;
use crate::{
    CLASS_ARRAY, CLASS_FLOAT, CLASS_INTEGER, CLASS_STRING, CLASS_SYMBOL, CLASS_TUPLE, ELEM_BOOL,
    ELEM_FLOAT, ELEM_INT, ELEM_SHIFT, ELEM_TAGGED, FLAG_BINARY, FLONUM_MASK, Header, NativeFrame,
    RArray, RFloat, RString, Site, StringObj, TAG_FALSE, TAG_FLONUM, TAG_INT, TAG_NIL, TAG_TRUE,
    from_flonum,
};

#[derive(Clone, Copy)]
enum Arg {
    Nil,
    Bool(bool),
    Int(u64),
    Raw(i64),
    Float(f64),
    Obj(*const Header),
}

unsafe fn of_tagged(value: u64) -> Arg {
    match value {
        TAG_NIL => Arg::Nil,
        TAG_FALSE => Arg::Bool(false),
        TAG_TRUE => Arg::Bool(true),
        v if v & TAG_INT != 0 => Arg::Int(v),
        v if v & FLONUM_MASK == TAG_FLONUM => Arg::Float(from_flonum(v)),
        v => {
            let obj = v as usize as *const Header;
            match unsafe { (*obj).class_id } {
                CLASS_INTEGER => Arg::Int(v),
                CLASS_FLOAT => Arg::Float(unsafe { (*obj.cast::<RFloat>()).value }),
                _ => Arg::Obj(obj),
            }
        }
    }
}

unsafe fn of_word(word: u64, elem: u32) -> Arg {
    if pleon_abi::hole_word(elem) == Some(word) {
        return Arg::Nil;
    }
    match elem {
        ELEM_INT => Arg::Raw(word as i64),
        ELEM_BOOL => Arg::Bool(word as u8 != 0),
        ELEM_FLOAT => Arg::Float(f64::from_bits(word)),
        ELEM_TAGGED => unsafe { of_tagged(word) },
        _ => unsafe { of_tagged(word) },
    }
}

unsafe fn args_of(value: u64) -> SmallVec<[Arg; 4]> {
    unsafe {
        match of_tagged(value) {
            Arg::Obj(obj) if (*obj).class_id == CLASS_ARRAY => {
                let arr = obj.cast::<RArray>();
                let elem = ((*arr).header.flags >> ELEM_SHIFT) & 0xff;
                let slots = core::slice::from_raw_parts((*arr).ptr, (*arr).len as usize);
                slots.iter().map(|&w| of_word(w, elem)).collect()
            }
            Arg::Obj(obj) if (*obj).class_id == CLASS_TUPLE => {
                let kinds = crate::hash::tuple_kinds(obj);
                let slots = obj.add(1).cast::<u64>();
                (kinds.iter().enumerate())
                    .map(|(i, &k)| of_word(*slots.add(i), k))
                    .collect()
            }
            a => smallvec![a],
        }
    }
}

struct Out<'a> {
    site: *const Site,
    frame: *const NativeFrame,
    binary: bool,
    buf: &'a mut Vec<u8>,
}

impl Out<'_> {
    // Not a Result: the raise has happened, and the caller only stops.
    fn raise<T>(&self, kind: usize, msg: core::fmt::Arguments<'_>) -> Option<T> {
        unsafe { raise_kind(self.site, self.frame, kind, msg) };
        None
    }

    fn limit(&self, n: usize, what: &str) -> Option<usize> {
        match n > i32::MAX as usize {
            true => self.raise(KIND_ARGUMENT, format_args!("{what} too big"))?,
            false => Some(n),
        }
    }

    fn c_int(&self, n: &IBig) -> Option<i32> {
        if let Ok(v) = i32::try_from(n) {
            return Some(v);
        }
        match i64::try_from(n) {
            Ok(v) => self.raise(
                KIND_RANGE,
                format_args!("integer {v} too big to convert to 'int'"),
            )?,
            Err(_) => self.raise(
                KIND_RANGE,
                format_args!("bignum too big to convert into 'long'"),
            )?,
        }
    }

    fn width_of(&self, bytes: &[u8]) -> usize {
        match self.binary {
            true => bytes.len(),
            false => bytes.iter().filter(|&&b| b & 0xc0 != 0x80).count(),
        }
    }

    fn pad(&mut self, body: &[u8], spec: &Spec) {
        let fill = spec.width.saturating_sub(self.width_of(body));
        if !spec.minus {
            self.buf.resize(self.buf.len() + fill, b' ');
        }
        self.buf.extend_from_slice(body);
        if spec.minus {
            self.buf.resize(self.buf.len() + fill, b' ');
        }
    }

    unsafe fn class_of(&self, a: Arg) -> &'static str {
        match a {
            Arg::Nil => "nil",
            Arg::Bool(true) => "true",
            Arg::Bool(false) => "false",
            Arg::Int(_) | Arg::Raw(_) => "Integer",
            Arg::Float(_) => "Float",
            Arg::Obj(obj) => match unsafe { (*obj).class_id } {
                CLASS_STRING => "String",
                CLASS_SYMBOL => "Symbol",
                _ => "Array",
            },
        }
    }

    unsafe fn num(&self, a: Arg) -> Option<Num> {
        match a {
            Arg::Raw(n) => Some(Num::Small(n)),
            Arg::Int(w) if w & TAG_INT != 0 => Some(Num::Small(w as i64 >> 1)),
            a => {
                let n = unsafe { self.int(a)? };
                Some(i64::try_from(&n).map_or(Num::Big(n), Num::Small))
            }
        }
    }

    unsafe fn int(&self, a: Arg) -> Option<IBig> {
        match a {
            Arg::Int(w) => Some(unsafe { crate::bignum::ibig_of(w) }),
            Arg::Raw(n) => Some(IBig::from(n)),
            Arg::Float(f) if f.is_finite() => Some(crate::bignum::trunc_of(f)),
            Arg::Float(f) => {
                let shown = crate::format_float(f);
                let shown = String::from_utf8_lossy(shown.as_bytes());
                self.raise(KIND_FLOAT_DOMAIN, format_args!("{shown}"))?
            }
            Arg::Obj(obj) if unsafe { (*obj).class_id } == CLASS_STRING => {
                // Not pleon_rt_integer_of_str_tagged: a Bignum allocated here could
                // collect the format string and the arguments.
                let bytes = unsafe { RString::bytes(obj.cast()) };
                match pleon_abi::kernel::parse(bytes) {
                    Ok(n) => Some(IBig::from(n)),
                    Err(pleon_abi::kernel::Bad::Overflow) => {
                        match pleon_abi::kernel::split(bytes) {
                            Ok((neg, radix, digits)) => {
                                Some(crate::bignum::from_digits(neg, radix, digits))
                            }
                            Err(_) => unreachable!("an overflowing literal has digits"),
                        }
                    }
                    Err(pleon_abi::kernel::Bad::Invalid) => {
                        crate::kernel::invalid_error(bytes, self.site, self.frame);
                        None
                    }
                }
            }
            a => {
                let name = unsafe { self.class_of(a) };
                self.raise(KIND_TYPE, format_args!("can't convert {name} into Integer"))?
            }
        }
    }

    unsafe fn float(&self, a: Arg) -> Option<f64> {
        match a {
            Arg::Float(f) => Some(f),
            Arg::Raw(n) => Some(n as f64),
            Arg::Int(w) => Some(unsafe { crate::bignum::ibig_of(w) }.to_f64().value()),
            Arg::Obj(obj) if unsafe { (*obj).class_id } == CLASS_STRING => {
                let bytes = unsafe { RString::bytes(obj.cast()) };
                match parse_float(bytes) {
                    Some(f) => Some(f),
                    None => {
                        let mut shown = Vec::new();
                        crate::inspect::string(&mut shown, bytes);
                        let shown = String::from_utf8_lossy(&shown);
                        let msg = format_args!("invalid value for Float(): {shown}");
                        self.raise(KIND_ARGUMENT, msg)?
                    }
                }
            }
            a => {
                let name = unsafe { self.class_of(a) };
                self.raise(KIND_TYPE, format_args!("can't convert {name} into Float"))?
            }
        }
    }
}

// Not Rust's parser alone: it takes "inf", "nan" and a bare "1.", which Float() rejects.
fn parse_float(bytes: &[u8]) -> Option<f64> {
    let t = bytes.trim_ascii();
    let ok = t.iter().all(|b| b"0123456789+-.eE_".contains(b))
        && t.iter().any(u8::is_ascii_digit)
        && !t.ends_with(b".")
        && !t.starts_with(b".");
    if !ok {
        return None;
    }
    let clean: Vec<u8> = t.iter().copied().filter(|&b| b != b'_').collect();
    core::str::from_utf8(&clean).ok()?.parse().ok()
}

enum Num {
    Small(i64),
    Big(IBig),
}

#[derive(Default)]
struct Spec {
    minus: bool,
    plus: bool,
    space: bool,
    zero: bool,
    sharp: bool,
    width: usize,
    prec: Option<usize>,
}

/// # Safety
/// `fmt` must be a live String and `value` a tagged value of a live member.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_format(
    fmt: *const RString,
    value: u64,
    site: *const Site,
    frame: *const NativeFrame,
) -> *const RString {
    let mut buf = Vec::new();
    let flags = unsafe { (*fmt).header.flags };
    let mut out = Out {
        site,
        frame,
        binary: flags & FLAG_BINARY != 0,
        buf: &mut buf,
    };
    let args = unsafe { args_of(value) };
    let bytes = unsafe { RString::bytes(fmt) };
    let _ = unsafe { format(&mut out, bytes, &args) };
    crate::string::new_as(&[&buf], &[], flags & FLAG_BINARY)
}

/// Not a heap tuple: a literal `[a, b]` passes its elements as words.
/// # Safety
/// `fmt` must be a live String, `n` at most 4, and each of the first `n`
/// words a tagged value of a live member.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_format_n(
    fmt: *const RString,
    n: u64,
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    site: *const Site,
    frame: *const NativeFrame,
) -> *const RString {
    let mut buf = Vec::new();
    let flags = unsafe { (*fmt).header.flags };
    let mut out = Out {
        site,
        frame,
        binary: flags & FLAG_BINARY != 0,
        buf: &mut buf,
    };
    let words = [a0, a1, a2, a3];
    let mut args = [Arg::Nil; 4];
    for (a, &w) in args.iter_mut().zip(&words[..n as usize]) {
        *a = unsafe { of_tagged(w) };
    }
    let bytes = unsafe { RString::bytes(fmt) };
    let _ = unsafe { format(&mut out, bytes, &args[..n as usize]) };
    crate::string::new_as(&[&buf], &[], flags & FLAG_BINARY)
}

unsafe fn format(out: &mut Out<'_>, fmt: &[u8], args: &[Arg]) -> Option<()> {
    let mut next = 0;
    let mut take = |out: &Out<'_>| -> Option<Arg> {
        let a = args.get(next).copied();
        next += 1;
        match a {
            Some(a) => Some(a),
            None => out.raise(KIND_ARGUMENT, format_args!("too few arguments"))?,
        }
    };
    let mut i = 0;
    while i < fmt.len() {
        let Some(k) = memchr::memchr(b'%', &fmt[i..]) else {
            out.buf.extend_from_slice(&fmt[i..]);
            break;
        };
        out.buf.extend_from_slice(&fmt[i..i + k]);
        i += k + 1;
        let start = i - 1;
        let mut spec = Spec::default();
        loop {
            match fmt.get(i) {
                Some(b'-') => spec.minus = true,
                Some(b'+') => spec.plus = true,
                Some(b' ') => spec.space = true,
                Some(b'0') => spec.zero = true,
                Some(b'#') => spec.sharp = true,
                _ => break,
            }
            i += 1;
        }
        if fmt.get(i) == Some(&b'*') {
            i += 1;
            let w = unsafe { out.int(take(out)?)? };
            let w = out.c_int(&w)?;
            spec.minus |= w < 0;
            spec.width = out.limit(w.unsigned_abs() as usize, "width")?;
        } else {
            while let Some(d) = fmt.get(i).filter(|b| b.is_ascii_digit()) {
                let n = (spec.width * 10).saturating_add(usize::from(d - b'0'));
                spec.width = out.limit(n, "width")?;
                i += 1;
            }
        }
        if fmt.get(i) == Some(&b'.') {
            i += 1;
            let mut p = 0usize;
            let mut none = false;
            if fmt.get(i) == Some(&b'*') {
                i += 1;
                let w = unsafe { out.int(take(out)?)? };
                let w = out.c_int(&w)?;
                none = w < 0;
                p = out.limit(w.unsigned_abs() as usize, "precision")?;
            } else {
                while let Some(d) = fmt.get(i).filter(|b| b.is_ascii_digit()) {
                    let n = (p * 10).saturating_add(usize::from(d - b'0'));
                    p = out.limit(n, "precision")?;
                    i += 1;
                }
            }
            // Not Some(0): a negative `*` precision means none was given.
            spec.prec = (!none).then_some(p);
        }
        let Some(&conv) = fmt.get(i) else {
            let msg = match i - start {
                1 => format_args!("incomplete format specifier; use %% (double %) instead"),
                _ => format_args!("malformed format string - %*[0-9]"),
            };
            out.raise(KIND_ARGUMENT, msg)?
        };
        i += 1;
        match conv {
            b'%' => out.buf.push(b'%'),
            b'<' | b'{' => out.raise(KIND_ARGUMENT, format_args!("one hash required"))?,
            b'd' | b'i' | b'u' => {
                let n = unsafe { out.num(take(out)?)? };
                integer(out, &spec, n, 10, b"");
            }
            b'x' | b'X' | b'o' | b'b' | b'B' => {
                let n = unsafe { out.num(take(out)?)? };
                let (radix, prefix): (u32, &[u8]) = match conv {
                    b'x' => (16, b"0x"),
                    b'X' => (16, b"0X"),
                    b'o' => (8, b"0"),
                    b'b' => (2, b"0b"),
                    _ => (2, b"0B"),
                };
                let start = out.buf.len();
                integer(out, &spec, n, radix, prefix);
                if conv == b'X' {
                    out.buf[start..].make_ascii_uppercase();
                }
            }
            b'f' | b'e' | b'E' | b'g' | b'G' | b'a' | b'A' => {
                let f = unsafe { out.float(take(out)?)? };
                float(out, &spec, f, conv);
            }
            b'c' => {
                let a = take(out)?;
                let mut one = [0u8; 4];
                let ch: &[u8] = match a {
                    Arg::Obj(obj) if unsafe { (*obj).class_id } == CLASS_STRING => {
                        let s = unsafe { RString::bytes(obj.cast()) };
                        let n = match out.binary {
                            true => s.len().min(1),
                            false => {
                                s.iter().skip(1).take_while(|&&b| b & 0xc0 == 0x80).count()
                                    + s.len().min(1)
                            }
                        };
                        &s[..n]
                    }
                    a => {
                        let n = unsafe { out.int(a)? };
                        let n = u32::try_from(&n).unwrap_or(u32::MAX);
                        match (out.binary, char::from_u32(n)) {
                            (true, _) if n < 256 => {
                                one[0] = n as u8;
                                &one[..1]
                            }
                            (false, Some(c)) => c.encode_utf8(&mut one).as_bytes(),
                            _ => out.raise(KIND_RANGE, format_args!("{n} out of char range"))?,
                        }
                    }
                };
                out.pad(ch, &spec);
            }
            b's' | b'p' => {
                let a = take(out)?;
                let mut owned = Vec::new();
                let text: &[u8] = match a {
                    Arg::Obj(obj)
                        if conv == b's'
                            && matches!(
                                unsafe { (*obj).class_id },
                                CLASS_STRING | CLASS_SYMBOL
                            ) =>
                    unsafe { RString::bytes(obj.cast()) },
                    a => {
                        unsafe { to_s(&mut owned, a, conv == b'p') };
                        &owned
                    }
                };
                let text = match spec.prec {
                    Some(p) => {
                        let cut = match out.binary {
                            true => p.min(text.len()),
                            false => (text.iter().enumerate())
                                .filter(|&(_, &b)| b & 0xc0 != 0x80)
                                .nth(p)
                                .map_or(text.len(), |(at, _)| at),
                        };
                        &text[..cut]
                    }
                    None => text,
                };
                out.pad(text, &spec);
            }
            c => {
                let c = char::from(c);
                out.raise(
                    KIND_ARGUMENT,
                    format_args!("malformed format string - %{c}"),
                )?
            }
        }
    }
    Some(())
}

unsafe fn to_s(out: &mut Vec<u8>, a: Arg, inspect: bool) {
    match a {
        Arg::Nil if !inspect => {}
        Arg::Nil => out.extend_from_slice(b"nil"),
        Arg::Bool(b) => out.extend_from_slice(if b { b"true" } else { b"false" }),
        Arg::Raw(n) => out.extend_from_slice(itoa::Buffer::new().format(n).as_bytes()),
        Arg::Int(w) if w & TAG_INT != 0 => {
            out.extend_from_slice(itoa::Buffer::new().format(w as i64 >> 1).as_bytes());
        }
        Arg::Int(w) => unsafe { crate::bignum::write_decimal(out, w) },
        Arg::Float(f) => out.extend_from_slice(crate::format_float(f).as_bytes()),
        Arg::Obj(obj) => unsafe {
            match (*obj).class_id {
                CLASS_STRING | CLASS_SYMBOL if !inspect => {
                    out.extend_from_slice(RString::bytes(obj.cast()));
                }
                _ => crate::inspect::object(out, obj),
            }
        },
    }
}

const DIGITS: &[u8; 16] = b"0123456789abcdef";

fn integer(out: &mut Out<'_>, spec: &Spec, n: Num, radix: u32, prefix: &[u8]) {
    match n {
        Num::Small(v) => integer_small(out, spec, v, radix, prefix),
        Num::Big(n) => integer_big(out, spec, n, radix, prefix),
    }
}

// Not generic over the digits' origin: both paths only differ in producing them.
struct Shape<'a> {
    sign: &'a [u8],
    prefix: &'a [u8],
    dots: bool,
    fill: u8,
    digits: &'a [u8],
}

fn pick_prefix<'a>(
    spec: &Spec,
    radix: u32,
    prefix: &'a [u8],
    twos: bool,
    zero: bool,
    first: Option<u8>,
) -> &'a [u8] {
    match (spec.sharp, radix) {
        (false, _) | (_, 10) => b"",
        (true, 8) if twos => b"",
        (true, 8) if first == Some(b'0') => b"",
        (true, _) if zero => b"",
        (true, _) => prefix,
    }
}

fn emit(out: &mut Out<'_>, spec: &Spec, sh: &Shape<'_>) {
    let dots = if sh.dots { 2 } else { 0 };
    let len = dots + sh.digits.len();
    let zeros = match spec.prec {
        Some(p) => p.saturating_sub(len),
        None if spec.zero && !spec.minus => spec
            .width
            .saturating_sub(sh.sign.len() + sh.prefix.len() + len),
        None => 0,
    };
    let body = sh.sign.len() + sh.prefix.len() + len + zeros;
    let fill = spec.width.saturating_sub(body);
    out.buf.reserve(body + fill);
    if !spec.minus {
        out.buf.resize(out.buf.len() + fill, b' ');
    }
    out.buf.extend_from_slice(sh.sign);
    out.buf.extend_from_slice(sh.prefix);
    if sh.dots {
        out.buf.extend_from_slice(b"..");
    }
    out.buf.resize(out.buf.len() + zeros, sh.fill);
    out.buf.extend_from_slice(sh.digits);
    if spec.minus {
        out.buf.resize(out.buf.len() + fill, b' ');
    }
}

fn sign_of(spec: &Spec, negative: bool) -> &'static [u8] {
    match (negative, spec.plus, spec.space) {
        (true, _, _) => b"-",
        (_, true, _) => b"+",
        (_, _, true) => b" ",
        _ => b"",
    }
}

fn integer_small(out: &mut Out<'_>, spec: &Spec, v: i64, radix: u32, prefix: &[u8]) {
    let negative = v < 0;
    let signed = radix == 10 || spec.plus || spec.space;
    let twos = negative && !signed;
    let mut buf = [0u8; 130];
    let mut at = buf.len();
    let mut fill = b'0';
    if twos {
        let shift = radix.trailing_zeros();
        let mask = i128::from(radix - 1);
        let max = DIGITS[(radix - 1) as usize];
        let mut bits = i128::from(v);
        let mut k = 0;
        while k < 128u32.div_ceil(shift) {
            at -= 1;
            buf[at] = DIGITS[(bits & mask) as usize];
            bits >>= shift;
            k += 1;
        }
        while buf.get(at + 1) == Some(&max) && buf[at] == max {
            at += 1;
        }
        fill = max;
    } else {
        let mut m = v.unsigned_abs();
        if radix == 10 {
            let mut tmp = itoa::Buffer::new();
            let d = tmp.format(m).as_bytes();
            at -= d.len();
            buf[at..].copy_from_slice(d);
        } else {
            let shift = radix.trailing_zeros();
            loop {
                at -= 1;
                buf[at] = DIGITS[(m & u64::from(radix - 1)) as usize];
                m >>= shift;
                if m == 0 {
                    break;
                }
            }
        }
        if spec.prec == Some(0) && v == 0 {
            at = buf.len();
        }
    }
    let digits = &buf[at..];
    let prefix = pick_prefix(spec, radix, prefix, twos, v == 0, digits.first().copied());
    let sign = if twos { b"" } else { sign_of(spec, negative) };
    emit(
        out,
        spec,
        &Shape {
            sign,
            prefix,
            dots: twos,
            fill,
            digits,
        },
    );
}

fn integer_big(out: &mut Out<'_>, spec: &Spec, n: IBig, radix: u32, prefix: &[u8]) {
    let negative = n < IBig::ZERO;
    let zero = n == IBig::ZERO;
    let signed = radix == 10 || spec.plus || spec.space;
    let twos = negative && !signed;
    let mut fill = b'0';
    let digits: Vec<u8> = if twos {
        let max = char::from_digit(radix - 1, radix).expect("a digit") as u8;
        let mut text = String::new();
        let _ = write!(text, "{}", (-&n).in_radix(radix as u8));
        let mut m = text.len().saturating_sub(1).max(1);
        let base = IBig::from(radix);
        fill = max;
        loop {
            let v = base.pow(m) + &n;
            if v >= IBig::ZERO {
                text.clear();
                let _ = write!(text, "{}", v.in_radix(radix as u8));
                let mut d = vec![b'0'; m.saturating_sub(text.len())];
                d.extend_from_slice(text.as_bytes());
                if d[0] == max {
                    break d;
                }
            }
            m += 1;
        }
    } else {
        let mut text = String::new();
        let mag = if negative { -n } else { n };
        let _ = write!(text, "{}", mag.in_radix(radix as u8));
        if spec.prec == Some(0) && zero {
            text.clear();
        }
        text.into_bytes()
    };
    let prefix = pick_prefix(spec, radix, prefix, twos, zero, digits.first().copied());
    let sign = if twos { b"" } else { sign_of(spec, negative) };
    emit(
        out,
        spec,
        &Shape {
            sign,
            prefix,
            dots: twos,
            fill,
            digits: &digits,
        },
    );
}

fn float(out: &mut Out<'_>, spec: &Spec, f: f64, conv: u8) {
    if !f.is_finite() {
        let mut body = Vec::new();
        if f.is_sign_negative() && !f.is_nan() {
            body.push(b'-');
        } else if spec.plus {
            body.push(b'+');
        } else if spec.space {
            body.push(b' ');
        }
        body.extend_from_slice(if f.is_nan() { b"NaN" } else { b"Inf" });
        return out.pad(&body, spec);
    }
    let mut c = SmallVec::<[u8; 32]>::new();
    c.push(b'%');
    for (on, flag) in [
        (spec.minus, b'-'),
        (spec.plus, b'+'),
        (spec.space, b' '),
        (spec.zero, b'0'),
        (spec.sharp, b'#'),
    ] {
        if on {
            c.push(flag);
        }
    }
    c.extend_from_slice(itoa::Buffer::new().format(spec.width).as_bytes());
    if let Some(p) = spec.prec {
        c.push(b'.');
        c.extend_from_slice(itoa::Buffer::new().format(p).as_bytes());
    }
    c.push(conv);
    c.push(0);
    let mut len = 64usize;
    loop {
        let at = out.buf.len();
        out.buf.resize(at + len + 1, 0);
        let n = unsafe {
            libc::snprintf(
                out.buf.as_mut_ptr().add(at).cast(),
                len + 1,
                c.as_ptr().cast(),
                f,
            )
        };
        let Ok(n) = usize::try_from(n) else {
            // Not an empty field: snprintf fails when the result exceeds INT_MAX.
            out.buf.truncate(at);
            let _: Option<()> = out.raise(KIND_ARGUMENT, format_args!("width too big"));
            return;
        };
        if n <= len {
            out.buf.truncate(at + n);
            return;
        }
        out.buf.truncate(at);
        len = n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fix(n: i64) -> u64 {
        ((n << 1) | 1) as u64
    }

    fn run(fmt: &str, value: u64) -> String {
        let f = RString::new(&[fmt.as_bytes()], &[]);
        let out = unsafe { pleon_rt_str_format(f, value, core::ptr::null(), core::ptr::null()) };
        String::from_utf8(unsafe { RString::bytes(out) }.to_vec()).unwrap()
    }

    #[test]
    fn integers_match_cruby() {
        let cases: &[(&str, i64, &str)] = &[
            ("%x", -1, "..f"),
            ("%x", -16, "..f0"),
            ("%x", -255, "..f01"),
            ("%08x", -1, "..ffffff"),
            ("%8x", -1, "     ..f"),
            ("%-8x|", -1, "..f     |"),
            ("%o", -1, "..7"),
            ("%b", -5, "..1011"),
            ("%+x", -255, "-ff"),
            ("% x", 255, " ff"),
            ("%#x", 255, "0xff"),
            ("%#o", 8, "010"),
            ("%#b", 5, "0b101"),
            ("%#X", 255, "0XFF"),
            ("%.3d", 5, "005"),
            ("%-5d|", 3, "3    |"),
            ("%+d", 3, "+3"),
            ("% d", 3, " 3"),
            ("%.8x", -1, "..ffffff"),
            ("%#x", -1, "0x..f"),
            ("%#08x", -1, "0x..ffff"),
            ("%08o", -8, "..777770"),
            ("%x", -256, "..f00"),
            ("%b", -2, "..10"),
            ("%o", -8, "..70"),
            ("%#o", 0, "0"),
            ("%#x", 0, "0"),
            ("%.0d", 0, ""),
            ("%+5d", 3, "   +3"),
            ("%05d", -3, "-0003"),
            ("%.3x", -1, "..f"),
            ("%10.3x|", -1, "       ..f|"),
            ("%#b", -1, "0b..1"),
            ("%#o", -1, "..7"),
            ("%c", 65, "A"),
            ("%3c|", 65, "  A|"),
            ("%%%d", 5, "%5"),
            ("%04X", 0x1f, "001F"),
        ];
        for &(fmt, n, want) in cases {
            assert_eq!(run(fmt, fix(n)), want, "{fmt} % {n}");
        }
    }

    #[test]
    fn huge_zero_pad_is_linear() {
        // Not on this thread: the quadratic version never returns.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let got = run("%020000000d", fix(-7));
            let want = format!("-{}7", "0".repeat(19_999_998));
            let neg = run("%020000000x", fix(-1));
            let _ = tx.send((got == want, neg.len(), neg.starts_with("..ffff")));
        });
        let (same, len, dots) = rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("zero padding stays linear in the width");
        assert!(same && dots);
        assert_eq!(len, 20_000_000);
    }

    #[test]
    fn small_and_big_paths_agree() {
        let values = [
            0i64,
            1,
            -1,
            7,
            -8,
            255,
            -256,
            -5,
            1 << 40,
            -(1 << 40),
            i64::MAX,
            i64::MIN,
        ];
        let radixes: [(u32, &[u8]); 4] = [(10, b""), (16, b"0x"), (8, b"0"), (2, b"0b")];
        for bits in 0..32u32 {
            for (width, prec) in [
                (0, None),
                (12, None),
                (30, None),
                (0, Some(0)),
                (9, Some(5)),
            ] {
                let spec = Spec {
                    minus: bits & 1 != 0,
                    plus: bits & 2 != 0,
                    space: bits & 4 != 0,
                    zero: bits & 8 != 0,
                    sharp: bits & 16 != 0,
                    width,
                    prec,
                };
                for &(radix, prefix) in &radixes {
                    for v in values {
                        let run = |small: bool| {
                            let mut buf = Vec::new();
                            let mut out = Out {
                                site: core::ptr::null(),
                                frame: core::ptr::null(),
                                binary: false,
                                buf: &mut buf,
                            };
                            match small {
                                true => integer_small(&mut out, &spec, v, radix, prefix),
                                false => integer_big(&mut out, &spec, IBig::from(v), radix, prefix),
                            }
                            buf
                        };
                        assert_eq!(run(true), run(false), "{bits} {width} {prec:?} {radix} {v}");
                    }
                }
            }
        }
    }

    #[test]
    fn floats_match_cruby() {
        let cases: &[(&str, f64, &str)] = &[
            ("%05.1f", 1.23456, "001.2"),
            ("%e", 12345.678, "1.234568e+04"),
            ("%g", 12345.678, "12345.7"),
            ("%g", 0.0001234, "0.0001234"),
            ("%.0f", 2.5, "2"),
            ("%.0f", 3.5, "4"),
            ("%5.2f%%", 1.23456, " 1.23%"),
            ("%#.3g", 1.0, "1.00"),
            ("%g", 1e20, "1e+20"),
            ("%08.3f", -1.23456, "-001.235"),
            ("%+.2e", 0.0, "+0.00e+00"),
            ("%f", f64::INFINITY, "Inf"),
            ("%010f", f64::INFINITY, "       Inf"),
            ("%5.1f", f64::NAN, "  NaN"),
            ("%.2f", 60.0, "60.00"),
            ("%d", 1.7, "1"),
            ("%d", -1.7, "-1"),
            ("%x", 255.9, "ff"),
            ("%s", 1.0, "1.0"),
        ];
        for &(fmt, f, want) in cases {
            let w = pleon_abi::flonum(f).unwrap_or_else(|| {
                let b = crate::pleon_rt_box_float(f);
                b as usize as u64
            });
            assert_eq!(run(fmt, w), want, "{fmt} % {f}");
        }
    }

    #[test]
    fn strings_and_nil_match_cruby() {
        let s = RString::new(&["日本".as_bytes()], &[]) as usize as u64;
        assert_eq!(run("%5s|", s), "   日本|");
        assert_eq!(run("%.1s", s), "日");
        assert_eq!(run("%c", s), "日");
        assert_eq!(run("%p", s), "\"日本\"");
        assert_eq!(run("%s", TAG_NIL), "");
        assert_eq!(run("%p", TAG_NIL), "nil");
        assert_eq!(
            run("%-5s|", RString::new(&[b"ab"], &[]) as usize as u64),
            "ab   |"
        );
        assert_eq!(
            run("%d", RString::new(&[b"0x1f"], &[]) as usize as u64),
            "31"
        );
        assert_eq!(
            run("%f", RString::new(&[b"1.5"], &[]) as usize as u64),
            "1.500000"
        );
        assert_eq!(run("%c", fix(0x65e5)), "日");
    }
}
