// Insertion-ordered open addressing: entries hold key then value words in
// insertion order, and the index maps a key's hash to its entry.

use alloc::alloc::{Layout, alloc, alloc_zeroed, dealloc, handle_alloc_error, realloc};

use crate::prelude::*;
use crate::{
    CLASS_ARRAY, CLASS_HASH, CLASS_INTEGER, CLASS_PROC, CLASS_STRING, CLASS_SYMBOL, CLASS_TUPLE,
    ELEM_ARRAY, ELEM_BOOL, ELEM_OBJECT, ELEM_SHIFT, ELEM_STRING, ELEM_TAGGED, FLAG_FROZEN,
    FLAG_METHOD, Header, KEY_INT, KEY_INTEGER, KEY_SHIFT, KEY_STRING, KEY_SYMBOL, KEY_TUPLE,
    KEY_VALUE, NativeFrame, RArray, RHash, RString, Site, StringObj, capacity_overflow, gc,
};

// Not inherent: `RHash` is defined in pleon-abi.
trait Table {
    fn key_kind(&self) -> u32;
    unsafe fn hash<const CACHE: bool>(&self, key: u64) -> u64;
    unsafe fn same(&self, a: u64, b: u64) -> bool;
    unsafe fn key_at(&self, at: usize) -> u64;
    unsafe fn probe<const CACHE: bool>(&self, key: u64) -> Result<usize, Free>;
    unsafe fn probe_by(&self, hash: u64, same: impl Fn(u64) -> bool) -> Result<usize, Free>;
    unsafe fn find(&self, key: u64) -> Option<usize>;
    unsafe fn place(&mut self, at: usize, hash: u64);
    unsafe fn unplace(&mut self, at: usize);
    unsafe fn reserve(&mut self, need: usize);
    unsafe fn grow(&mut self, need: usize);
}

impl Table for RHash {
    fn key_kind(&self) -> u32 {
        (self.header.flags >> KEY_SHIFT) & 0xff
    }

    // SAFETY: `key` must be a key of this hash's kind.
    unsafe fn hash<const CACHE: bool>(&self, key: u64) -> u64 {
        // SAFETY: the caller passes a key of this kind.
        unsafe {
            match self.key_kind() {
                KEY_STRING => string_hash::<CACHE>(key),
                KEY_TUPLE => tuple_hash::<CACHE>(key as usize as *const Header),
                KEY_INTEGER => crate::bignum::hash(key, mix),
                KEY_VALUE => value_hash(key),
                _ => mix(key),
            }
        }
    }

    // SAFETY: both must be keys of this hash's kind.
    unsafe fn same(&self, a: u64, b: u64) -> bool {
        // SAFETY: the caller passes keys of this kind.
        a == b
            || unsafe {
                match self.key_kind() {
                    KEY_STRING => string_eq(a, b),
                    KEY_TUPLE => tuple_eq(a as usize as *const Header, b as usize as *const Header),
                    KEY_INTEGER => crate::bignum::pleon_rt_int_eq(a, b),
                    KEY_VALUE => value_eq(a, b),
                    _ => false,
                }
            }
    }

    // SAFETY: `at` must be below `len`.
    unsafe fn key_at(&self, at: usize) -> u64 {
        unsafe { *self.entries.add(2 * at) }
    }

    // Not `hash` and `same` per slot: one kind test per lookup lets each
    // kind's compare inline into the probe loop.
    #[inline]
    unsafe fn probe<const CACHE: bool>(&self, key: u64) -> Result<usize, Free> {
        unsafe {
            match self.key_kind() {
                KEY_STRING => probe_str::<CACHE>(self, key),
                KEY_INT | KEY_SYMBOL => self.probe_by(mix(key), |k| k == key),
                _ => self.probe_by(self.hash::<CACHE>(key), |k| self.same(k, key)),
            }
        }
    }

    #[inline(always)]
    unsafe fn probe_by(&self, hash: u64, same: impl Fn(u64) -> bool) -> Result<usize, Free> {
        let mask = self.slots - 1;
        let tag = hash as u32;
        // SAFETY: the index has `slots` entries, each 0 or an entry below `len`.
        unsafe {
            let mut i = hash & mask;
            loop {
                let e = *self.index.add(i as usize);
                let at = e as u32;
                if at == 0 {
                    return Err(Free {
                        slot: i as usize,
                        hash,
                    });
                }
                if tag_of(e) == tag && same(self.key_at(at as usize - 1)) {
                    return Ok(at as usize - 1);
                }
                i = (i + 1) & mask;
            }
        }
    }

    unsafe fn find(&self, key: u64) -> Option<usize> {
        if self.slots == 0 {
            return None;
        }
        unsafe { self.probe::<false>(key).ok() }
    }

