use alloc::alloc::Layout;

use pleon_abi::{STRIP_LEFT, STRIP_RIGHT};

use crate::exc::{KIND_ARGUMENT, KIND_FROZEN, KIND_INDEX, KIND_RANGE, KIND_RUNTIME, raise_kind};
use crate::prelude::*;
use crate::{
    CLASS_STRING, FLAG_ASCII, FLAG_BINARY, FLAG_FROZEN, FLAG_SHARED, FLAG_STATIC, Header,
    NativeFrame, RString, Site, StringObj, capacity_overflow, gc,
};

const ENCODING: u32 = FLAG_ASCII | FLAG_BINARY;

pub(crate) fn bytewise(flags: u32) -> bool {
    flags & ENCODING != 0
}

// Not the flag alone: `setbyte` clears FLAG_ASCII and never sets it back.
fn ascii_only(flags: u32, bytes: &[u8]) -> bool {
    flags & FLAG_ASCII != 0 || bytes.is_ascii()
}

// Not an Encoding::CompatibilityError: a non-ASCII `t` gives an ASCII-only `s` its encoding.
pub(crate) fn joined_binary(s: u32, sb: &[u8], t: u32, tb: &[u8]) -> u32 {
    if (s ^ t) & FLAG_BINARY == 0 {
        return s & FLAG_BINARY | s & t & FLAG_ASCII;
    }
    if ascii_only(t, tb) {
        s & FLAG_BINARY | s & FLAG_ASCII
    } else if ascii_only(s, sb) {
        t & FLAG_BINARY
    } else {
        s & FLAG_BINARY
    }
}

// Not comparable by bytes alone: equal non-ASCII bytes in two encodings differ.
#[inline]
pub(crate) fn same_encoding(a: u32, b: u32, bytes: &[u8]) -> bool {
    (a ^ b) & FLAG_BINARY == 0 || (a | b) & FLAG_ASCII != 0 || bytes.is_ascii()
}

pub(crate) unsafe fn eq(a: *const RString, b: *const RString) -> bool {
    unsafe {
        let bytes = RString::bytes(a);
        bytes == RString::bytes(b) && same_encoding((*a).header.flags, (*b).header.flags, bytes)
    }
}

pub(crate) fn new_as(parts: &[&[u8]], pins: &[*const Header], encoding: u32) -> *mut RString {
    let s = RString::new_known(parts, pins, encoding & FLAG_ASCII != 0);
    unsafe { (*s).header.flags |= encoding & FLAG_BINARY };
    s
}

const MIN_CAP: usize = 16;

// Not tracing a source: `ptr` is only ever static bytes, which never move or die.
fn shared(
    ptr: *const u8,
    len: usize,
    flags: u32,
    hash: *const u32,
    pins: &[*const Header],
) -> *mut RString {
    let obj = gc::alloc(Layout::new::<RString>(), false, pins)
        .as_ptr()
        .cast::<RString>();
    unsafe {
        obj.write(RString {
            header: Header {
                class_id: CLASS_STRING,
                flags: flags & ENCODING | FLAG_SHARED,
                class: hash,
            },
            len,
            ptr,
            cap: 0,
        });
    }
    obj
}

unsafe fn shares_static(s: *const RString) -> bool {
    unsafe { (*s).header.flags & (FLAG_STATIC | FLAG_SHARED) != 0 && (*s).cap == 0 }
}

unsafe fn copy_pinned(s: *const RString, pins: &[*const Header]) -> *mut RString {
    unsafe {
        if shares_static(s) {
            return shared(
                (*s).ptr,
                (*s).len,
                (*s).header.flags,
                (*s).header.class,
                pins,
            );
        }
        let mut all: SmallPins = SmallPins::new();
        all.extend_from_slice(pins);
        all.push(s.cast());
        let copy = RString::new(&[RString::bytes(s)], &all);
        (*copy).header.flags = (*copy).header.flags & !ENCODING | (*s).header.flags & ENCODING;
        (*copy).header.class = (*s).header.class;
        copy
    }
}

unsafe fn copy(s: *const RString) -> *mut RString {
    unsafe { copy_pinned(s, &[]) }
}

/// # Safety
/// `s` must be null or a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_lit(s: *const RString) -> *const RString {
    unsafe { own_static(s, &[]) }
}

pub(crate) unsafe fn own_static(s: *const RString, pins: &[*const Header]) -> *const RString {
    unsafe {
        if s.is_null() || (*s).header.flags & FLAG_STATIC == 0 {
            return s;
        }
        shared(
            (*s).ptr,
            (*s).len,
            (*s).header.flags,
            (*s).header.class,
            pins,
        )
    }
}

/// # Safety
/// `s` must be a live String or symbol.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_dup(s: *const RString) -> *mut RString {
    unsafe { copy(s) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_b(s: *const RString) -> *mut RString {
    unsafe {
        let c = copy(s);
        (*c).header.flags |= FLAG_BINARY;
        c
    }
}

/// # Safety
/// `s` must be a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_uplus(s: *mut RString) -> *mut RString {
    unsafe {
        if (*s).header.flags & FLAG_FROZEN == 0 {
            return s;
        }
        copy(s)
    }
}

/// # Safety
/// `s` must be a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_uminus(s: *mut RString) -> *mut RString {
    unsafe {
        if (*s).header.flags & FLAG_FROZEN != 0 {
            return s;
        }
        let c = copy(s);
        (*c).header.flags |= FLAG_FROZEN;
        c
    }
}

