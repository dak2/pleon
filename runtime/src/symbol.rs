use core::cell::UnsafeCell;

use crate::prelude::*;
use crate::{CLASS_SYMBOL, FLAG_ASCII, FLAG_FROZEN, FLAG_STATIC, Header, RString, StringObj};

// Not a table the runtime builds from units: the glue lists every symbol the
// program names, so `to_sym` finds the same object a literal does.
#[cfg(not(test))]
unsafe extern "C" {
    static pleon_syms: [usize; 0];
    static pleon_sym_count: u64;
}

#[cfg(test)]
#[unsafe(no_mangle)]
static pleon_syms: [usize; 0] = [];
#[cfg(test)]
#[unsafe(no_mangle)]
static pleon_sym_count: u64 = 0;

fn named() -> &'static [*const RString] {
    // SAFETY: the glue emits `pleon_sym_count` pointers to static symbols.
    unsafe {
        core::slice::from_raw_parts(
            core::ptr::addr_of!(pleon_syms).cast::<*const RString>(),
            pleon_sym_count as usize,
        )
    }
}

struct Made(UnsafeCell<(Vec<*const RString>, usize)>);

// SAFETY: generated programs are single-threaded.
unsafe impl Sync for Made {}

static MADE: Made = Made(UnsafeCell::new((Vec::new(), 0)));

/// # Safety
/// Every non-null slot is a live symbol.
unsafe fn probe(slots: &[*const RString], hash: u64, bytes: &[u8]) -> usize {
    let mask = slots.len() - 1;
    let mut i = hash as usize & mask;
    // SAFETY: the caller guarantees the slots are live symbols.
    unsafe {
        while !slots[i].is_null() && RString::bytes(slots[i]) != bytes {
            i = (i + 1) & mask;
        }
    }
    i
}

/// `String#to_sym`.
///
/// # Safety
/// `s` must be a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_str_to_sym(s: *const RString) -> *const RString {
    // SAFETY: the caller passes a live string; symbols are static.
    unsafe {
        let bytes = RString::bytes(s);
        if let Ok(i) = named().binary_search_by(|p| RString::bytes(*p).cmp(bytes)) {
            return named()[i];
        }
        let hash = pleon_abi::string_hash(bytes);
        // SAFETY: the program is single-threaded and no caller re-enters.
        let (made, len) = &mut *MADE.0.get();
        if !made.is_empty() {
            let found = made[probe(made, hash, bytes)];
            if !found.is_null() {
                return found;
            }
        }
        // Not in the collector's heap: a Symbol lives as long as the program,
        // as a literal one does.
        let buf: &'static [u8] = Box::leak(bytes.to_vec().into_boxed_slice());
        let ascii = if buf.is_ascii() { FLAG_ASCII } else { 0 };
        let sym: &'static RString = Box::leak(Box::new(RString {
            header: Header {
                class_id: CLASS_SYMBOL,
                flags: FLAG_STATIC | FLAG_FROZEN | ascii,
                class: hash as usize as *const u32,
            },
            len: buf.len(),
            ptr: buf.as_ptr(),
            cap: 0,
        }));
        *len += 1;
        if *len * 2 >= made.len() {
            let old = core::mem::replace(made, vec![core::ptr::null(); (made.len() * 2).max(16)]);
            for p in old.into_iter().filter(|p| !p.is_null()) {
                let h = (*p).header.class as usize as u64;
                let at = probe(made, h, RString::bytes(p));
                made[at] = p;
            }
        }
        let at = probe(made, hash, bytes);
        made[at] = sym;
        sym
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_symbols_keep_identity() {
        let make = |s: &str| unsafe {
            let lit = RString {
                header: Header {
                    class_id: crate::CLASS_STRING,
                    flags: FLAG_STATIC | FLAG_FROZEN,
                    class: core::ptr::null(),
                },
                len: s.len(),
                ptr: s.as_ptr(),
                cap: 0,
            };
            pleon_rt_str_to_sym(&lit)
        };
        let first: Vec<_> = (0..2000).map(|i| make(&format!("k{i}"))).collect();
        for (i, p) in first.iter().enumerate() {
            assert_eq!(make(&format!("k{i}")), *p);
            assert_eq!(unsafe { RString::bytes(*p) }, format!("k{i}").as_bytes());
        }
        let mut sorted = first.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), 2000);
    }
}