    unsafe fn place(&mut self, at: usize, hash: u64) {
        let mask = self.slots - 1;
        unsafe {
            let mut i = hash & mask;
            while *self.index.add(i as usize) != 0 {
                i = (i + 1) & mask;
            }
            *self.index.add(i as usize) = slot_entry(at, hash);
        }
    }

    unsafe fn unplace(&mut self, at: usize) {
        let mask = self.slots as usize - 1;
        unsafe {
            let wanted = at as u32 + 1;
            let mut hole = self.hash::<true>(self.key_at(at)) as usize & mask;
            while *self.index.add(hole) as u32 != wanted {
                hole = (hole + 1) & mask;
            }
            let mut j = hole;
            loop {
                j = (j + 1) & mask;
                let e = *self.index.add(j);
                if e as u32 == 0 {
                    break;
                }
                let home = tag_of(e) as usize & mask;
                if j.wrapping_sub(home) & mask >= j.wrapping_sub(hole) & mask {
                    *self.index.add(hole) = e;
                    hole = j;
                }
            }
            *self.index.add(hole) = 0;
        }
    }

    // Not a load factor above one half: probes stay short, and the index
    // costs 8 bytes a slot against 16 an entry.
    #[inline]
    unsafe fn reserve(&mut self, need: usize) {
        if need > self.cap as usize {
            unsafe { self.grow(need) };
        }
    }

    #[cold]
    #[inline(never)]
    unsafe fn grow(&mut self, need: usize) {
        let cap = need.max(self.cap as usize * 2).max(4);
        let words = |n: usize| Layout::array::<u64>(2 * n).unwrap_or_else(|_| capacity_overflow());
        let new = words(cap);
        // SAFETY: the layout is non-zero; an old buffer came from here with `cap`.
        let entries = unsafe {
            if self.cap == 0 {
                alloc(new)
            } else {
                realloc(self.entries.cast(), words(self.cap as usize), new.size())
            }
        };
        if entries.is_null() {
            handle_alloc_error(new);
        }
        let slots = (2 * cap).next_power_of_two();
        let index_layout = Layout::array::<u64>(slots).unwrap_or_else(|_| capacity_overflow());
        let index = unsafe { alloc_zeroed(index_layout) };
        if index.is_null() {
            handle_alloc_error(index_layout);
        }
        gc::account(owned(cap as i64, slots as u64) - owned(self.cap, self.slots));
        let (old, old_slots) = (self.index, self.slots as usize);
        self.entries = entries.cast();
        self.cap = cap as i64;
        self.index = index.cast();
        self.slots = slots as u64;
        unsafe {
            if old_slots > 0 {
                reindex(self, core::slice::from_raw_parts(old, old_slots));
                dealloc(old.cast(), index_layout_of(old_slots as u64));
            }
        }
    }
}

// Not rehashed from the keys: each slot's tag is its hash's low half, which
// holds every bit of the home.
// SAFETY: `h.index` must have room for every entry of `old`.
unsafe fn reindex(h: &mut RHash, old: &[u64]) {
    let mask = h.slots - 1;
    for &e in old {
        if e as u32 != 0 {
            let mut i = u64::from(tag_of(e)) & mask;
            // SAFETY: the index has `slots` entries, one of them free.
            unsafe {
                while *h.index.add(i as usize) != 0 {
                    i = (i + 1) & mask;
                }
                *h.index.add(i as usize) = e;
            }
        }
    }
}

fn slot_entry(at: usize, hash: u64) -> u64 {
    u64::from(hash as u32) << 32 | (at as u64 + 1)
}

fn tag_of(slot: u64) -> u32 {
    (slot >> 32) as u32
}

struct Free {
    slot: usize,
    hash: u64,
}

fn index_layout_of(slots: u64) -> Layout {
    Layout::array::<u64>(slots as usize).expect("allocated before")
}

fn owned(cap: i64, slots: u64) -> usize {
    cap as usize * 2 * size_of::<u64>() + slots as usize * size_of::<u64>()
}

/// What a hash owns outside its own allocation.
///
/// # Safety
/// `h` must be a live hash.
pub unsafe fn owned_bytes(h: *const RHash) -> usize {
    unsafe { owned((*h).cap, (*h).slots) }
}

/// # Safety
/// `h` must be an unreachable hash.
pub unsafe fn free(h: *mut RHash) {
    unsafe {
        if (*h).cap > 0 {
            let words = Layout::array::<u64>(2 * (*h).cap as usize).expect("allocated before");
            dealloc((*h).entries.cast(), words);
            dealloc((*h).index.cast(), index_layout_of((*h).slots));
        }
    }
}

