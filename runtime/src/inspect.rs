use core::fmt::Write as _;

use crate::prelude::*;
use crate::string::joined_binary;
use crate::{
    ByteSink, CLASS_ARRAY, CLASS_FLOAT, CLASS_HASH, CLASS_INTEGER, CLASS_PROC, CLASS_RANGE,
    CLASS_STRING, CLASS_SYMBOL, CLASS_TUPLE, ELEM_ARRAY, ELEM_BOOL, ELEM_FLOAT, ELEM_INT,
    ELEM_OBJECT, ELEM_SHIFT, ELEM_STRING, ELEM_TAGGED, FLONUM_MASK, Header, KEY_INTEGER, KEY_SHIFT,
    KEY_TUPLE, KEY_VALUE, RArray, RFloat, RHash, RString, StringObj, TAG_FALSE, TAG_FLONUM,
    TAG_INT, TAG_NIL, TAG_TRUE, format_float, from_flonum,
};
use crate::{FLAG_ASCII, StrBuf, pleon_rt_strbuf_push_str};

const INITIAL_CAPACITY: usize = 64;

/// # Safety
/// `obj` must be null or a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_inspect_obj(obj: *const Header) -> *mut RString {
    let mut out = Vec::with_capacity(INITIAL_CAPACITY);
    // SAFETY: the caller passes a live object or null.
    unsafe { object(&mut out, obj) };
    RString::new(&[&out], &[])
}

/// # Safety
/// `value` must be a tagged value of a live member.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_inspect_tagged(value: u64) -> *mut RString {
    let mut out = Vec::with_capacity(INITIAL_CAPACITY);
    // SAFETY: the caller passes a tagged value.
    unsafe { tagged(&mut out, value) };
    RString::new(&[&out], &[])
}

