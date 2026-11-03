// Insertion-ordered open addressing: entries hold key then value words in
// insertion order, and the index maps a key's hash to its entry.

use std::alloc::{Layout, alloc, alloc_zeroed, dealloc, handle_alloc_error, realloc};
use std::hash::Hasher;

use crate::{
    CLASS_HASH, ELEM_SHIFT, Frame, Header, KEY_SHIFT, KEY_STRING, KEY_SYMBOL, RArray, RString,
    Site, capacity_overflow, gc,
};

#[repr(C)]
pub struct RHash {
    pub header: Header,
    pub len: i64,
    pub cap: i64,
    // `2 * cap` words: each entry's key, then its value.
    pub entries: *mut u64,
    // `slots` entries of entry index + 1, 0 when empty; a power of two.
    pub index: *mut u32,
    pub slots: u64,
}

impl RHash {
    fn key_kind(&self) -> u32 {
        (self.header.flags >> KEY_SHIFT) & 0xff
    }

    // SAFETY: `key` must be a key of this hash's kind.
    unsafe fn hash(&self, key: u64) -> u64 {
        if self.key_kind() == KEY_STRING {
            let mut h = rustc_hash::FxHasher::default();
            // SAFETY: string keys are live strings.
            h.write(unsafe { RString::bytes(key as usize as *const RString) });
            return h.finish();
        }
        // Not the key itself: integers and aligned addresses share low bits.
        let mut x = key;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    }

    // SAFETY: both must be keys of this hash's kind.
    unsafe fn same(&self, a: u64, b: u64) -> bool {
        a == b
            || (self.key_kind() == KEY_STRING
                // SAFETY: string keys are live strings.
                && unsafe {
                    RString::bytes(a as usize as *const RString)
                        == RString::bytes(b as usize as *const RString)
                })
    }

    // SAFETY: `at` must be below `len`.
    unsafe fn key_at(&self, at: usize) -> u64 {
        unsafe { *self.entries.add(2 * at) }
    }

    unsafe fn probe(&self, key: u64) -> Result<usize, usize> {
        let mask = self.slots - 1;
        // SAFETY: the index has `slots` entries, each 0 or an entry below `len`.
        unsafe {
            let mut i = self.hash(key) & mask;
            loop {
                let e = *self.index.add(i as usize);
                if e == 0 {
                    return Err(i as usize);
                }
                let at = (e - 1) as usize;
                if self.same(self.key_at(at), key) {
                    return Ok(at);
                }
                i = (i + 1) & mask;
            }
        }
    }

    unsafe fn find(&self, key: u64) -> Option<usize> {
        if self.slots == 0 {
            return None;
        }
        unsafe { self.probe(key).ok() }
    }

    // SAFETY: `at` must be below `len`, and not yet in the index.
    unsafe fn place(&mut self, at: usize) {
        let mask = self.slots - 1;
        unsafe {
            let mut i = self.hash(self.key_at(at)) & mask;
            while *self.index.add(i as usize) != 0 {
                i = (i + 1) & mask;
            }
            *self.index.add(i as usize) = at as u32 + 1;
        }
    }

    unsafe fn unplace(&mut self, at: usize) {
        let mask = self.slots as usize - 1;
        unsafe {
            let wanted = at as u32 + 1;
            let mut hole = self.hash(self.key_at(at)) as usize & mask;
            while *self.index.add(hole) != wanted {
                hole = (hole + 1) & mask;
            }
            let mut j = hole;
            loop {
                j = (j + 1) & mask;
                let e = *self.index.add(j);
                if e == 0 {
                    break;
                }
                let home = self.hash(self.key_at(e as usize - 1)) as usize & mask;
                if j.wrapping_sub(home) & mask >= j.wrapping_sub(hole) & mask {
                    *self.index.add(hole) = e;
                    hole = j;
                }
            }
            *self.index.add(hole) = 0;
        }
    }

    unsafe fn rebuild(&mut self) {
        unsafe {
            self.index.write_bytes(0, self.slots as usize);
            for at in 0..self.len as usize {
                self.place(at);
            }
        }
    }

    // Not a load factor above one half: probes stay short, and the index
    // costs 4 bytes a slot against 16 an entry.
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
        let index_layout = Layout::array::<u32>(slots).unwrap_or_else(|_| capacity_overflow());
        // SAFETY: the old index, when there is one, came from here with `slots`.
        let index = unsafe {
            if self.slots > 0 {
                dealloc(self.index.cast(), index_layout_of(self.slots));
            }
            alloc_zeroed(index_layout)
        };
        if index.is_null() {
            handle_alloc_error(index_layout);
        }
        gc::account(owned(cap as i64, slots as u64) - owned(self.cap, self.slots));
        self.entries = entries.cast();
        self.cap = cap as i64;
        self.index = index.cast();
        self.slots = slots as u64;
        // SAFETY: the new index is zeroed and sized for the entries.
        unsafe { self.rebuild() };
    }
}

fn index_layout_of(slots: u64) -> Layout {
    Layout::array::<u32>(slots as usize).expect("allocated before")
}

fn owned(cap: i64, slots: u64) -> usize {
    cap as usize * 2 * size_of::<u64>() + slots as usize * size_of::<u32>()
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
        let keys = h.key_kind() == KEY_STRING;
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
                class: std::ptr::null(),
            },
            len: 0,
            cap: 0,
            entries: std::ptr::null_mut(),
            index: std::ptr::null_mut(),
            slots: 0,
        });
        (*h).reserve(cap.max(0) as usize);
    }
    h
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

/// The entry index of `key`, added last with a zero value when missing.
///
/// # Safety
/// `h` must be a live hash and `key` one of its kind.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_hash_insert(h: *mut RHash, key: u64) -> i64 {
    unsafe {
        let h = &mut *h;
        let mut free = None;
        if h.slots != 0 {
            match h.probe(key) {
                Ok(at) => return at as i64,
                Err(slot) => free = Some(slot),
            }
        }
        let at = h.len as usize;
        let grows = at + 1 > h.cap as usize;
        h.reserve(at + 1);
        *h.entries.add(2 * at) = key;
        *h.entries.add(2 * at + 1) = 0;
        h.len += 1;
        match free {
            Some(slot) if !grows => *h.index.add(slot) = at as u32 + 1,
            _ => h.place(at),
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
/// `h` must be a live hash and `at` below its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_hash_remove_at(h: *mut RHash, at: i64) {
    unsafe {
        let h = &mut *h;
        let at = at as usize;
        let tail = h.len as usize - at - 1;
        h.unplace(at);
        std::ptr::copy(h.entries.add(2 * at + 2), h.entries.add(2 * at), 2 * tail);
        h.len -= 1;
        if tail > 0 {
            let removed = at as u32 + 1;
            for e in std::slice::from_raw_parts_mut(h.index, h.slots as usize) {
                *e -= u32::from(*e > removed);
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
/// as for `pleon_rt_integer_overflow`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_key_error(
    h: *const RHash,
    key: u64,
    site: *const Site,
    frame: *const Frame,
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
    frame: *const Frame,
) {
    unsafe { pleon_rt_key_error(h, key as usize as u64, site, frame) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ELEM_INT, KEY_INT};

    fn flags(key: u32) -> i64 {
        i64::from(key << KEY_SHIFT | ELEM_INT << ELEM_SHIFT)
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