/// The keys and values that are objects, for the collector.
///
/// # Safety
/// `h` must be a live hash.
pub unsafe fn objects(h: *const RHash, mut mark: impl FnMut(*mut Header)) {
    unsafe {
        let h = &*h;
        // Not symbols: they are static.
        let keys = matches!(
            h.key_kind(),
            KEY_STRING | KEY_TUPLE | KEY_INTEGER | KEY_VALUE
        );
        let elem = (h.header.flags >> ELEM_SHIFT) & 0xff;
        let values = crate::holds_objects(elem);
        for at in 0..h.len as usize {
            if keys {
                mark(h.key_at(at) as usize as *mut Header);
            }
            if values {
                mark(*h.entries.add(2 * at + 1) as usize as *mut Header);
            }
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_hash_new(cap: i64, flags: i64) -> *mut RHash {
    let h = gc::alloc(Layout::new::<RHash>(), false, &[])
        .as_ptr()
        .cast::<RHash>();
    // SAFETY: `h` is a fresh allocation sized for an `RHash`; reserving
    // never collects.
    unsafe {
        h.write(RHash {
            header: Header {
                class_id: CLASS_HASH,
                flags: flags as u32,
                class: core::ptr::null(),
            },
            len: 0,
            cap: 0,
            entries: core::ptr::null_mut(),
            index: core::ptr::null_mut(),
            slots: 0,
        });
        (*h).reserve(cap.max(0) as usize);
    }
    h
}

/// # Safety
/// `src` must be a live hash.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_hash_dup(src: *const RHash, extra: i64) -> *mut RHash {
    let h = gc::alloc(Layout::new::<RHash>(), false, &[src.cast()])
        .as_ptr()
        .cast::<RHash>();
    // SAFETY: `h` is a fresh allocation sized for an `RHash`, `src` was pinned
    // through it, and reserving never collects.
    unsafe {
        let src = &*src;
        h.write(RHash {
            header: Header {
                class_id: CLASS_HASH,
                // Not the frozen bit: `merge` on a frozen Hash returns a mutable one.
                flags: src.header.flags & !FLAG_FROZEN,
                class: core::ptr::null(),
            },
            len: 0,
            cap: 0,
            entries: core::ptr::null_mut(),
            index: core::ptr::null_mut(),
            slots: 0,
        });
        let h = &mut *h;
        let len = src.len as usize;
        h.reserve(len.saturating_add(extra.max(0) as usize));
        if len > 0 {
            core::ptr::copy_nonoverlapping(src.entries, h.entries, 2 * len);
            if h.slots == src.slots {
                core::ptr::copy_nonoverlapping(src.index, h.index, h.slots as usize);
            } else {
                reindex(
                    h,
                    core::slice::from_raw_parts(src.index, src.slots as usize),
                );
            }
            h.len = src.len;
        }
        h
    }
}

/// The entry index of `key`, or -1.
///
/// # Safety
/// `h` must be a live hash and `key` one of its kind.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_hash_find(h: *const RHash, key: u64) -> i64 {
    unsafe { (*h).find(key).map_or(-1, |at| at as i64) }
}

/// # Safety
/// As `pleon_rt_hash_find`, with an object key.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_hash_find_obj(h: *const RHash, key: *const Header) -> i64 {
    unsafe { pleon_rt_hash_find(h, key as usize as u64) }
}

/// # Safety
/// `h` must be a live String-keyed hash and `key` a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_hash_find_str(h: *const RHash, key: *const RString) -> i64 {
    unsafe {
        let table = &*h;
        if table.slots == 0 {
            return -1;
        }
        probe_str::<false>(table, key as usize as u64).map_or(-1, |at| at as i64)
    }
}

// Not `probe`: the kind is known, so the String loop inlines alone.
#[inline(always)]
unsafe fn probe_str<const CACHE: bool>(table: &RHash, k: u64) -> Result<usize, Free> {
    unsafe {
        let hash = string_hash::<CACHE>(k);
        table.probe_by(hash, |e| string_same_hashed(e, k))
    }
}

/// The entry index of `key`, added last with a zero value when missing.
///
/// # Safety
/// `h` must be a live hash and `key` one of its kind.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_hash_insert(h: *mut RHash, key: u64) -> i64 {
    unsafe {
        let h = &mut *h;
        match probe_free(h, key) {
            Ok(at) => at as i64,
            Err(Ok(free)) => append_entry(h, key, free.hash, Some(free.slot)),
            Err(Err(hash)) => append_entry(h, key, hash, None),
        }
    }
}

unsafe fn probe_free(h: &RHash, key: u64) -> Result<usize, Result<Free, u64>> {
    unsafe {
        if h.slots == 0 {
            return Err(Err(h.hash::<true>(key)));
        }
        h.probe::<true>(key).map_err(Ok)
    }
}

unsafe fn append_entry(h: &mut RHash, key: u64, hash: u64, free: Option<usize>) -> i64 {
    unsafe {
        let at = h.len as usize;
        let grows = at + 1 > h.cap as usize;
        h.reserve(at + 1);
        *h.entries.add(2 * at) = key;
        *h.entries.add(2 * at + 1) = 0;
        h.len += 1;
        match free {
            Some(slot) if !grows => *h.index.add(slot) = slot_entry(at, hash),
            _ => h.place(at, hash),
        }
        at as i64
    }
}

