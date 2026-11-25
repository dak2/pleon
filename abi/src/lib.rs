#![cfg_attr(not(test), no_std)]

#[repr(C)]
pub struct Header {
    pub class_id: u32,
    pub flags: u32,
    pub class: *const u32,
}

// Not assigned by the glue unit: core classes have fixed IDs.
pub const CLASS_STRING: u32 = 1;
pub const CLASS_ARRAY: u32 = 2;
pub const CLASS_INTEGER: u32 = 3;
// Not a table index: a symbol is a static `RString` with this class ID, one
// per name across units, so equal symbols are the same address.
pub const CLASS_SYMBOL: u32 = 4;
pub const CLASS_HASH: u32 = 5;
// Not a struct of its own: a range is an object of three i64 slots, `first`,
// `last` and the last value it holds, which is `last - 1` when it excludes `last`.
pub const CLASS_RANGE: u32 = 6;
pub const RANGE_SIZE: u32 = 40;
// Not structs of their own either: a closure is an object of its function
// pointer, then `self` when it uses it, then its captured cells; a cell is an
// object of one slot that holds a local the closure shares with its scope.
pub const CLASS_PROC: u32 = 7;
pub const CLOSURE_FN: u32 = 16;
pub const CLASS_CELL: u32 = 8;
// Not an Array: one word per element after the header, and the class
// descriptor lists, after the pointer slots, each element's kind.
pub const CLASS_TUPLE: u32 = 9;
// Not every Float: one in the flonum range lives in its tagged word.
pub const CLASS_FLOAT: u32 = 10;
// Not an object with ivars: the runtime keeps the fiber's stack and saved
// registers in its own layout.
pub const CLASS_FIBER: u32 = 11;
pub const FIRST_USER_CLASS: u32 = 16;

pub const FLAG_STATIC: u32 = 1;
pub const FLAG_ASCII: u32 = 2;
// Not 4: the collector's mark bit.
pub const FLAG_FROZEN: u32 = 8;
// Not owned: `ptr` is static bytes another String or a literal holds, so the
// first write copies them.
pub const FLAG_SHARED: u32 = 16;
// Not an `RInteger`: a `CLASS_INTEGER` object is a Bignum, which keeps its digits
// in the runtime's own layout.
pub const FLAG_BIG: u32 = 32;
// Not a separate encoding word: ASCII-8BIT is the only encoding besides UTF-8.
pub const FLAG_BINARY: u32 = 64;
// Not a class of its own: a Proc that `method` made, so `eql?` compares its
// function and receiver rather than its identity.
pub const FLAG_METHOD: u32 = 128;

pub const BIT_AND: i64 = 0;
pub const BIT_OR: i64 = 1;
pub const BIT_XOR: i64 = 2;

// Not a type descriptor per array: element types are monomorphized, so the
// kind is all `puts` and the collector need to walk the slots.
pub const ELEM_SHIFT: u32 = 8;
pub const ELEM_INT: u32 = 0;
pub const ELEM_BOOL: u32 = 1;
pub const ELEM_STRING: u32 = 2;
pub const ELEM_ARRAY: u32 = 3;
pub const ELEM_OBJECT: u32 = 4;
// Not a kind per union: GC and `puts` read the tag, and a nilable object's
// null is the tagged nil.
pub const ELEM_TAGGED: u32 = 5;
pub const ELEM_FLOAT: u32 = 6;

// Not a bitmap per array: no Float operation yields a signaling NaN, so this
// word is never a stored Float.
pub const HOLE_FLOAT: u64 = 0x7ff0_0000_0000_0001;

// Not 0 for every kind: a raw Float or Bool slot has no spare pattern there.
#[inline]
pub fn hole_word(elem: u32) -> Option<u64> {
    match elem {
        ELEM_TAGGED | ELEM_STRING | ELEM_ARRAY | ELEM_OBJECT => Some(TAG_NIL),
        ELEM_BOOL => Some(2),
        ELEM_FLOAT => Some(HOLE_FLOAT),
        _ => None,
    }
}

#[inline]
pub fn holds_objects(elem: u32) -> bool {
    matches!(elem, ELEM_STRING | ELEM_ARRAY | ELEM_OBJECT | ELEM_TAGGED)
}

// Not a field of `RArray`: compiled code reads its fields by offset. The
// slots `shift` dropped from the buffer's start, so `ptr - gap` is what the
// allocator returned.
pub const ARRAY_GAP_SHIFT: u32 = 16;
pub const ARRAY_GAP_MAX: u32 = 0xffff;

#[inline]
pub fn array_gap(flags: u32) -> usize {
    (flags >> ARRAY_GAP_SHIFT) as usize
}

pub const STRIP_BOTH: i64 = 0;
pub const STRIP_LEFT: i64 = 1;
pub const STRIP_RIGHT: i64 = 2;

