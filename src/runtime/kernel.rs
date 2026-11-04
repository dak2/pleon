use std::os::unix::ffi::OsStrExt;
use std::sync::atomic::{AtomicPtr, Ordering};

use crate::exc::{KIND_ARGUMENT, KIND_RANGE, raise_kind};
use crate::{
    CLASS_INTEGER, ELEM_STRING, Header, NativeFrame, RArray, RInteger, RString, Site, TAG_INT,
    array_with_capacity,
};

// Not rebuilt per read: `ARGV` is one array, and `ARGV.shift` must stick.
// Not mangled: compiled code loads it, since its address never changes.
#[unsafe(export_name = "pleon_argv")]
pub static ARGV: AtomicPtr<RArray> = AtomicPtr::new(std::ptr::null_mut());

pub fn roots(mut mark: impl FnMut(*mut Header)) {
    let argv = ARGV.load(Ordering::Relaxed);
    if !argv.is_null() {
        mark(argv.cast());
    }
}

// Not from `main`'s arguments: std reads them on both glibc and macOS even
// when the program's `main` is not Rust's.
pub fn init() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let arr = array_with_capacity(args.len() as i64, i64::from(ELEM_STRING));
    // Not stored last: `RString::new` can collect, and `arr` must be reachable.
    ARGV.store(arr, Ordering::Relaxed);
    for (i, arg) in args.iter().enumerate() {
        let s = RString::new(&[arg.as_bytes()], &[]);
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

pub enum Bad {
    Invalid,
    Overflow,
}
use Bad::{Invalid, Overflow};

pub fn parse(s: &[u8]) -> Result<i64, Bad> {
    let s = s.trim_ascii();
    let (neg, s) = match s.split_first() {
        Some((b'-', rest)) => (true, rest),
        Some((b'+', rest)) => (false, rest),
        _ => (false, s),
    };
    let (radix, digits) = match s {
        [b'0', b'b' | b'B', rest @ ..] => (2, rest),
        [b'0', b'o' | b'O', rest @ ..] => (8, rest),
        [b'0', b'd' | b'D', rest @ ..] => (10, rest),
        [b'0', b'x' | b'X', rest @ ..] => (16, rest),
        [b'0', b'_', ..] | [b'0', b'0'..=b'9', ..] => (8, &s[1..]),
        _ => (10, s),
    };
    let leading_underscore = radix == 8 && s.get(1) == Some(&b'_');
    let digits = if leading_underscore {
        &digits[1..]
    } else {
        digits
    };
    if digits.is_empty() || digits[0] == b'_' || digits[digits.len() - 1] == b'_' {
        return Err(Invalid);
    }
    let mut n: i64 = 0;
    let mut last_underscore = false;
    let mut overflow = false;
    for &b in digits {
        if b == b'_' {
            if last_underscore {
                return Err(Invalid);
            }
            last_underscore = true;
            continue;
        }
        last_underscore = false;
        let d = match (b as char).to_digit(radix) {
            Some(d) => i64::from(d),
            None => return Err(Invalid),
        };
        // Not negated at the end: `i64::MIN` has no positive twin.
        let step = n.checked_mul(i64::from(radix));
        let next = step.and_then(|m| {
            if neg {
                m.checked_sub(d)
            } else {
                m.checked_add(d)
            }
        });
        match next {
            Some(v) => n = v,
            None => overflow = true,
        }
    }
    if overflow { Err(Overflow) } else { Ok(n) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(s: &str) -> i64 {
        match parse(s.as_bytes()) {
            Ok(n) => n,
            Err(_) => panic!("{s:?} should parse"),
        }
    }

    fn invalid(s: &str) -> bool {
        matches!(parse(s.as_bytes()), Err(Invalid))
    }

    #[test]
    fn integer_parses_what_cruby_accepts() {
        assert_eq!(ok("12"), 12);
        assert_eq!(ok("  -12\n"), -12);
        assert_eq!(ok("+1_000"), 1000);
        assert_eq!(ok("0x1f"), 31);
        assert_eq!(ok("0b101"), 5);
        assert_eq!(ok("0o17"), 15);
        assert_eq!(ok("017"), 15);
        assert_eq!(ok("0_17"), 15);
        assert_eq!(ok("0d19"), 19);
        assert_eq!(ok("0"), 0);
        assert_eq!(ok("-9223372036854775808"), i64::MIN);
        assert!(matches!(parse(b"9223372036854775808"), Err(Overflow)));
        for bad in [
            "", " ", "abc", "1__0", "_1", "1_", "12a", "0x", "09", "1 2", "--1", "1\0",
        ] {
            assert!(invalid(bad), "{bad:?} should be invalid");
        }
    }
}