/// # Safety
/// As `pleon_rt_hash_insert`, with an object key.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_hash_insert_obj(h: *mut RHash, key: *const Header) -> i64 {
    unsafe { pleon_rt_hash_insert(h, key as usize as u64) }
}

/// # Safety
/// `h` must be a live String-keyed hash and `key` a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_hash_insert_str(h: *mut RHash, key: *const RString) -> i64 {
    unsafe {
        let table = &mut *h;
        let k = key as usize as u64;
        // Not hashed again for the frozen copy: it has the same bytes as `key`.
        let (hash, free) = if table.slots == 0 {
            (string_hash::<true>(k), None)
        } else {
            match probe_str::<true>(table, k) {
                Ok(at) => return at as i64,
                Err(free) => (free.hash, Some(free.slot)),
            }
        };
        let key = crate::string::frozen_key(key, &[h.cast_const().cast()]);
        append_entry(table, key as usize as u64, hash, free)
    }
}

/// # Safety
/// `h` must be a live hash and `at` below its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_hash_remove_at(h: *mut RHash, at: i64) {
    unsafe {
        let h = &mut *h;
        let at = at as usize;
        let tail = h.len as usize - at - 1;
        h.unplace(at);
        core::ptr::copy(h.entries.add(2 * at + 2), h.entries.add(2 * at), 2 * tail);
        h.len -= 1;
        if tail > 0 {
            let removed = at as u32 + 1;
            for e in core::slice::from_raw_parts_mut(h.index, h.slots as usize) {
                *e -= u64::from(*e as u32 > removed);
            }
        }
    }
}

// Not through `pleon_rt_array_new`: the hash must stay pinned while the
// array is allocated.
unsafe fn column(h: *const RHash, elem: i64, offset: usize) -> *mut RArray {
    unsafe {
        let len = (*h).len;
        let arr = crate::array_pinned(len, elem, &[h.cast()]);
        for at in 0..len as usize {
            *(*arr).ptr.add(at) = *(*h).entries.add(2 * at + offset);
        }
        (*arr).len = len;
        arr
    }
}

/// # Safety
/// `h` must be a live hash.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_hash_keys(h: *const RHash, elem: i64) -> *mut RArray {
    unsafe { column(h, elem, 0) }
}

/// # Safety
/// `h` must be a live hash.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_hash_values(h: *const RHash, elem: i64) -> *mut RArray {
    unsafe { column(h, elem, 1) }
}

/// # Safety
/// `h` must be a live hash and `key` one of its kind; `site` and `frame`
/// as for `raise_kind`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_key_error(
    h: *const RHash,
    key: u64,
    site: *const Site,
    frame: *const NativeFrame,
) {
    // SAFETY: the caller passes a live hash and a key of its kind.
    let shown = unsafe {
        match (*h).key_kind() {
            KEY_STRING => {
                let s = RString::bytes(key as usize as *const RString);
                format!("{:?}", String::from_utf8_lossy(s))
            }
            KEY_SYMBOL => {
                let s = RString::bytes(key as usize as *const RString);
                format!(":{}", String::from_utf8_lossy(s))
            }
            KEY_TUPLE => {
                let mut out = Vec::new();
                crate::inspect::object(&mut out, key as usize as *const Header);
                String::from_utf8_lossy(&out).into_owned()
            }
            KEY_VALUE => {
                let mut out = Vec::new();
                crate::inspect::tagged(&mut out, key);
                String::from_utf8_lossy(&out).into_owned()
            }
            KEY_INTEGER => {
                let mut out = Vec::new();
                crate::bignum::write_decimal(&mut out, key);
                String::from_utf8_lossy(&out).into_owned()
            }
            _ => (key as i64).to_string(),
        }
    };
    // SAFETY: the caller passes its site and frame.
    unsafe {
        crate::exc::raise_kind(
            site,
            frame,
            crate::exc::KIND_KEY,
            format_args!("key not found: {shown}"),
        )
    }
}

/// # Safety
/// As `pleon_rt_key_error`, with an object key.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_key_error_obj(
    h: *const RHash,
    key: *const Header,
    site: *const Site,
    frame: *const NativeFrame,
) {
    unsafe { pleon_rt_key_error(h, key as usize as u64, site, frame) }
}

/// # Safety
/// `h` must be a live Hash, and `site` and `frame` the caller's.
#[cold]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_hash_frozen_error(
    h: *const RHash,
    site: *const Site,
    frame: *const NativeFrame,
) {
    let mut shown = Vec::new();
    unsafe { crate::inspect::object(&mut shown, h.cast()) };
    let shown = String::from_utf8_lossy(&shown);
    let msg = format_args!("can't modify frozen Hash: {shown}");
    unsafe { crate::exc::raise_kind(site, frame, crate::exc::KIND_FROZEN, msg) };
}

