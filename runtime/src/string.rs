use alloc::alloc::Layout;

use crate::exc::{KIND_FROZEN, KIND_RANGE, raise_kind};
use crate::prelude::*;
use crate::{
    CLASS_STRING, FLAG_ASCII, FLAG_FROZEN, FLAG_SHARED, FLAG_STATIC, Header, NativeFrame, RString,
    Site, StringObj, capacity_overflow, gc,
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