pub const KEY_SHIFT: u32 = 16;
pub const KEY_INT: u32 = 0;
pub const KEY_SYMBOL: u32 = 1;
pub const KEY_STRING: u32 = 2;
pub const KEY_TUPLE: u32 = 3;
// Not `KEY_INT`: a tagged Integer, so a Bignum key hashes and
// compares by value.
pub const KEY_INTEGER: u32 = 4;
// Not one kind per key type: any tagged word, hashed and compared by what
// `eql?` and `hash` say for its class.
pub const KEY_VALUE: u32 = 5;

// Not packed by element size: one 8-byte slot per element keeps the layout
// independent of the element type, and each slot holds its value at its start.
pub const ELEM_SLOT: usize = 8;

// Not all of i64: a tagged fixnum is `(n << 1) | 1`, 63 bits as in CRuby.
pub const FIXNUM_MAX: i64 = (1 << 62) - 1;
pub const FIXNUM_MIN: i64 = -(1 << 62);

// Not CRuby's `Qnil`: nil is 0, so zeroed memory and a nil nullable
// pointer read as nil.
pub const TAG_NIL: u64 = 0;
pub const TAG_FALSE: u64 = 0x04;
pub const TAG_TRUE: u64 = 0x14;
pub const TAG_INT: u64 = 1;
// Not a pointer or Integer tag: the low two bits `10` mark a flonum, a Float
// whose exponent fits, stored rotated as in CRuby; +0.0 has its own word.
pub const TAG_FLONUM: u64 = 2;
pub const FLONUM_MASK: u64 = 3;
pub const FLONUM_ZERO: u64 = 0x8000_0000_0000_0002;

#[inline]
pub fn flonum(value: f64) -> Option<u64> {
    let bits = value.to_bits();
    let top = (bits >> 60) & 7;
    if bits != 0x3000_0000_0000_0000 && (top.wrapping_sub(3) & !1) == 0 {
        return Some((bits.rotate_left(3) & !1) | TAG_FLONUM);
    }
    (bits == 0).then_some(FLONUM_ZERO)
}

// Not for a heap Float: the caller checked the flonum tag.
#[inline]
pub fn from_flonum(word: u64) -> f64 {
    if word == FLONUM_ZERO {
        return 0.0;
    }
    let b63 = word >> 63;
    f64::from_bits(((2 - b63) | (word & !FLONUM_MASK)).rotate_right(3))
}

#[inline]
pub fn is_object(tagged: u64) -> bool {
    tagged & 7 == 0 && tagged != TAG_NIL
}

#[repr(C)]
pub struct RFloat {
    pub header: Header,
    pub value: f64,
}

// Not elements inline: `<<` grows the buffer, and the array must keep its address.
#[repr(C)]
pub struct RArray {
    pub header: Header,
    pub len: i64,
    pub cap: i64,
    pub ptr: *mut u64,
}

// Not `cap` before `ptr`: compiled code reads `len` and `ptr` by offset for
// every kind, and only an owned `malloc` buffer has a nonzero `cap`.
// Not a hash field of its own: a String has no class descriptor, so
// `header.class` holds its cached `string_hash` (0 = unknown) at no size cost.
#[repr(C)]
pub struct RString {
    pub header: Header,
    pub len: usize,
    pub ptr: *const u8,
    pub cap: usize,
}

const fn multiply_mix(x: u64, y: u64) -> u64 {
    let full = x as u128 * y as u128;
    (full as u64) ^ ((full >> 64) as u64)
}

const fn le64(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(*bytes.first_chunk::<8>().unwrap())
}

const fn le32(bytes: &[u8]) -> u64 {
    u32::from_le_bytes(*bytes.first_chunk::<4>().unwrap()) as u64
}

// Not rustc-hash's `FxHasher`: its default `std` feature, unified with the
// compiler's, would link std into the runtime.
// Not a plain fn: the runtime's static Strings carry their hash too.
#[inline]
pub const fn string_hash(bytes: &[u8]) -> u64 {
    const SEED1: u64 = 0x243f_6a88_85a3_08d3;
    const SEED2: u64 = 0x1319_8a2e_0370_7344;
    const NONZERO: u64 = 0xa409_3822_299f_31d0;
    let len = bytes.len();
    let (mut s0, mut s1) = (SEED1, SEED2);
    if len > 16 {
        let mut bulk = bytes.split_at(len - 1).0;
        while let Some((chunk, rest)) = bulk.split_first_chunk::<16>() {
            let t = multiply_mix(s0 ^ le64(chunk), NONZERO ^ le64(chunk.split_at(8).1));
            s0 = s1;
            s1 = t;
            bulk = rest;
        }
        s0 ^= le64(bytes.split_at(len - 16).1);
        s1 ^= le64(bytes.split_at(len - 8).1);
    } else if len >= 8 {
        s0 ^= le64(bytes);
        s1 ^= le64(bytes.split_at(len - 8).1);
    } else if len >= 4 {
        s0 ^= le32(bytes);
        s1 ^= le32(bytes.split_at(len - 4).1);
    } else if len > 0 {
        s0 ^= bytes[0] as u64;
        s1 ^= ((bytes[len - 1] as u64) << 8) | bytes[len / 2] as u64;
    }
    // Not `mix`: the multiply already folds high bits down, the rotate moves
    // the rest into the low bits the index uses.
    (multiply_mix(s0, s1) ^ len as u64).rotate_left(26)
}