// Not the key itself: integers and aligned addresses share low bits.
fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn le64(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(bytes[..8].try_into().unwrap())
}

fn le32(bytes: &[u8]) -> u64 {
    u64::from(u32::from_le_bytes(bytes[..4].try_into().unwrap()))
}

// Not caching on `find`: it is declared `memory(read)`, so a header store
// there is UB and could be merged across inline hash invalidation.
// SAFETY: `key` must be a live string.
#[inline(always)]
unsafe fn string_hash<const CACHE: bool>(key: u64) -> u64 {
    let s = key as usize as *mut RString;
    // SAFETY: the caller passes a live string.
    unsafe {
        let cached = crate::string::cached_hash(s);
        if cached != 0 {
            cached
        } else {
            string_hash_fresh::<CACHE>(s)
        }
    }
}

#[inline(never)]
unsafe fn string_hash_fresh<const CACHE: bool>(s: *mut RString) -> u64 {
    unsafe {
        let h = pleon_abi::string_hash(RString::bytes(s));
        if CACHE {
            crate::string::cache_hash(s, h);
        }
        h
    }
}

// SAFETY: both must be live strings.
unsafe fn string_eq(a: u64, b: u64) -> bool {
    let (a, b) = (a as usize as *const RString, b as usize as *const RString);
    // SAFETY: the caller passes live strings.
    unsafe {
        let bytes = RString::bytes(a);
        bytes_eq(bytes, RString::bytes(b))
            && crate::string::same_encoding((*a).header.flags, (*b).header.flags, bytes)
    }
}

// Not bytes first: copies of one literal share their bytes.
// Not a cached-hash compare: the slot's tag already matched.
#[inline(always)]
unsafe fn string_same_hashed(a: u64, b: u64) -> bool {
    if a == b {
        return true;
    }
    let (sa, sb) = (a as usize as *const RString, b as usize as *const RString);
    unsafe {
        (*sa).len == (*sb).len
            && ((*sa).ptr == (*sb).ptr
                && crate::string::same_encoding(
                    (*sa).header.flags,
                    (*sb).header.flags,
                    RString::bytes(sa),
                )
                || string_eq(a, b))
    }
}

// Not slice `==` for short keys: its out-of-line `memcmp` call dominated
// String-keyed lookups.
fn bytes_eq(a: &[u8], b: &[u8]) -> bool {
    let n = a.len();
    if n != b.len() {
        return false;
    }
    match n {
        0 => true,
        1..4 => a[0] == b[0] && a[n / 2] == b[n / 2] && a[n - 1] == b[n - 1],
        4..8 => le32(a) == le32(b) && le32(&a[n - 4..]) == le32(&b[n - 4..]),
        8..=16 => le64(a) == le64(b) && le64(&a[n - 8..]) == le64(&b[n - 8..]),
        _ => a == b,
    }
}

// A tuple's element kinds, from its shape descriptor.
// SAFETY: `t` must be a live tuple.
pub(crate) unsafe fn tuple_kinds<'a>(t: *const Header) -> &'a [u32] {
    // SAFETY: a tuple's descriptor is `[pointers, slots..., n, kinds...]`.
    unsafe {
        let d = (*t).class;
        let at = 1 + *d as usize;
        core::slice::from_raw_parts(d.add(at + 1), *d.add(at) as usize)
    }
}

// SAFETY: `t` must be a live tuple.
unsafe fn tuple_slots<'a>(t: *const Header) -> &'a [u64] {
    // SAFETY: the slots follow the header, one per kind.
    unsafe { core::slice::from_raw_parts(t.add(1).cast::<u64>(), tuple_kinds(t).len()) }
}

// Not one hash for a symbol and a string of the same name: `eql?` tells
// them apart, so each only meets its own kind.
// SAFETY: `t` must be a live tuple of hashable elements.
unsafe fn tuple_hash<const CACHE: bool>(t: *const Header) -> u64 {
    // SAFETY: the caller passes a live tuple; its slots match its kinds.
    unsafe {
        let mut h = 0u64;
        for (&kind, &slot) in tuple_kinds(t).iter().zip(tuple_slots(t)) {
            let e = match kind {
                ELEM_STRING if (*(slot as usize as *const Header)).class_id == CLASS_SYMBOL => {
                    mix(slot)
                }
                ELEM_STRING => string_hash::<CACHE>(slot),
                ELEM_OBJECT => tuple_hash::<CACHE>(slot as usize as *const Header),
                _ => mix(slot),
            };
            h = mix(h ^ e);
        }
        h
    }
}