/// # Safety
/// `s` must be a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_freeze(s: *mut RString) {
    // Not written when already frozen: a static String is read-only memory.
    unsafe {
        if (*s).header.flags & FLAG_FROZEN == 0 {
            (*s).header.flags |= FLAG_FROZEN;
        }
    }
}

#[cold]
#[inline(never)]
unsafe fn frozen_error(s: *const RString, site: *const Site, frame: *const NativeFrame) {
    let mut shown = Vec::new();
    unsafe { crate::inspect::rstring(&mut shown, s) };
    let shown = String::from_utf8_lossy(&shown);
    unsafe {
        raise_kind(
            site,
            frame,
            KIND_FROZEN,
            format_args!("can't modify frozen String: {shown}"),
        )
    };
}

pub(crate) unsafe fn cached_hash(s: *const RString) -> u64 {
    unsafe { (*s).header.class.addr() as u64 }
}

pub(crate) unsafe fn cache_hash(s: *mut RString, h: u64) {
    unsafe {
        // Not written to a static String: it is read-only memory.
        if (*s).header.flags & FLAG_STATIC == 0 {
            (*s).header.class = core::ptr::without_provenance(h as usize);
        }
    }
}

unsafe fn forget_hash(s: *mut RString) {
    unsafe { (*s).header.class = core::ptr::null() };
}

// Not grown in place unless owned: shared, static and inline bytes are not `s`'s.
unsafe fn reserve(s: *mut RString, extra: usize) {
    unsafe {
        let (len, cap) = ((*s).len, (*s).cap);
        let need = len
            .checked_add(extra)
            .unwrap_or_else(|| capacity_overflow());
        if need <= cap {
            return;
        }
        let new_cap = need.max(cap.saturating_mul(2)).max(MIN_CAP);
        let buf = if cap == 0 {
            let buf = libc::malloc(new_cap).cast::<u8>();
            if !buf.is_null() {
                core::ptr::copy_nonoverlapping((*s).ptr, buf, len);
            }
            buf
        } else {
            libc::realloc((*s).ptr.cast_mut().cast(), new_cap).cast::<u8>()
        };
        if buf.is_null() {
            capacity_overflow();
        }
        gc::account(new_cap - cap);
        (*s).ptr = buf;
        (*s).cap = new_cap;
        (*s).header.flags &= !FLAG_SHARED;
    }
}

unsafe fn push(s: *mut RString, bytes: *const u8, n: usize) {
    unsafe {
        forget_hash(s);
        core::ptr::copy_nonoverlapping(bytes, (*s).ptr.cast_mut().add((*s).len), n);
        (*s).len += n;
    }
}

/// # Safety
/// `s` and `t` must be live Strings; `site` and `frame` as for `raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_append(
    s: *mut RString,
    t: *const RString,
    site: *const Site,
    frame: *const NativeFrame,
) {
    unsafe {
        if (*s).header.flags & FLAG_FROZEN != 0 {
            return frozen_error(s, site, frame);
        }
        let n = (*t).len;
        let (sf, tf) = ((*s).header.flags, (*t).header.flags);
        let encoding = joined_binary(sf, RString::bytes(s), tf, RString::bytes(t));
        reserve(s, n);
        // Not `t.ptr` read before `reserve`: for `s << s` the buffer moved.
        push(s, (*t).ptr, n);
        // Not `sf`: it predates `reserve`, which clears FLAG_SHARED.
        let now = (*s).header.flags;
        (*s).header.flags = now & !ENCODING | encoding;
    }
}

/// # Safety
/// `s` must be a live String; `site` and `frame` as for `raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_append_cp(
    s: *mut RString,
    cp: i64,
    site: *const Site,
    frame: *const NativeFrame,
) {
    let binary = unsafe { (*s).header.flags & FLAG_BINARY != 0 };
    let top = if binary { 0xff } else { 0x10ffff };
    let Some(c) = u32::try_from(cp).ok().filter(|&c| c <= top) else {
        unsafe {
            raise_kind(
                site,
                frame,
                KIND_RANGE,
                format_args!("{cp} out of char range"),
            )
        };
        return;
    };
    let Some(c) = char::from_u32(c) else {
        unsafe {
            raise_kind(
                site,
                frame,
                KIND_RANGE,
                format_args!("invalid codepoint 0x{c:X} in UTF-8"),
            )
        };
        return;
    };
    unsafe {
        if (*s).header.flags & FLAG_FROZEN != 0 {
            return frozen_error(s, site, frame);
        }
        let mut utf8 = [0; 4];
        let bytes = if binary {
            utf8[0] = c as u8;
            &utf8[..1]
        } else {
            c.encode_utf8(&mut utf8).as_bytes()
        };
        reserve(s, bytes.len());
        push(s, bytes.as_ptr(), bytes.len());
        if !c.is_ascii() {
            (*s).header.flags &= !FLAG_ASCII;
        }
    }
}

pub(crate) unsafe fn frozen_key(s: *const RString, pins: &[*const Header]) -> *const RString {
    unsafe {
        if (*s).header.flags & FLAG_FROZEN != 0 {
            return s;
        }
        let key = copy_pinned(s, pins);
        (*key).header.flags |= FLAG_FROZEN;
        key
    }
}

struct Empty(RString);

// SAFETY: read-only, like the literals codegen emits.
unsafe impl Sync for Empty {}

