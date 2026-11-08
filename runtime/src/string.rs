use alloc::alloc::Layout;

use pleon_abi::{STRIP_LEFT, STRIP_RIGHT};

use crate::exc::{KIND_ARGUMENT, KIND_FROZEN, KIND_INDEX, KIND_RANGE, raise_kind};
use crate::prelude::*;
use crate::{
    CLASS_STRING, ELEM_INT, FLAG_ASCII, FLAG_FROZEN, FLAG_SHARED, FLAG_STATIC, Header, NativeFrame,
    RString, Site, StringObj, capacity_overflow, gc,
};

const MIN_CAP: usize = 16;

// Not tracing a source: `ptr` is only ever static bytes, which never move or die.
fn shared(ptr: *const u8, len: usize, flags: u32, pins: &[*const Header]) -> *mut RString {
    let obj = gc::alloc(Layout::new::<RString>(), false, pins)
        .as_ptr()
        .cast::<RString>();
    unsafe {
        obj.write(RString {
            header: Header {
                class_id: CLASS_STRING,
                flags: flags & FLAG_ASCII | FLAG_SHARED,
                class: core::ptr::null(),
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
            return shared((*s).ptr, (*s).len, (*s).header.flags, pins);
        }
        let mut all: SmallPins = SmallPins::new();
        all.extend_from_slice(pins);
        all.push(s.cast());
        let copy = RString::new(&[RString::bytes(s)], &all);
        (*copy).header.flags = (*copy).header.flags & !FLAG_ASCII | (*s).header.flags & FLAG_ASCII;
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
        shared((*s).ptr, (*s).len, (*s).header.flags, pins)
    }
}

/// # Safety
/// `s` must be a live String or symbol.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_dup(s: *const RString) -> *mut RString {
    unsafe { copy(s) }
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
    crate::inspect::string(&mut shown, unsafe { RString::bytes(s) });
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
        reserve(s, n);
        // Not `t.ptr` read before `reserve`: for `s << s` the buffer moved.
        push(s, (*t).ptr, n);
        (*s).header.flags &= (*t).header.flags | !FLAG_ASCII;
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
    let Some(c) = u32::try_from(cp).ok().filter(|&c| c <= 0x10ffff) else {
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
        let bytes = c.encode_utf8(&mut utf8).as_bytes();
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
        class: core::ptr::null(),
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
        let ascii = (*s).header.flags & FLAG_ASCII != 0;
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
            [b] if b.is_ascii() => return &crate::kernel::CHARS.0[*b as usize],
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
            return shared(ptr, to - from, flags, pins);
        }
        let mut all: SmallPins = SmallPins::new();
        all.extend_from_slice(pins);
        all.push(s.cast());
        let copy = RString::new(&[&RString::bytes(s)[from..to]], &all);
        if flags & FLAG_ASCII != 0 {
            (*copy).header.flags |= FLAG_ASCII;
        }
        copy
    }
}

pub(crate) fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

unsafe fn lead_count(s: *const RString, upto: usize) -> usize {
    unsafe {
        let bytes = RString::bytes(s);
        if (*s).header.flags & FLAG_ASCII != 0 {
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
        let ascii = (*s).header.flags & FLAG_ASCII != 0;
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
                let mut from = 0;
                for at in 1..=bytes.len() {
                    if at == bytes.len() || bytes[at] & 0xc0 != 0x80 {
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
/// `s` must be a live String; `site` and `frame` as for `raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_to_i(
    s: *const RString,
    site: *const Site,
    frame: *const NativeFrame,
) -> i64 {
    let bytes = unsafe { RString::bytes(s) };
    let mut at = 0;
    while at < bytes.len() && is_space(bytes[at]) {
        at += 1;
    }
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
    let mut n: i64 = 0;
    let mut digit_before = false;
    while let Some(&b) = bytes.get(at) {
        let d = match b {
            b'0'..=b'9' => i64::from(b - b'0'),
            // Not two in a row, nor first: CRuby stops the number there.
            b'_' if digit_before && bytes.get(at + 1).is_some_and(u8::is_ascii_digit) => {
                at += 1;
                continue;
            }
            _ => break,
        };
        // Not negated at the end: `i64::MIN` has no positive twin.
        let next = n.checked_mul(10).and_then(|m| {
            if neg {
                m.checked_sub(d)
            } else {
                m.checked_add(d)
            }
        });
        match next {
            Some(v) => n = v,
            None => {
                unsafe { raise_kind(site, frame, KIND_RANGE, format_args!("integer overflow")) };
                return 0;
            }
        }
        digit_before = true;
        at += 1;
    }
    n
}

/// # Safety
/// `s` and `t` must be live Strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_affix(s: *const RString, t: *const RString, end: i64) -> u8 {
    let (bytes, affix) = unsafe { (RString::bytes(s), RString::bytes(t)) };
    let lead = |b: Option<&u8>| b.is_none_or(|&b| b & 0xc0 != 0x80);
    // Not a match that splits a character: CRuby compares whole characters.
    u8::from(match end {
        0 => bytes.starts_with(affix) && lead(bytes.get(affix.len())),
        _ => bytes.ends_with(affix) && lead(bytes.get(bytes.len() - affix.len())),
    })
}

/// # Safety
/// `s` must be a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_bytes(s: *const RString) -> *mut crate::RArray {
    unsafe {
        let len = (*s).len;
        let arr = crate::array_pinned(len as i64, i64::from(ELEM_INT), &[s.cast()]);
        let bytes = RString::bytes(s);
        let slots = core::slice::from_raw_parts_mut((*arr).ptr, len);
        for (slot, &b) in slots.iter_mut().zip(bytes) {
            *slot = u64::from(b);
        }
        (*arr).len = len as i64;
        arr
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
        let out = RString::new(&[], &[s.cast()]);
        if total > 0 {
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
    unsafe { RString::bytes(a).cmp(RString::bytes(b)) as i64 }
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
}