// SAFETY: both must be live tuples of the same shape.
unsafe fn tuple_eq(a: *const Header, b: *const Header) -> bool {
    // SAFETY: the caller passes live tuples of one shape.
    unsafe {
        let kinds = tuple_kinds(a);
        let (xs, ys) = (tuple_slots(a), tuple_slots(b));
        kinds
            .iter()
            .zip(xs.iter().zip(ys))
            .all(|(&kind, (&x, &y))| {
                x == y
                    || match kind {
                        ELEM_STRING => {
                            let sym =
                                |w: u64| (*(w as usize as *const Header)).class_id == CLASS_SYMBOL;
                            !sym(x) && !sym(y) && string_eq(x, y)
                        }
                        ELEM_OBJECT => {
                            tuple_eq(x as usize as *const Header, y as usize as *const Header)
                        }
                        _ => false,
                    }
            })
    }
}

// Not by address for every object: `eql?` on a String, an Integer, an
// Array, a tuple and a Method compares contents.
// SAFETY: `w` must be a live tagged word of a hashable kind.
unsafe fn value_hash(w: u64) -> u64 {
    if !crate::is_object(w) {
        return mix(w);
    }
    // SAFETY: an object word points at a live header.
    unsafe {
        let o = w as usize as *const Header;
        match (*o).class_id {
            CLASS_STRING => string_hash::<true>(w),
            CLASS_INTEGER => crate::bignum::hash(w, mix),
            CLASS_TUPLE => tuple_hash::<true>(o),
            CLASS_ARRAY => array_hash(o.cast()),
            CLASS_PROC if (*o).flags & FLAG_METHOD != 0 => {
                let (func, slots) = method_parts(o);
                slots.iter().fold(mix(func), |h, &s| mix(h ^ s))
            }
            _ => mix(w),
        }
    }
}

// SAFETY: both must be live tagged words of hashable kinds.
unsafe fn value_eq(a: u64, b: u64) -> bool {
    if a == b {
        return true;
    }
    if !crate::is_object(a) || !crate::is_object(b) {
        // Not equal by word: a Bignum never equals a fixnum.
        return false;
    }
    // SAFETY: object words point at live headers.
    unsafe {
        let (x, y) = (a as usize as *const Header, b as usize as *const Header);
        if (*x).class_id != (*y).class_id {
            return false;
        }
        match (*x).class_id {
            CLASS_STRING => string_eq(a, b),
            CLASS_INTEGER => crate::bignum::pleon_rt_int_eq(a, b),
            CLASS_TUPLE => (*x).class == (*y).class && tuple_eq(x, y),
            CLASS_ARRAY => array_eq(x.cast(), y.cast()),
            CLASS_PROC if (*x).flags & (*y).flags & FLAG_METHOD != 0 => {
                method_parts(x) == method_parts(y)
            }
            _ => false,
        }
    }
}

// The function a Method proc calls and the slots it keeps, its receiver.
// SAFETY: `o` must be a live Proc.
unsafe fn method_parts<'a>(o: *const Header) -> (u64, &'a [u64]) {
    // SAFETY: a proc's descriptor counts its slots, which follow the function.
    unsafe {
        let n = *(*o).class as usize;
        let words = o.cast::<u64>();
        (*words.add(2), core::slice::from_raw_parts(words.add(3), n))
    }
}

// SAFETY: `a` must be a live Array.
unsafe fn array_elems<'a>(a: *const RArray) -> (u32, &'a [u64]) {
    // SAFETY: a live array holds `len` slots at `ptr`.
    unsafe {
        let elem = ((*a).header.flags >> ELEM_SHIFT) & 0xff;
        let len = (*a).len as usize;
        let slots = if len == 0 {
            &[][..]
        } else {
            core::slice::from_raw_parts((*a).ptr, len)
        };
        (elem, slots)
    }
}

// Not the slot itself for every kind: a Bool, String or nested Array slot
// is hashed as the value it holds, so equal arrays hash alike.
// SAFETY: `a` must be a live Array of hashable elements.
unsafe fn array_hash(a: *const RArray) -> u64 {
    // SAFETY: each slot holds a value of the array's kind.
    unsafe {
        let (elem, slots) = array_elems(a);
        let seed = mix(slots.len() as u64 ^ 0x9e37_79b9);
        slots.iter().fold(seed, |h, &s| {
            let e = match elem {
                ELEM_BOOL => mix(s & 0xff),
                ELEM_STRING | ELEM_ARRAY | ELEM_OBJECT | ELEM_TAGGED => value_hash(s),
                _ => mix(s),
            };
            mix(h ^ e)
        })
    }
}