static EMPTY: Empty = Empty(RString {
    header: Header {
        class_id: CLASS_STRING,
        flags: FLAG_STATIC | FLAG_FROZEN | FLAG_ASCII,
        class: core::ptr::without_provenance(pleon_abi::string_hash(b"") as usize),
    },
    len: 0,
    ptr: core::ptr::NonNull::dangling().as_ptr(),
    cap: 0,
});

// SAFETY: `s` must be a live String.
unsafe fn char_count(s: *const RString) -> usize {
    unsafe { crate::pleon_rt_str_length(s) as usize }
}

fn byte_at(index: i64, len: usize) -> Option<usize> {
    let at = if index < 0 {
        index.checked_add(len as i64)?
    } else {
        index
    };
    usize::try_from(at).ok().filter(|&at| at < len)
}

/// # Safety
/// `s` must be a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_getbyte(s: *const RString, index: i64) -> u64 {
    let bytes = unsafe { RString::bytes(s) };
    match byte_at(index, bytes.len()) {
        Some(at) => ((bytes[at] as u64) << 1) | crate::TAG_INT,
        None => crate::TAG_NIL,
    }
}

#[cold]
#[inline(never)]
fn out_of_string(index: i64, site: *const Site, frame: *const NativeFrame) {
    unsafe {
        raise_kind(
            site,
            frame,
            KIND_INDEX,
            format_args!("index {index} out of string"),
        )
    };
}

/// # Safety
/// `s` must be a live String; `site` and `frame` as for `raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_getbyte_fetch(
    s: *const RString,
    index: i64,
    site: *const Site,
    frame: *const NativeFrame,
) -> i64 {
    let bytes = unsafe { RString::bytes(s) };
    match byte_at(index, bytes.len()) {
        Some(at) => i64::from(bytes[at]),
        None => {
            out_of_string(index, site, frame);
            0
        }
    }
}

/// # Safety
/// `s` must be a live String; `site` and `frame` as for `raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_setbyte(
    s: *mut RString,
    index: i64,
    value: i64,
    site: *const Site,
    frame: *const NativeFrame,
) {
    unsafe {
        let Some(at) = byte_at(index, (*s).len) else {
            return out_of_string(index, site, frame);
        };
        if (*s).header.flags & FLAG_FROZEN != 0 {
            return frozen_error(s, site, frame);
        }
        if (*s).header.flags & FLAG_SHARED != 0 {
            reserve(s, 0);
        }
        let byte = value as u8;
        forget_hash(s);
        *(*s).ptr.cast_mut().add(at) = byte;
        if !byte.is_ascii() {
            (*s).header.flags &= !FLAG_ASCII;
        }
    }
}

/// # Safety
/// `s` must be a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_slice(
    s: *const RString,
    index: i64,
    n: i64,
) -> *const RString {
    unsafe {
        let bytes = RString::bytes(s);
        let ascii = bytewise((*s).header.flags);
        let count = if ascii { bytes.len() } else { char_count(s) };
        let start = if index < 0 {
            index + count as i64
        } else {
            index
        };
        if n < 0 || start < 0 || start as usize > count {
            return core::ptr::null();
        }
        let start = start as usize;
        let end = start + (n as usize).min(count - start);
        let (from, to) = if ascii {
            (start, end)
        } else {
            let from = crate::kernel::nth_lead(bytes, start).unwrap_or(bytes.len());
            let to = crate::kernel::nth_lead(&bytes[from..], end - start)
                .map_or(bytes.len(), |k| from + k);
            (from, to)
        };
        part(s, from, to, &[])
    }
}

// Not a new object for an empty or one-ASCII-byte part: MIR gives the
// caller its own when the use needs one.
unsafe fn part(
    s: *const RString,
    from: usize,
    to: usize,
    pins: &[*const Header],
) -> *const RString {
    unsafe {
        let bytes = &RString::bytes(s)[from..to];
        match bytes {
            [] => return &EMPTY.0,
            [b] if b.is_ascii() => {
                let table = if (*s).header.flags & FLAG_BINARY == 0 {
                    &crate::kernel::CHARS.0[..]
                } else {
                    &crate::kernel::BINARY_CHARS.0[..]
                };
                return &table[*b as usize];
            }
            _ => {}
        }
        fresh_part(s, from, to, pins)
    }
}

unsafe fn fresh_part(
    s: *const RString,
    from: usize,
    to: usize,
    pins: &[*const Header],
) -> *mut RString {
    unsafe {
        let flags = (*s).header.flags;
        if shares_static(s) {
            let ptr = (*s).ptr.add(from);
            return shared(ptr, to - from, flags, core::ptr::null(), pins);
        }
        let mut all: SmallPins = SmallPins::new();
        all.extend_from_slice(pins);
        all.push(s.cast());
        new_as(&[&RString::bytes(s)[from..to]], &all, flags)
    }
}

pub(crate) fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

unsafe fn lead_count(s: *const RString, upto: usize) -> usize {
    unsafe {
        let bytes = RString::bytes(s);
        if bytewise((*s).header.flags) {
            return upto;
        }
        bytes[..upto].iter().filter(|&&b| b & 0xc0 != 0x80).count()
    }
}

/// # Safety
/// `s` and `t` must be live Strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_index(
    s: *const RString,
    t: *const RString,
    start: i64,
) -> u64 {
    unsafe {
        let (bytes, needle) = (RString::bytes(s), RString::bytes(t));
        let ascii = bytewise((*s).header.flags);
        let start = if start == 0 {
            0
        } else {
            let count = if ascii { bytes.len() } else { char_count(s) };
            let start = if start < 0 {
                start + count as i64
            } else {
                start
            };
            if start < 0 || start as usize > count {
                return crate::TAG_NIL;
            }
            start
        };
        let from = match ascii {
            true => start as usize,
            false => crate::kernel::nth_lead(bytes, start as usize).unwrap_or(bytes.len()),
        };
        match memchr::memmem::find(&bytes[from..], needle) {
            Some(at) => ((lead_count(s, from + at) as u64) << 1) | crate::TAG_INT,
            None => crate::TAG_NIL,
        }
    }
}