#[repr(C)]
pub struct RHash {
    pub header: Header,
    pub len: i64,
    pub cap: i64,
    pub entries: *mut u64,
    pub index: *mut u64,
    pub slots: u64,
}

const _: () = {
    use core::mem::size_of;
    assert!(size_of::<Header>() == 16);
    assert!(size_of::<RString>() == 40);
    assert!(size_of::<RArray>() == 40);
    assert!(size_of::<RHash>() == 56);
    assert!(size_of::<exc::ExcKind>() == 24);
    assert!(RANGE_SIZE as usize == size_of::<Header>() + 3 * 8);
};

pub use exc::{EXC_KINDS, ExcKind};

// Not the IO state itself: a pointer to the runtime's, 0 once closed.
pub const IO_STATE_OFFSET: u32 = 16;

pub mod exc {
    pub const EXC_KINDS: [&str; 21] = [
        "RangeError",
        "ZeroDivisionError",
        "IndexError",
        "KeyError",
        "ArgumentError",
        "FloatDomainError",
        "Math::DomainError",
        "RuntimeError",
        "SystemExit",
        "NoMatchingPatternError",
        "NoMatchingPatternKeyError",
        "NoMethodError",
        "TypeError",
        "NameError",
        "FrozenError",
        "IOError",
        "SystemCallError",
        "Errno::ENOENT",
        "Errno::EACCES",
        "Errno::EISDIR",
        "FiberError",
    ];
    pub const KIND_RANGE: usize = 0;
    pub const KIND_ZERO_DIVISION: usize = 1;
    pub const KIND_INDEX: usize = 2;
    pub const KIND_KEY: usize = 3;
    pub const KIND_ARGUMENT: usize = 4;
    pub const KIND_FLOAT_DOMAIN: usize = 5;
    pub const KIND_MATH_DOMAIN: usize = 6;
    pub const KIND_RUNTIME: usize = 7;
    pub const KIND_SYSTEM_EXIT: usize = 8;
    pub const KIND_NO_MATCH: usize = 9;
    pub const KIND_NO_MATCH_KEY: usize = 10;
    pub const KIND_NO_METHOD: usize = 11;
    pub const KIND_TYPE: usize = 12;
    pub const KIND_NAME: usize = 13;
    pub const KIND_FROZEN: usize = 14;
    pub const KIND_IO: usize = 15;
    pub const KIND_SYSTEM_CALL: usize = 16;
    pub const KIND_ENOENT: usize = 17;
    pub const KIND_EACCES: usize = 18;
    pub const KIND_EISDIR: usize = 19;
    pub const KIND_FIBER: usize = 20;

    pub const MESSAGE_OFFSET: u32 = 16;
    pub const BACKTRACE_OFFSET: u32 = 24;
    pub const CAUSE_OFFSET: u32 = 32;
    pub const STATUS_OFFSET: u32 = 40;

    #[repr(C)]
    pub struct ExcKind {
        pub class_id: u64,
        pub size: u64,
        pub class: *const u32,
    }

    unsafe impl Sync for ExcKind {}
}

pub mod kernel {
    pub enum Bad {
        Invalid,
        Overflow,
    }
    use Bad::{Invalid, Overflow};

    pub fn parse(s: &[u8]) -> Result<i64, Bad> {
        let (neg, radix, digits) = split(s)?;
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

    pub fn split(s: &[u8]) -> Result<(bool, u32, &[u8]), Bad> {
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
        Ok((neg, radix, digits))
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flonum_round_trips_in_range_and_rejects_the_rest() {
        for x in [0.0, 1.0, -1.0, 0.04, -2.5, 1e70, -1e-70, 1e76] {
            let w = flonum(x).unwrap_or_else(|| panic!("{x} should be a flonum"));
            assert_eq!(w & FLONUM_MASK, TAG_FLONUM, "{x}");
            assert_eq!(from_flonum(w).to_bits(), x.to_bits(), "{x}");
        }
        for x in [-0.0, 1e78, 1e-78, f64::MAX, f64::INFINITY, f64::NAN] {
            assert_eq!(flonum(x), None, "{x} should be boxed");
        }
    }
}