// SAFETY: both must be live Arrays of hashable elements.
unsafe fn array_eq(a: *const RArray, b: *const RArray) -> bool {
    // SAFETY: each slot holds a value of its array's kind.
    unsafe {
        let (ea, xs) = array_elems(a);
        let (eb, ys) = array_elems(b);
        xs.len() == ys.len()
            && ea == eb
            && xs.iter().zip(ys).all(|(&x, &y)| match ea {
                ELEM_BOOL => x & 0xff == y & 0xff,
                ELEM_STRING | ELEM_ARRAY | ELEM_OBJECT | ELEM_TAGGED => value_eq(x, y),
                _ => x == y,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ELEM_INT, KEY_INT};

    #[test]
    fn bytes_eq_matches_slice_eq_at_every_length() {
        let base: [u8; 24] = core::array::from_fn(|i| b'a' + i as u8);
        for n in 0..=base.len() {
            let a = &base[..n];
            assert!(bytes_eq(a, a));
            for at in 0..n {
                let mut b = base;
                b[at] ^= 1;
                assert!(!bytes_eq(a, &b[..n]), "length {n}, byte {at}");
            }
            if n > 0 {
                assert!(!bytes_eq(a, &base[..n - 1]));
            }
        }
    }

    fn flags(key: u32) -> i64 {
        i64::from(key << KEY_SHIFT | ELEM_INT << ELEM_SHIFT)
    }

    // [Integer, String]: one pointer slot (1), then two kinds.
    static PAIR: [u32; 5] = [1, 1, 2, ELEM_INT, crate::ELEM_STRING];

    fn pair(n: u64, s: &[u8]) -> *mut Header {
        let t = crate::alloc_zeroed(32, i64::from(crate::CLASS_TUPLE), PAIR.as_ptr());
        // SAFETY: `t` is a fresh tuple with two slots.
        unsafe {
            let slots = t.add(1).cast::<u64>();
            *slots = n;
            *slots.add(1) = crate::RString::new(&[s], &[]) as usize as u64;
        }
        t
    }

    #[test]
    fn tuple_keys_compare_by_value() {
        let h = pleon_rt_hash_new(0, flags(crate::KEY_TUPLE));
        // SAFETY: `h` and the tuples are live for the test.
        unsafe {
            assert_eq!(pleon_rt_hash_insert_obj(h, pair(1, b"a")), 0);
            assert_eq!(pleon_rt_hash_insert_obj(h, pair(1, b"b")), 1);
            assert_eq!(pleon_rt_hash_insert_obj(h, pair(1, b"a")), 0);
            assert_eq!(pleon_rt_hash_find_obj(h, pair(1, b"b")), 1);
            assert_eq!(pleon_rt_hash_find_obj(h, pair(2, b"a")), -1);
            *(*h).entries.add(1) = 7;
            *(*h).entries.add(3) = 8;
            let s = crate::inspect::pleon_rt_inspect_obj(h.cast());
            assert_eq!(
                crate::RString::bytes(s),
                b"{[1, \"a\"] => 7, [1, \"b\"] => 8}"
            );
            let s = crate::inspect::pleon_rt_inspect_obj(pair(3, b"x\n"));
            assert_eq!(crate::RString::bytes(s), b"[3, \"x\\n\"]");
        }
    }

    #[test]
    fn keeps_insertion_order_through_growth_and_removal() {
        let h = pleon_rt_hash_new(0, flags(KEY_INT));
        // SAFETY: `h` is live for the test; values are written below the length.
        unsafe {
            for k in 0..100u64 {
                let at = pleon_rt_hash_insert(h, k * 7);
                *(*h).entries.add(2 * at as usize + 1) = k;
            }
            assert_eq!((*h).len, 100);
            assert_eq!(pleon_rt_hash_insert(h, 21), 3);
            assert_eq!(pleon_rt_hash_find(h, 7 * 99), 99);
            assert_eq!(pleon_rt_hash_find(h, 5), -1);
            pleon_rt_hash_remove_at(h, 3);
            assert_eq!(pleon_rt_hash_find(h, 21), -1);
            assert_eq!(pleon_rt_hash_find(h, 28), 3);
            assert_eq!(*(*h).entries.add(2 * 3 + 1), 4);
        }
    }

    unsafe fn assert_matches(h: *mut RHash, model: &[(u64, u64)], gone: &[u64]) {
        unsafe {
            assert_eq!((*h).len as usize, model.len());
            for (at, &(k, v)) in model.iter().enumerate() {
                assert_eq!(pleon_rt_hash_find(h, k), at as i64, "key {k}");
                assert_eq!(*(*h).entries.add(2 * at + 1), v);
            }
            for &k in gone {
                assert_eq!(pleon_rt_hash_find(h, k), -1, "deleted key {k}");
            }
        }
    }

    fn filled(n: u64, cap: i64) -> (*mut RHash, Vec<(u64, u64)>) {
        let h = pleon_rt_hash_new(cap, flags(KEY_INT));
        let mut model = Vec::new();
        for k in 0..n {
            let key = k * 13 + 1;
            // SAFETY: `h` is live for the test.
            unsafe {
                let at = pleon_rt_hash_insert(h, key);
                *(*h).entries.add(2 * at as usize + 1) = k + 100;
            }
            model.push((key, k + 100));
        }
        (h, model)
    }

    fn delete_in_order(n: u64, cap: i64, pick: impl Fn(usize, usize) -> usize) {
        let (h, mut model) = filled(n, cap);
        let mut gone = Vec::new();
        // SAFETY: `h` is live for the test; `at` is below the length.
        unsafe {
            while !model.is_empty() {
                let at = pick(model.len(), gone.len());
                pleon_rt_hash_remove_at(h, at as i64);
                gone.push(model.remove(at).0);
                assert_matches(h, &model, &gone);
            }
        }
    }

    #[test]
    fn deleting_first_keeps_every_other_key_findable() {
        for n in [1, 2, 3, 4, 5, 8, 17, 64, 200] {
            delete_in_order(n, 0, |_, _| 0);
            delete_in_order(n, n as i64, |_, _| 0);
        }
    }

    #[test]
    fn deleting_last_keeps_every_other_key_findable() {
        for n in [1, 2, 3, 4, 5, 8, 17, 64, 200] {
            delete_in_order(n, 0, |len, _| len - 1);
        }
    }

    #[test]
    fn deleting_middle_keeps_every_other_key_findable() {
        for n in [3, 4, 5, 8, 17, 64, 200] {
            delete_in_order(n, 0, |len, _| len / 2);
        }
    }

    #[test]
    fn deleting_in_scrambled_order_keeps_every_other_key_findable() {
        for n in [5, 16, 33, 128, 257] {
            for seed in 1..6usize {
                delete_in_order(n, 0, |len, step| (step * 7919 * seed + seed * 31) % len);
            }
        }
    }

    #[test]
    fn full_hash_survives_wrapped_clusters() {
        for n in [4, 8, 16, 32, 64] {
            for seed in 1..8usize {
                delete_in_order(n, n as i64, |len, step| (step * 31 * seed + seed) % len);
            }
        }
    }

    #[test]
    fn a_copy_finds_every_key_and_leaves_its_source_alone() {
        for n in [0, 1, 4, 5, 17, 200] {
            for extra in [0, 1, 300] {
                let (h, model) = filled(n, 0);
                // SAFETY: both hashes are live for the test.
                unsafe {
                    let copy = pleon_rt_hash_dup(h, extra);
                    assert_matches(copy, &model, &[]);
                    let at = pleon_rt_hash_insert(copy, 5);
                    assert_eq!(at as u64, n);
                    assert_eq!(pleon_rt_hash_find(copy, 5), at);
                    assert_matches(h, &model, &[5]);
                }
            }
        }
    }

    #[test]
    fn reinserting_after_deleting_appends_and_finds() {
        let (h, mut model) = filled(60, 0);
        let mut gone = Vec::new();
        // SAFETY: `h` is live for the test; `at` is below the length.
        unsafe {
            for round in 0..5usize {
                for step in 0..20usize {
                    let at = (step * 17 + round) % model.len();
                    pleon_rt_hash_remove_at(h, at as i64);
                    gone.push(model.remove(at).0);
                }
                assert_matches(h, &model, &gone);
                for j in 0..15u64 {
                    let key = 10_000 + round as u64 * 100 + j;
                    let at = pleon_rt_hash_insert(h, key);
                    assert_eq!(at as usize, model.len());
                    *(*h).entries.add(2 * at as usize + 1) = key;
                    model.push((key, key));
                }
                gone.retain(|g| !model.iter().any(|m| m.0 == *g));
                assert_matches(h, &model, &gone);
            }
        }
    }

    #[test]
    fn string_keys_survive_deletion() {
        let h = pleon_rt_hash_new(0, flags(KEY_STRING));
        let keys: Vec<_> = (0..50).map(|i| crate::pleon_rt_int_to_s(i * 37)).collect();
        // SAFETY: `h` and the keys are live; no collection runs between.
        unsafe {
            for (i, k) in keys.iter().enumerate() {
                let at = pleon_rt_hash_insert_obj(h, k.cast());
                *(*h).entries.add(2 * at as usize + 1) = i as u64;
            }
            let mut live: Vec<usize> = (0..keys.len()).collect();
            for step in 0..keys.len() {
                let pos = (step * 13) % live.len();
                pleon_rt_hash_remove_at(h, pos as i64);
                let dead = live.remove(pos);
                assert_eq!(pleon_rt_hash_find_obj(h, keys[dead].cast()), -1);
                for (at, &i) in live.iter().enumerate() {
                    assert_eq!(pleon_rt_hash_find_obj(h, keys[i].cast()), at as i64);
                    assert_eq!(*(*h).entries.add(2 * at + 1), i as u64);
                }
            }
        }
    }

    #[test]
    fn string_keys_compare_by_bytes() {
        let h = pleon_rt_hash_new(1, flags(KEY_STRING));
        let (a, b) = (crate::pleon_rt_int_to_s(12), crate::pleon_rt_int_to_s(12));
        // SAFETY: `h`, `a` and `b` are live; no collection runs between.
        unsafe {
            let at = pleon_rt_hash_insert_obj(h, a.cast());
            assert_eq!(pleon_rt_hash_find_obj(h, b.cast()), at);
        }
    }
}