/// # Safety
/// `value` must be a tagged value of a live member.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_to_s_tagged(value: u64) -> *mut RString {
    match value {
        TAG_NIL => return RString::new(&[], &[]),
        TAG_FALSE => return RString::new(&[b"false"], &[]),
        TAG_TRUE => return RString::new(&[b"true"], &[]),
        v if v & TAG_INT != 0 => return crate::pleon_rt_int_to_s(v as i64 >> 1),
        v if v & FLONUM_MASK == TAG_FLONUM => return crate::pleon_rt_float_to_s(from_flonum(v)),
        v if v & FLONUM_MASK == 0 => {
            let obj = v as usize as *const Header;
            // SAFETY: any other word with clear tag bits is a live object.
            unsafe {
                match (*obj).class_id {
                    // Not a copy: `String#to_s` gives the receiver itself.
                    CLASS_STRING => return obj.cast_mut().cast(),
                    CLASS_SYMBOL => return RString::new(&[RString::bytes(obj.cast())], &[obj]),
                    CLASS_INTEGER => return crate::bignum::pleon_rt_int_to_s_tagged(v),
                    CLASS_FLOAT => {
                        return crate::pleon_rt_float_to_s((*obj.cast::<RFloat>()).value);
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    // Not apart from `inspect`: an Array prints the same both ways.
    // SAFETY: the caller passes a tagged value.
    unsafe { pleon_rt_inspect_tagged(value) }
}

/// # Safety
/// `buf` must come from `pleon_rt_strbuf_new` and not be finished; `value` as
/// for `pleon_rt_to_s_tagged`.
// Not a call that collects or raises: compiled code roots nothing across it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_strbuf_push_tagged(buf: *mut StrBuf, value: u64) {
    match value {
        TAG_NIL => return,
        TAG_FALSE | TAG_TRUE => {}
        v if v & FLONUM_MASK == 0 => {
            let obj = v as usize as *const Header;
            // SAFETY: any other word with clear tag bits is a live object,
            // and the caller passes a live builder.
            unsafe {
                if matches!((*obj).class_id, CLASS_STRING | CLASS_SYMBOL) {
                    return pleon_rt_strbuf_push_str(buf, obj.cast());
                }
            }
        }
        _ => {}
    }
    // SAFETY: the caller passes a live builder and a tagged value.
    unsafe {
        let StrBuf(bytes, flags) = &mut *buf;
        let start = bytes.len();
        tagged(bytes, value);
        let (have, added) = bytes.split_at(start);
        let ascii = if added.is_ascii() { FLAG_ASCII } else { 0 };
        *flags = joined_binary(*flags, have, ascii, added);
    }
}

// SAFETY: `word` must hold a value of element kind `elem`.
unsafe fn word(out: &mut Vec<u8>, word: u64, elem: u32) {
    // Not a value: a store past the end padded the slot with nil.
    if pleon_abi::hole_word(elem) == Some(word) {
        out.extend_from_slice(b"nil");
        return;
    }
    match elem {
        ELEM_INT => out.extend_from_slice(itoa::Buffer::new().format(word as i64).as_bytes()),
        ELEM_BOOL => out.extend_from_slice(if word as u8 != 0 { b"true" } else { b"false" }),
        ELEM_FLOAT => out.extend_from_slice(format_float(f64::from_bits(word)).as_bytes()),
        // SAFETY: the slot holds a tagged value, or a live object or nil.
        ELEM_TAGGED => unsafe { tagged(out, word) },
        ELEM_STRING | ELEM_ARRAY | ELEM_OBJECT => unsafe {
            object(out, word as usize as *const Header)
        },
        e => unreachable!("element kind {e}"),
    }
}

// SAFETY: `value` must be a tagged value of a live member.
pub(crate) unsafe fn tagged(out: &mut Vec<u8>, value: u64) {
    match value {
        TAG_NIL => out.extend_from_slice(b"nil"),
        TAG_FALSE => out.extend_from_slice(b"false"),
        TAG_TRUE => out.extend_from_slice(b"true"),
        v if v & TAG_INT != 0 => {
            out.extend_from_slice(itoa::Buffer::new().format(v as i64 >> 1).as_bytes());
        }
        v if v & FLONUM_MASK == TAG_FLONUM => {
            out.extend_from_slice(format_float(from_flonum(v)).as_bytes());
        }
        // SAFETY: any other word is a live object.
        v => unsafe { object(out, v as usize as *const Header) },
    }
}

// SAFETY: `obj` must be null or a live object.
pub(crate) unsafe fn object(out: &mut Vec<u8>, obj: *const Header) {
    if obj.is_null() {
        out.extend_from_slice(b"nil");
        return;
    }
    // SAFETY: `obj` is live, and its class ID says what follows the header.
    unsafe {
        match (*obj).class_id {
            CLASS_STRING => rstring(out, obj.cast()),
            CLASS_SYMBOL => symbol(out, RString::bytes(obj.cast())),
            CLASS_INTEGER => {
                debug_assert!(crate::bignum::is_big(obj));
                crate::bignum::write_decimal(out, obj as usize as u64);
            }
            CLASS_FLOAT => {
                out.extend_from_slice(format_float((*obj.cast::<RFloat>()).value).as_bytes());
            }
            CLASS_ARRAY => array(out, obj.cast()),
            CLASS_HASH => hash(out, obj.cast()),
            CLASS_RANGE => {
                let slots = obj.add(1).cast::<u64>();
                let (first, last, held) = (*slots, *slots.add(1), *slots.add(2));
                crate::bignum::write_decimal(out, first);
                out.extend_from_slice(if held == last { b".." } else { b"..." });
                crate::bignum::write_decimal(out, last);
            }
            CLASS_TUPLE => {
                let kinds = crate::hash::tuple_kinds(obj);
                let slots = obj.add(1).cast::<u64>();
                out.push(b'[');
                for (i, &kind) in kinds.iter().enumerate() {
                    if i > 0 {
                        out.extend_from_slice(b", ");
                    }
                    word(out, *slots.add(i), kind);
                }
                out.push(b']');
            }
            CLASS_PROC => {
                let _ = write!(ByteSink(out), "#<Proc:0x{:016x} (lambda)>", obj as usize);
            }
            c => {
                let _ = write!(
                    ByteSink(out),
                    "#<{}:0x{:016x}>",
                    crate::class_name(c),
                    obj as usize
                );
            }
        }
    }
}

// SAFETY: `arr` must be a live array.
unsafe fn array(out: &mut Vec<u8>, arr: *const RArray) {
    // SAFETY: the caller passes a live array, whose `ptr` covers `len` slots.
    unsafe {
        let elem = ((*arr).header.flags >> ELEM_SHIFT) & 0xff;
        let slots = core::slice::from_raw_parts((*arr).ptr, (*arr).len as usize);
        out.push(b'[');
        for (i, &slot) in slots.iter().enumerate() {
            if i > 0 {
                out.extend_from_slice(b", ");
            }
            word(out, slot, elem);
        }
        out.push(b']');
    }
}

/// # Safety
/// `h` must be a live hash with symbol keys and `keys` a live Array.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_inspect_rest(
    h: *const RHash,
    keys: *const RArray,
) -> *mut RString {
    let mut out = Vec::new();
    // SAFETY: the caller passes a live array of symbols.
    unsafe {
        let skip = core::slice::from_raw_parts((*keys).ptr.cast::<u64>(), (*keys).len as usize);
        hash_without(&mut out, h, skip);
    }
    RString::new(&[&out], &[])
}

// SAFETY: `h` must be a live hash.
unsafe fn hash(out: &mut Vec<u8>, h: *const RHash) {
    // SAFETY: as the caller's.
    unsafe { hash_without(out, h, &[]) }
}

// SAFETY: `h` must be a live hash.
unsafe fn hash_without(out: &mut Vec<u8>, h: *const RHash, skip: &[u64]) {
    // SAFETY: the caller passes a live hash, whose entries cover `len` pairs.
    unsafe {
        let flags = (*h).header.flags;
        let (key, elem) = ((flags >> KEY_SHIFT) & 0xff, (flags >> ELEM_SHIFT) & 0xff);
        // Not sliced when empty: `entries` is null until something is reserved.
        let entries: &[u64] = match (*h).len as usize {
            0 => &[],
            len => core::slice::from_raw_parts((*h).entries, 2 * len),
        };
        out.push(b'{');
        let pairs = entries.chunks_exact(2).filter(|p| !skip.contains(&p[0]));
        for (i, pair) in pairs.enumerate() {
            if i > 0 {
                out.extend_from_slice(b", ");
            }
            let k = pair[0] as usize as *const RString;
            match key {
                KEY_INTEGER => {
                    word(out, pair[0], ELEM_TAGGED);
                    out.extend_from_slice(b" => ");
                }
                KEY_TUPLE => {
                    object(out, k.cast());
                    out.extend_from_slice(b" => ");
                }
                KEY_VALUE if !crate::is_object(pair[0]) || (*k).header.class_id != CLASS_SYMBOL => {
                    word(out, pair[0], ELEM_TAGGED);
                    out.extend_from_slice(b" => ");
                }
                _ if (*k).header.class_id == CLASS_SYMBOL => {
                    let name = RString::bytes(k);
                    if simple_label(name) {
                        out.extend_from_slice(name);
                    } else {
                        string(out, name);
                    }
                    out.extend_from_slice(b": ");
                }
                _ => {
                    rstring(out, k);
                    out.extend_from_slice(b" => ");
                }
            }
            word(out, pair[1], elem);
        }
        out.push(b'}');
    }
}

pub(crate) unsafe fn rstring(out: &mut Vec<u8>, s: *const RString) {
    unsafe {
        let bytes = RString::bytes(s);
        if (*s).header.flags & crate::FLAG_BINARY != 0 {
            binary(out, bytes);
        } else {
            string(out, bytes);
        }
    }
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

fn push_hex(out: &mut Vec<u8>, b: u8) {
    out.extend_from_slice(&[
        b'\\',
        b'x',
        HEX[usize::from(b >> 4)],
        HEX[usize::from(b & 15)],
    ]);
}

fn binary(out: &mut Vec<u8>, bytes: &[u8]) {
    out.reserve(bytes.len() + 2);
    out.push(b'"');
    let mut run = 0;
    for (at, &b) in bytes.iter().enumerate() {
        let escape: &[u8] = match b {
            b'"' => b"\\\"",
            b'\\' => b"\\\\",
            b'\n' => b"\\n",
            b'\r' => b"\\r",
            b'\t' => b"\\t",
            0x0c => b"\\f",
            0x0b => b"\\v",
            0x08 => b"\\b",
            0x07 => b"\\a",
            0x1b => b"\\e",
            b'#' if matches!(bytes.get(at + 1), Some(b'{' | b'$' | b'@')) => b"\\#",
            b' '..=b'~' => continue,
            _ => {
                out.extend_from_slice(&bytes[run..at]);
                push_hex(out, b);
                run = at + 1;
                continue;
            }
        };
        out.extend_from_slice(&bytes[run..at]);
        out.extend_from_slice(escape);
        run = at + 1;
    }
    out.extend_from_slice(&bytes[run..]);
    out.push(b'"');
}

pub(crate) fn string(out: &mut Vec<u8>, bytes: &[u8]) {
    out.push(b'"');
    let mut rest = bytes;
    while !rest.is_empty() {
        let (valid, bad) = match core::str::from_utf8(rest) {
            Ok(s) => (s, &[][..]),
            Err(e) => {
                let (ok, tail) = rest.split_at(e.valid_up_to());
                let n = e.error_len().unwrap_or(tail.len());
                // SAFETY: `valid_up_to` bytes are valid UTF-8.
                (unsafe { core::str::from_utf8_unchecked(ok) }, &tail[..n])
            }
        };
        let mut run = 0;
        let mut chars = valid.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            let escape: &[u8] = match c {
                '"' => b"\\\"",
                '\\' => b"\\\\",
                '\n' => b"\\n",
                '\r' => b"\\r",
                '\t' => b"\\t",
                '\x0c' => b"\\f",
                '\x0b' => b"\\v",
                '\x08' => b"\\b",
                '\x07' => b"\\a",
                '\x1b' => b"\\e",
                '#' if matches!(chars.peek(), Some((_, '{' | '$' | '@'))) => b"\\#",
                c if c.is_control() => {
                    out.extend_from_slice(&valid.as_bytes()[run..at]);
                    let _ = write!(ByteSink(out), "\\u{:04X}", c as u32);
                    run = at + c.len_utf8();
                    continue;
                }
                _ => continue,
            };
            out.extend_from_slice(&valid.as_bytes()[run..at]);
            out.extend_from_slice(escape);
            run = at + c.len_utf8();
        }
        out.extend_from_slice(&valid.as_bytes()[run..]);
        for &b in bad {
            push_hex(out, b);
        }
        rest = &rest[valid.len() + bad.len()..];
    }
    out.push(b'"');
}

fn symbol(out: &mut Vec<u8>, name: &[u8]) {
    out.push(b':');
    if plain_symbol(name) {
        out.extend_from_slice(name);
    } else {
        string(out, name);
    }
}

fn ident(name: &[u8]) -> bool {
    let start = |b: u8| b == b'_' || b.is_ascii_alphabetic() || b >= 0x80;
    let rest = |b: u8| start(b) || b.is_ascii_digit();
    matches!(name.first(), Some(&b) if start(b)) && name[1..].iter().all(|&b| rest(b))
}

fn plain_symbol(name: &[u8]) -> bool {
    const OPERATORS: [&[u8]; 28] = [
        b"+", b"-", b"*", b"/", b"%", b"**", b"==", b"!=", b"<", b">", b"<=", b">=", b"<=>",
        b"===", b"=~", b"!~", b"!", b"[]", b"[]=", b"<<", b">>", b"&", b"|", b"^", b"~", b"+@",
        b"-@", b"`",
    ];
    if !name
        .first()
        .is_some_and(|&b| b.is_ascii_alphabetic() || b == b'_')
        && OPERATORS.contains(&name)
    {
        return true;
    }
    let body = match name {
        [b'@', b'@', rest @ ..] | [b'@', rest @ ..] | [b'$', rest @ ..] => {
            return ident(rest);
        }
        [rest @ .., b'?' | b'!' | b'='] => rest,
        _ => name,
    };
    ident(body)
}

fn simple_label(name: &[u8]) -> bool {
    let body = match name {
        [rest @ .., b'?' | b'!'] => rest,
        _ => name,
    };
    ident(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(bytes: &[u8]) -> String {
        let mut out = Vec::with_capacity(INITIAL_CAPACITY);
        string(&mut out, bytes);
        String::from_utf8(out).unwrap()
    }

    fn sym(name: &str) -> String {
        let mut out = Vec::with_capacity(INITIAL_CAPACITY);
        symbol(&mut out, name.as_bytes());
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn strings_escape_as_cruby_does() {
        assert_eq!(s(b"a\x01b\x7f\x1b\t\"\\"), r#""a\u0001b\u007F\e\t\"\\""#);
        assert_eq!(s(b"#{x}#$y#@z#"), r#""\#{x}\#$y\#@z#""#);
        assert_eq!(s(b"\xff"), r#""\xFF""#);
        let mut out = Vec::new();
        binary(&mut out, b"\0\x7f\xe3\x81\x82#{a}\n");
        assert_eq!(out, br#""\x00\x7F\xE3\x81\x82\#{a}\n""#);
        assert_eq!(
            s("\u{3042}\0\x0b\x0c\x07\x08\r\n".as_bytes()),
            r#""あ\u0000\v\f\a\b\r\n""#
        );
    }

    #[test]
    fn symbols_print_bare_unless_quoting_is_needed() {
        for name in [
            "foo", "foo?", "+", "[]=", "@iv", "$g", "A", "a=", "foo!", "<=>", "!", "-@",
        ] {
            assert_eq!(sym(name), format!(":{name}"));
        }
        assert_eq!(sym("foo bar"), r#":"foo bar""#);
        assert_eq!(sym("9a"), r#":"9a""#);
    }

    #[test]
    fn builder_takes_tagged_values_as_to_s_would() {
        let wide = RString::new(&["\u{e7}".as_bytes()], &[]);
        let bytes = RString::new(&[b"\xff"], &[]);
        // SAFETY: every value is live, and each builder is finished once.
        unsafe {
            (*bytes).header.flags |= crate::FLAG_BINARY;
            let build = |values: &[u64]| {
                let buf = crate::pleon_rt_strbuf_new(0);
                for &v in values {
                    pleon_rt_strbuf_push_tagged(buf, v);
                }
                let s = crate::pleon_rt_strbuf_finish(buf);
                let flags = (*s).header.flags & (crate::FLAG_ASCII | crate::FLAG_BINARY);
                (RString::bytes(s).to_vec(), flags)
            };
            let int = (-7i64 << 1 | 1) as u64;
            assert_eq!(
                build(&[TAG_NIL, TAG_TRUE, TAG_FALSE, int, TAG_NIL]),
                (b"truefalse-7".to_vec(), crate::FLAG_ASCII)
            );
            assert_eq!(build(&[wide as u64, int]), (b"\xc3\xa7-7".to_vec(), 0));
            assert_eq!(
                build(&[TAG_NIL, bytes as u64, int]),
                (b"\xff-7".to_vec(), crate::FLAG_BINARY)
            );
            let arr = crate::pleon_rt_array_new(1, ELEM_STRING as _);
            *(*arr).ptr = wide as u64;
            assert_eq!(build(&[arr as u64]), ("[\"\u{e7}\"]".into(), 0));
        }
    }

    #[test]
    fn to_s_of_a_number_or_bool_is_its_inspect() {
        let fixnum = |n: i64| (n << 1 | 1) as u64;
        let big = crate::bignum::pleon_rt_int_from_i64(i64::MAX);
        let boxed = crate::pleon_rt_box_float(1e300) as u64;
        for (value, want) in [
            (TAG_TRUE, "true"),
            (TAG_FALSE, "false"),
            (fixnum(0), "0"),
            (fixnum(-7), "-7"),
            (pleon_abi::flonum(1.5).unwrap(), "1.5"),
            (pleon_abi::flonum(0.0).unwrap(), "0.0"),
            (big, "9223372036854775807"),
            (boxed, "1.0e+300"),
        ] {
            // SAFETY: every value is live.
            unsafe {
                let s = pleon_rt_to_s_tagged(value);
                let same = pleon_rt_inspect_tagged(value);
                assert_eq!(RString::bytes(s), want.as_bytes());
                assert_eq!((*s).header.flags, (*same).header.flags, "{want}");
            }
        }
    }

    #[test]
    fn empty_hashes_without_entries_inspect() {
        let empty = crate::hash::pleon_rt_hash_new(0, 0);
        // SAFETY: both hashes are live.
        unsafe {
            for h in [empty, crate::hash::pleon_rt_hash_dup(empty, 0)] {
                let mut out = Vec::new();
                hash(&mut out, h);
                assert_eq!(out, b"{}");
            }
        }
    }
}