/// # Safety
/// `s` and `sep` must be live Strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_split(
    s: *const RString,
    sep: *const RString,
) -> *mut crate::RArray {
    unsafe {
        let (bytes, pat) = (RString::bytes(s), RString::bytes(sep));
        let mut cuts: smallvec::SmallVec<[(usize, usize); 8]> = smallvec::SmallVec::new();
        match pat {
            b" " => {
                let mut at = 0;
                while at < bytes.len() {
                    while at < bytes.len() && is_space(bytes[at]) {
                        at += 1;
                    }
                    let from = at;
                    while at < bytes.len() && !is_space(bytes[at]) {
                        at += 1;
                    }
                    if from < at {
                        cuts.push((from, at));
                    }
                }
            }
            [] => {
                let binary = (*s).header.flags & FLAG_BINARY != 0;
                let mut from = 0;
                for at in 1..=bytes.len() {
                    if at == bytes.len() || binary || bytes[at] & 0xc0 != 0x80 {
                        cuts.push((from, at));
                        from = at;
                    }
                }
            }
            _ => {
                let mut from = 0;
                for at in memchr::memmem::find_iter(bytes, pat) {
                    cuts.push((from, at));
                    from = at + pat.len();
                }
                cuts.push((from, bytes.len()));
                while cuts.last().is_some_and(|&(a, b)| a == b) {
                    cuts.pop();
                }
            }
        }
        let arr = crate::array_pinned(
            cuts.len() as i64,
            i64::from(crate::ELEM_STRING),
            &[s.cast(), sep.cast()],
        );
        for (i, &(from, to)) in cuts.iter().enumerate() {
            let piece = fresh_part(s, from, to, &[arr.cast_const().cast()]);
            *(*arr).ptr.add(i) = piece as u64;
            (*arr).len = i as i64 + 1;
        }
        arr
    }
}

struct TrSet {
    negated: bool,
    ranges: Vec<(u32, u32)>,
}

impl TrSet {
    // Not for `to`: only the source set is negated, a leading `^` there is a character.
    fn parse(chars: &[u32], negatable: bool) -> Result<TrSet, (u32, u32)> {
        let negated = negatable && chars.len() > 1 && chars[0] == u32::from(b'^');
        let mut i = usize::from(negated);
        let mut ranges = Vec::new();
        while i < chars.len() {
            let c = chars[i];
            if c == u32::from(b'\\') && i + 1 < chars.len() {
                ranges.push((chars[i + 1], chars[i + 1]));
                i += 2;
            } else if i + 2 < chars.len() && chars[i + 1] == u32::from(b'-') {
                let end = chars[i + 2];
                if c > end {
                    return Err((c, end));
                }
                ranges.push((c, end));
                i += 3;
            } else {
                ranges.push((c, c));
                i += 1;
            }
        }
        Ok(TrSet { negated, ranges })
    }

    // Not the first match: CRuby's table keeps the last entry for a character.
    fn index(&self, c: u32) -> Option<u64> {
        let mut at = 0u64;
        let mut found = None;
        for &(lo, hi) in &self.ranges {
            if (lo..=hi).contains(&c) {
                found = Some(at + u64::from(c - lo));
            }
            at += u64::from(hi - lo) + 1;
        }
        found
    }

    fn len(&self) -> u64 {
        self.ranges
            .iter()
            .map(|&(lo, hi)| u64::from(hi - lo) + 1)
            .sum()
    }

    fn nth(&self, mut k: u64) -> Option<u32> {
        for &(lo, hi) in &self.ranges {
            let n = u64::from(hi - lo) + 1;
            if k < n {
                return Some(lo + k as u32);
            }
            k -= n;
        }
        None
    }
}

fn chars_of(bytes: &[u8], bytewise: bool) -> Option<Vec<u32>> {
    match bytewise {
        true => Some(bytes.iter().map(|&b| u32::from(b)).collect()),
        false => Some(
            core::str::from_utf8(bytes)
                .ok()?
                .chars()
                .map(u32::from)
                .collect(),
        ),
    }
}

enum TrError {
    Utf8,
    Range(u32, u32),
}

#[derive(Clone, Copy)]
enum Tr {
    Keep,
    Drop,
    Put(u32),
}

fn tr_bytes(s: &[u8], from: &[u8], to: &[u8], binary: bool) -> Result<Vec<u8>, TrError> {
    let decode = |b: &[u8]| chars_of(b, binary).ok_or(TrError::Utf8);
    let (f, t) = (decode(from)?, decode(to)?);
    // Not lazily collected: an invalid receiver must raise before any output.
    let text = match binary {
        true => None,
        false => Some(core::str::from_utf8(s).map_err(|_| TrError::Utf8)?),
    };
    let f = TrSet::parse(&f, true).map_err(|(a, b)| TrError::Range(a, b))?;
    let t = TrSet::parse(&t, false).map_err(|(a, b)| TrError::Range(a, b))?;
    let last = t.len().checked_sub(1).and_then(|k| t.nth(k));
    let map = |c: u32| {
        let mapped = match (f.negated, f.index(c)) {
            (false, Some(k)) => Some(t.nth(k).or(last)),
            (true, None) => Some(last),
            _ => None,
        };
        match mapped {
            None => Tr::Keep,
            Some(Some(r)) => Tr::Put(r),
            Some(None) => Tr::Drop,
        }
    };
    // Not for short receivers: building the table would cost more than mapping them.
    let table: Option<Vec<Tr>> = (s.len() >= 256).then(|| (0..256).map(map).collect());
    let lookup = |c: u32| match &table {
        Some(t) if c < 256 => t[c as usize],
        _ => map(c),
    };
    let mut out = Vec::with_capacity(s.len());
    let mut put = |c: u32| match (binary, char::from_u32(c)) {
        (false, Some(ch)) => out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes()),
        _ => out.push(c as u8),
    };
    let mut step = |c: u32| match lookup(c) {
        Tr::Keep => put(c),
        Tr::Put(r) => put(r),
        Tr::Drop => {}
    };
    match text {
        Some(text) => text.chars().for_each(|c| step(u32::from(c))),
        None => s.iter().for_each(|&b| step(u32::from(b))),
    }
    Ok(out)
}

/// # Safety
/// `s`, `from` and `to` must be live Strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_tr(
    s: *const RString,
    from: *const RString,
    to: *const RString,
    site: *const Site,
    frame: *const NativeFrame,
) -> *const RString {
    unsafe {
        let flags = (*s).header.flags;
        let binary = flags & FLAG_BINARY != 0;
        let bytes = |x: *const RString| RString::bytes(x);
        match tr_bytes(bytes(s), bytes(from), bytes(to), binary) {
            Ok(out) => {
                let ascii = if out.is_ascii() { FLAG_ASCII } else { 0 };
                new_as(&[&out], &[], flags & FLAG_BINARY | ascii)
            }
            Err(e) => {
                match e {
                    TrError::Utf8 => {
                        let msg = format_args!("invalid byte sequence in UTF-8");
                        raise_kind(site, frame, KIND_ARGUMENT, msg);
                    }
                    TrError::Range(a, b) => {
                        let show = |c: u32| char::from_u32(c).unwrap_or('?');
                        let msg = format_args!(
                            "invalid range \"{}-{}\" in string transliteration",
                            show(a),
                            show(b)
                        );
                        raise_kind(site, frame, KIND_ARGUMENT, msg);
                    }
                }
                new_as(&[], &[], flags)
            }
        }
    }
}

/// # Safety
/// `s` must be a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_strip(s: *const RString, side: i64) -> *const RString {
    unsafe {
        let bytes = RString::bytes(s);
        let blank = |b: u8| b == 0 || is_space(b);
        let mut from = 0;
        let mut to = bytes.len();
        if side != STRIP_RIGHT {
            while from < to && blank(bytes[from]) {
                from += 1;
            }
        }
        if side != STRIP_LEFT {
            while to > from && blank(bytes[to - 1]) {
                to -= 1;
            }
        }
        part(s, from, to, &[])
    }
}

/// # Safety
/// `s` and `t` must be live Strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_affix(s: *const RString, t: *const RString, end: i64) -> u8 {
    let (bytes, affix) = unsafe { (RString::bytes(s), RString::bytes(t)) };
    let binary = unsafe { (*s).header.flags & FLAG_BINARY != 0 };
    let lead = |b: Option<&u8>| binary || b.is_none_or(|&b| b & 0xc0 != 0x80);
    // Not a match that splits a character: CRuby compares whole characters.
    u8::from(match end {
        0 => bytes.starts_with(affix) && lead(bytes.get(affix.len())),
        _ => bytes.ends_with(affix) && lead(bytes.get(bytes.len() - affix.len())),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_include(s: *const RString, t: *const RString) -> u8 {
    let (bytes, needle) = unsafe { (RString::bytes(s), RString::bytes(t)) };
    if unsafe { bytewise((*s).header.flags) } {
        return u8::from(memchr::memmem::find(bytes, needle).is_some());
    }
    // Not a match that starts inside a character: CRuby skips those.
    u8::from(
        memchr::memmem::find_iter(bytes, needle)
            .any(|at| bytes.get(at).is_none_or(|&b| b & 0xc0 != 0x80)),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_gsub(
    s: *const RString,
    pat: *const RString,
    rep: *const RString,
    site: *const Site,
    frame: *const NativeFrame,
) -> *const RString {
    unsafe { replace(s, pat, rep, site, frame, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_sub(
    s: *const RString,
    pat: *const RString,
    rep: *const RString,
    site: *const Site,
    frame: *const NativeFrame,
) -> *const RString {
    unsafe { replace(s, pat, rep, site, frame, true) }
}

unsafe fn replace(
    s: *const RString,
    pat: *const RString,
    rep: *const RString,
    site: *const Site,
    frame: *const NativeFrame,
    once: bool,
) -> *const RString {
    unsafe {
        let (bytes, p, r) = (RString::bytes(s), RString::bytes(pat), RString::bytes(rep));
        let flags = (*s).header.flags;
        // Not a match that starts inside a character: CRuby matches whole characters.
        let lead = |at: usize| bytewise(flags) || bytes.get(at).is_none_or(|&b| b & 0xc0 != 0x80);
        let group = group_ref(r);
        let escapes = r.contains(&b'\\');
        let finder = memchr::memmem::Finder::new(p);
        let first = match p {
            [] => 0,
            _ => match finder.find(bytes) {
                Some(k) => k,
                None => return copy(s),
            },
        };
        let mut out: *mut RString = core::ptr::null_mut();
        let mut from = 0;
        let mut at = first;
        let mut hit = false;
        while at <= bytes.len() {
            let found = match p {
                [] => Some(at),
                _ => finder.find(&bytes[at..]).map(|k| at + k),
            };
            let Some(m) = found else {
                break;
            };
            if !lead(m) {
                at = m + 1;
                continue;
            }
            match group {
                GroupRef::None => {}
                GroupRef::Name(name) => {
                    let name = core::str::from_utf8(name).unwrap_or("?");
                    raise_kind(
                        site,
                        frame,
                        KIND_INDEX,
                        format_args!("undefined group name reference: {name}"),
                    );
                    return new_as(&[], &[], flags);
                }
                GroupRef::Malformed => {
                    raise_kind(
                        site,
                        frame,
                        KIND_RUNTIME,
                        format_args!("invalid group name reference format"),
                    );
                    return new_as(&[], &[], flags);
                }
            }
            if out.is_null() {
                out = new_as(&[], &[s.cast(), pat.cast(), rep.cast()], flags);
                let grow = r.len().saturating_sub(p.len());
                let n = match (grow, escapes) {
                    (0, _) | (_, true) => 1,
                    _ if once => 1,
                    (_, false) if p.is_empty() => bytes.len() + 1,
                    _ => finder.find_iter(bytes).count().max(1),
                };
                let total = grow
                    .checked_mul(n)
                    .and_then(|g| g.checked_add(bytes.len()))
                    .unwrap_or_else(|| capacity_overflow());
                reserve(out, total);
            }
            let mut emit = |part: &[u8]| {
                reserve(out, part.len());
                push(out, part.as_ptr(), part.len());
            };
            emit(&bytes[from..m]);
            match escapes {
                true => expand(&mut emit, r, bytes, m, m + p.len()),
                false => emit(r),
            }
            hit = true;
            from = m + p.len();
            if once {
                break;
            }
            at = match p {
                [] => from + 1,
                _ => from,
            };
        }
        if !hit {
            return copy(s);
        }
        reserve(out, bytes.len() - from);
        push(out, bytes[from..].as_ptr(), bytes.len() - from);
        // Not FLAG_ASCII from a scan: left clear, `ascii_only` rescans when asked.
        let encoding = joined_binary(flags, bytes, (*rep).header.flags, r);
        (*out).header.flags = (*out).header.flags & !ENCODING | encoding & ENCODING;
        out
    }
}

// Not a plain copy of `rep`: CRuby reads `\0`, `\&`, `` \` ``, `\'` and `\\` in it
// even for a String pattern, and a String pattern has no groups.
fn expand(out: &mut impl FnMut(&[u8]), rep: &[u8], s: &[u8], from: usize, to: usize) {
    let mut i = 0;
    while i < rep.len() {
        let (b, next) = (rep[i], rep.get(i + 1).copied());
        match (b, next) {
            (b'\\', Some(b'0' | b'&')) => out(&s[from..to]),
            (b'\\', Some(b'1'..=b'9')) => {}
            (b'\\', Some(b'`')) => out(&s[..from]),
            (b'\\', Some(b'\'')) => out(&s[to..]),
            (b'\\', Some(b'\\')) => out(b"\\"),
            (b'\\', Some(c)) => out(&[b'\\', c]),
            _ => {
                let run = rep[i..]
                    .iter()
                    .position(|&c| c == b'\\')
                    .unwrap_or(rep.len() - i);
                out(&rep[i..i + run.max(1)]);
                i += run.max(1);
                continue;
            }
        }
        i += 2;
    }
}

enum GroupRef<'a> {
    None,
    Name(&'a [u8]),
    Malformed,
}

fn group_ref(rep: &[u8]) -> GroupRef<'_> {
    let mut i = 0;
    while i + 2 < rep.len() {
        if rep[i] == b'\\' && rep[i + 1] == b'k' && rep[i + 2] == b'<' {
            return match rep[i + 3..].iter().position(|&c| c == b'>') {
                Some(end) => GroupRef::Name(&rep[i + 3..i + 3 + end]),
                None => GroupRef::Malformed,
            };
        }
        i += if rep[i] == b'\\' { 2 } else { 1 };
    }
    GroupRef::None
}

// Not doubling copies: one byte repeated is a memset, and zero bytes from
// calloc leave a large buffer's pages untouched until written.
unsafe fn fill(out: *mut RString, byte: u8, total: usize) {
    unsafe {
        if byte == 0 && (*out).cap == 0 {
            let cap = total.max(MIN_CAP);
            let buf = libc::calloc(cap, 1).cast::<u8>();
            if buf.is_null() {
                capacity_overflow();
            }
            gc::account(cap);
            (*out).ptr = buf;
            (*out).cap = cap;
            (*out).header.flags &= !FLAG_SHARED;
        } else {
            reserve(out, total);
            core::ptr::write_bytes((*out).ptr.cast_mut(), byte, total);
        }
        (*out).len = total;
    }
}

/// # Safety
/// `s` must be a live String; `site` and `frame` as for `raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_mul(
    s: *const RString,
    n: i64,
    site: *const Site,
    frame: *const NativeFrame,
) -> *mut RString {
    unsafe {
        if n < 0 {
            raise_kind(
                site,
                frame,
                KIND_ARGUMENT,
                format_args!("negative argument"),
            );
            return s.cast_mut();
        }
        let len = (*s).len;
        let Some(total) = len
            .checked_mul(n as usize)
            .filter(|&t| t <= isize::MAX as usize >> 1)
        else {
            raise_kind(site, frame, KIND_ARGUMENT, format_args!("argument too big"));
            return s.cast_mut();
        };
        let out = new_as(&[], &[s.cast()], (*s).header.flags);
        if total > 0 && len == 1 {
            fill(out, *(*s).ptr, total);
        } else if total > 0 {
            reserve(out, total);
            let (src, dst) = ((*s).ptr, (*out).ptr.cast_mut());
            core::ptr::copy_nonoverlapping(src, dst, len);
            // Not one copy per repeat: doubling copies log2(n) times.
            let mut filled = len;
            while filled < total {
                let step = filled.min(total - filled);
                core::ptr::copy_nonoverlapping(dst, dst.add(filled), step);
                filled += step;
            }
            (*out).len = total;
        }
        if total > 0 && (*s).header.flags & FLAG_ASCII == 0 {
            (*out).header.flags &= !FLAG_ASCII;
        }
        out
    }
}

/// # Safety
/// `a` and `b` must be live Strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_cmp(a: *const RString, b: *const RString) -> i64 {
    unsafe {
        let (fa, fb) = ((*a).header.flags, (*b).header.flags);
        let bytes = RString::bytes(a);
        let order = bytes.cmp(RString::bytes(b));
        // Not 0 for equal bytes CRuby cannot compare: it orders by encoding
        // index, where ASCII-8BIT comes first.
        if order.is_eq() && !same_encoding(fa, fb, bytes) {
            return if fa & FLAG_BINARY != 0 { -1 } else { 1 };
        }
        order as i64
    }
}

type SmallPins = smallvec::SmallVec<[*const Header; 2]>;

pub(crate) unsafe fn free(s: *mut RString) {
    unsafe {
        if (*s).cap > 0 {
            libc::free((*s).ptr.cast_mut().cast());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: *const RString) -> &'static [u8] {
        unsafe { RString::bytes(s) }
    }

    #[test]
    fn tr_matches_cruby() {
        let cases: &[(&str, &str, &str, &str)] = &[
            ("foo-bar", "-", "_", "foo_bar"),
            ("hello", "el", "ip", "hippo"),
            ("hello", "a-y", "b-z", "ifmmp"),
            ("hello", "^l", "*", "**ll*"),
            ("hello", "lo", "", "he"),
            ("hello", "a-z", "A", "AAAAA"),
            ("a-b", "a-", "x", "xxb"),
            ("a^b", "^", "x", "axb"),
            ("a^b", "\\^a", "xy", "yxb"),
            ("日本語", "本", "x", "日x語"),
            ("abc", "", "x", "abc"),
            ("a-c", "-ac", "xyz", "yxz"),
            ("abc", "a\\-c", "xyz", "xbz"),
            ("hello", "el", "a-b", "habbo"),
            ("hello", "^el", "a-c", "cellc"),
            ("l", "ll", "ab", "b"),
            ("hello", "el", "^x", "h^xxo"),
        ];
        for &(s, from, to, want) in cases {
            let n = |x: &str| RString::new(&[x.as_bytes()], &[]);
            let out = unsafe {
                pleon_rt_str_tr(n(s), n(from), n(to), core::ptr::null(), core::ptr::null())
            };
            assert_eq!(text(out), want.as_bytes(), "{s:?}.tr({from:?}, {to:?})");
        }
    }

    #[test]
    fn tr_rejects_invalid_utf8_unless_binary() {
        let bad = b"a\xffb";
        assert!(matches!(
            tr_bytes(bad, b"a", b"b", false),
            Err(TrError::Utf8)
        ));
        assert!(matches!(
            tr_bytes(b"ab", b"\xff", b"b", false),
            Err(TrError::Utf8)
        ));
        assert_eq!(
            tr_bytes(bad, b"a", b"b", true).ok(),
            Some(b"b\xffb".to_vec())
        );
    }

    #[test]
    fn tr_table_matches_direct_mapping_on_long_receivers() {
        let long = "ab-c日本語^xyz ".repeat(64);
        let cases: &[(&str, &str)] = &[
            ("a-c", "A-C"),
            ("^a-c", "*"),
            ("a-cx", "xy"),
            ("aab", "xyz"),
            ("日a", "月"),
            ("^日", ""),
            ("a-z", ""),
            ("b", "日"),
        ];
        for &(from, to) in cases {
            let head: String = long.chars().take(30).collect();
            let short = tr_bytes(head.as_bytes(), from.as_bytes(), to.as_bytes(), false);
            let direct: String = head
                .chars()
                .flat_map(|c| {
                    tr_bytes(
                        c.to_string().as_bytes(),
                        from.as_bytes(),
                        to.as_bytes(),
                        false,
                    )
                    .ok()
                })
                .map(|v| String::from_utf8(v).unwrap())
                .collect();
            assert_eq!(String::from_utf8(short.ok().unwrap()).unwrap(), direct);
            let big = tr_bytes(long.as_bytes(), from.as_bytes(), to.as_bytes(), false).ok();
            let per_char: String = long
                .chars()
                .flat_map(|c| {
                    tr_bytes(
                        c.to_string().as_bytes(),
                        from.as_bytes(),
                        to.as_bytes(),
                        false,
                    )
                    .ok()
                })
                .map(|v| String::from_utf8(v).unwrap())
                .collect();
            assert_eq!(
                String::from_utf8(big.unwrap()).unwrap(),
                per_char,
                "{from} {to}"
            );
        }
    }

    #[test]
    fn sub_replaces_only_the_first_match() {
        let n = |x: &str| RString::new(&[x.as_bytes()], &[]);
        let out = unsafe {
            pleon_rt_str_sub(
                n("a-MODE-MODE"),
                n("MODE"),
                n("cpu"),
                core::ptr::null(),
                core::ptr::null(),
            )
        };
        assert_eq!(text(out), b"a-cpu-MODE");
    }

    #[test]
    fn append_restores_ascii_flag_for_a_scanned_ascii_operand() {
        let s = RString::new(&[b"ab"], &[]);
        let t = RString::new(&[b"cd"], &[]);
        unsafe {
            (*t).header.flags = (*t).header.flags & !FLAG_ASCII | FLAG_BINARY;
            pleon_rt_str_append(s, t, core::ptr::null(), core::ptr::null());
            assert_eq!(text(s), b"abcd");
            assert_ne!((*s).header.flags & FLAG_ASCII, 0);
            assert_eq!((*s).header.flags & FLAG_BINARY, 0);
            free(s);
        }
    }

    #[test]
    fn append_grows_an_owned_buffer_and_keeps_ascii_exact() {
        let s = RString::new(&[b"ab"], &[]);
        let t = RString::new(&["\u{e9}".as_bytes()], &[]);
        unsafe {
            pleon_rt_str_append(s, s, core::ptr::null(), core::ptr::null());
            assert_eq!(text(s), b"abab");
            assert!((*s).cap >= MIN_CAP);
            assert_ne!((*s).header.flags & FLAG_ASCII, 0);
            for _ in 0..10 {
                pleon_rt_str_append(s, s, core::ptr::null(), core::ptr::null());
            }
            assert_eq!(text(s).len(), 4 << 10);
            pleon_rt_str_append(s, t, core::ptr::null(), core::ptr::null());
            assert_eq!((*s).header.flags & FLAG_ASCII, 0);
            pleon_rt_str_append_cp(s, 0x3042, core::ptr::null(), core::ptr::null());
            assert!(text(s).ends_with("\u{e9}\u{3042}".as_bytes()));
            free(s);
        }
    }

    #[test]
    fn copies_of_static_bytes_share_them_until_written() {
        static BYTES: [u8; 3] = *b"lit";
        let lit = RString {
            header: Header {
                class_id: CLASS_STRING,
                flags: FLAG_STATIC | FLAG_FROZEN | FLAG_ASCII,
                class: core::ptr::null(),
            },
            len: 3,
            ptr: BYTES.as_ptr(),
            cap: 0,
        };
        unsafe {
            let s = pleon_rt_str_lit(&lit).cast_mut();
            assert_eq!((*s).ptr, BYTES.as_ptr());
            assert_eq!((*s).header.flags & FLAG_FROZEN, 0);
            assert_ne!((*s).header.flags & FLAG_SHARED, 0);
            pleon_rt_str_append_cp(s, i64::from(b'!'), core::ptr::null(), core::ptr::null());
            assert_eq!(text(s), b"lit!");
            assert_eq!(&BYTES, b"lit");
            assert_eq!((*s).header.flags & FLAG_SHARED, 0);
            let key = frozen_key(s, &[]);
            assert!(!core::ptr::eq(key, s));
            assert_ne!((*key).header.flags & FLAG_FROZEN, 0);
            assert!(core::ptr::eq(frozen_key(key, &[]), key));
            free(s);
        }
    }

    #[test]
    fn append_to_a_shared_copy_leaves_it_owned() {
        static BYTES: [u8; 3] = *b"lit";
        let lit = RString {
            header: Header {
                class_id: CLASS_STRING,
                flags: FLAG_STATIC | FLAG_FROZEN | FLAG_ASCII,
                class: core::ptr::null(),
            },
            len: 3,
            ptr: BYTES.as_ptr(),
            cap: 0,
        };
        unsafe {
            let s = pleon_rt_str_lit(&lit).cast_mut();
            assert_ne!((*s).header.flags & FLAG_SHARED, 0);
            pleon_rt_str_append(s, s, core::ptr::null(), core::ptr::null());
            assert_eq!((*s).header.flags & FLAG_SHARED, 0);
            free(s);
        }
    }

    #[test]
    fn cached_hashes_follow_copies_and_writes() {
        let hash = |b: &[u8]| pleon_abi::string_hash(b);
        static BYTES: [u8; 2] = *b"ab";
        let lit = RString {
            header: Header {
                class_id: CLASS_STRING,
                flags: FLAG_STATIC | FLAG_FROZEN | FLAG_ASCII,
                class: core::ptr::without_provenance(hash(b"ab") as usize),
            },
            len: 2,
            ptr: BYTES.as_ptr(),
            cap: 0,
        };
        unsafe {
            let s = pleon_rt_str_lit(&lit).cast_mut();
            assert_eq!(cached_hash(s), hash(b"ab"));
            assert_eq!(cached_hash(frozen_key(s, &[])), hash(b"ab"));
            pleon_rt_str_setbyte(s, 0, i64::from(b'x'), core::ptr::null(), core::ptr::null());
            assert_eq!(cached_hash(s), 0);
            cache_hash(s, hash(b"xb"));
            pleon_rt_str_append_cp(s, i64::from(b'!'), core::ptr::null(), core::ptr::null());
            assert_eq!(cached_hash(s), 0);
            assert_eq!(cached_hash(&EMPTY.0), hash(b""));
            free(s);
        }
    }
}
