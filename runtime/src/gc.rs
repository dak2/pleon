// A precise, non-moving mark-sweep collector.
//
// Roots are the shadow-stack frames generated code pushes on `pleon_gc_top`
// (one slot per pointer live across a call that may collect), plus the
// objects runtime functions pin while they allocate.

use alloc::alloc::{Layout, dealloc, handle_alloc_error};
use core::ptr::null;
use core::ptr::{NonNull, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering};

use crate::prelude::*;
use crate::{
    CLASS_ARRAY, CLASS_FIBER, CLASS_FLOAT, CLASS_HASH, CLASS_INTEGER, CLASS_STRING, ELEM_SHIFT,
    FLAG_STATIC, Header, RArray,
};

pub const FLAG_MARK: u32 = 4;

#[repr(C)]
pub struct Frame {
    pub prev: *mut Frame,
    pub len: usize,
    pub slots: [*mut Header; 0],
}

// Not thread-local: generated code reads and writes it with plain loads and
// stores, and programs are single-threaded.
#[allow(non_upper_case_globals)]
#[unsafe(no_mangle)]
pub static pleon_gc_top: AtomicPtr<Frame> = AtomicPtr::new(null_mut());

// Not below this: a small live heap would collect every few allocations.
const MIN_THRESHOLD: usize = 1 << 20;
// Not 1x live: binary_trees 16 and linked_list ran 16% and 21% slower. Not 4x:
// no faster, and csv_process slowed 8%.
const GROWTH: usize = 3;
// Not 3x of a huge heap: a 2 GiB live heap would peak near 8 GiB. Past this,
// the headroom is 1x live, as before.
const MAX_HEADROOM: usize = 1 << 30;

fn next_threshold(live: usize, stress: bool) -> usize {
    if stress {
        return 0;
    }
    live.saturating_mul(GROWTH)
        .min(live.max(MAX_HEADROOM))
        .max(MIN_THRESHOLD)
}

// Not one system allocation per object: small objects are slots in pages of
// one size class, so allocation is a free-list pop or a pointer bump and the
// sweep walks memory in address order.
const GRAIN: usize = 8;
const SMALL_MAX: usize = 256;
const CLASSES: usize = SMALL_MAX / GRAIN;
const PAGE_BYTES: usize = 64 * 1024;
const MAP_PAGES: usize = 16;
const FREE: u32 = 0;

struct Page {
    base: *mut u8,
    used: usize,
}

// Not holding its pages: at 56 bytes a class straddles cache lines, and
// padding it to 64 doubles the table the fast path indexes.
#[repr(align(32))]
struct Class {
    free: *mut Header,
    cursor: *mut u8,
    end: *mut u8,
    bump: usize,
}

const _: () = assert!(size_of::<Class>() == 32);

const EMPTY_CLASS: Class = Class {
    free: null_mut(),
    cursor: null_mut(),
    end: null_mut(),
    bump: usize::MAX,
};

struct Heap {
    classes: [Class; CLASSES],
    pages: [Vec<Page>; CLASSES],
    spare: Vec<*mut u8>,
    large: Vec<(NonNull<Header>, Layout)>,
    globals: Vec<*const *mut Header>,
    marks: Vec<*mut Header>,
    allocated: usize,
    threshold: usize,
    stress: bool,
    collections: u64,
}

const EMPTY_HEAP: Heap = Heap {
    classes: [EMPTY_CLASS; CLASSES],
    pages: [const { Vec::new() }; CLASSES],
    spare: Vec::new(),
    large: Vec::new(),
    globals: Vec::new(),
    marks: Vec::new(),
    allocated: 0,
    threshold: MIN_THRESHOLD,
    stress: false,
    collections: 0,
};

#[cfg(not(test))]
struct HeapCell(core::cell::UnsafeCell<Heap>);

// Not a `Mutex` or thread-local: generated programs are single-threaded, and
// thread-locals cost a TLV lookup per allocation.
#[cfg(not(test))]
unsafe impl Sync for HeapCell {}

#[cfg(not(test))]
static HEAP: HeapCell = HeapCell(core::cell::UnsafeCell::new(EMPTY_HEAP));

#[cfg(not(test))]
fn with_heap<R>(f: impl FnOnce(&mut Heap) -> R) -> R {
    // SAFETY: the program is single-threaded and no caller re-enters.
    f(unsafe { &mut *HEAP.0.get() })
}

// Not the static: Rust's test threads must not see each other's objects.
#[cfg(test)]
std::thread_local! {
    static HEAP: core::cell::RefCell<Heap> = const { core::cell::RefCell::new(EMPTY_HEAP) };
}

#[cfg(test)]
fn with_heap<R>(f: impl FnOnce(&mut Heap) -> R) -> R {
    HEAP.with_borrow_mut(f)
}

pub fn init() {
    // SAFETY: the name is a C string literal.
    let var = unsafe { libc::getenv(c"PLEON_GC_STRESS".as_ptr()) };
    // SAFETY: `getenv` returns null or a C string.
    let stress = !var.is_null()
        && !matches!(
            unsafe { core::ffi::CStr::from_ptr(var) }.to_bytes(),
            b"" | b"0"
        );
    with_heap(|h| {
        h.stress = stress;
        if stress {
            h.threshold = 0;
        }
    });
}

#[cold]
#[inline(never)]
fn collect_cold(h: &mut Heap, pins: &[*const Header]) {
    unsafe { h.collect(pins) };
}

pub fn alloc(layout: Layout, zeroed: bool, pins: &[*const Header]) -> NonNull<Header> {
    with_heap(|h| {
        if h.allocated >= h.threshold {
            collect_cold(h, pins);
        }
        let size = layout.size().next_multiple_of(GRAIN);
        if size > SMALL_MAX || layout.align() > GRAIN {
            return h.alloc_large(layout, zeroed);
        }
        h.allocated += size;
        let i = (size - 1) / GRAIN;
        let p = h.classes[i].take(size, &mut h.pages[i], &mut h.spare);
        if zeroed {
            unsafe { p.cast::<u64>().write_bytes(0, size / GRAIN) };
        } else {
            // Not a stale class_id: a sweep before the caller writes its header
            // must see a free slot, not release old bytes as an object.
            unsafe { (*p).class_id = 0 };
        }
        unsafe { NonNull::new_unchecked(p) }
    })
}

#[inline(always)]
pub fn take_small(size: usize) -> Option<NonNull<Header>> {
    if size.wrapping_sub(size_of::<Header>()) > SMALL_MAX - size_of::<Header>() || size % GRAIN != 0
    {
        return None;
    }
    with_heap(|h| {
        let allocated = h.allocated;
        if allocated >= h.threshold {
            return None;
        }
        let p = h.classes[(size - 1) / GRAIN].try_take(size)?;
        h.allocated = allocated + size;
        Some(p)
    })
}

impl Class {
    #[inline(always)]
    fn try_take(&mut self, size: usize) -> Option<NonNull<Header>> {
        let p = self.free;
        if !p.is_null() {
            self.free = unsafe { (*p).class.cast_mut().cast() };
            return Some(unsafe { NonNull::new_unchecked(p) });
        }
        if (self.end as usize) - (self.cursor as usize) >= size {
            let p = self.cursor;
            self.cursor = unsafe { p.add(size) };
            return Some(unsafe { NonNull::new_unchecked(p.cast()) });
        }
        None
    }

    #[inline]
    fn take(
        &mut self,
        size: usize,
        pages: &mut Vec<Page>,
        spare: &mut Vec<*mut u8>,
    ) -> *mut Header {
        // Not `try_take` then `grow`: the Option match reorders gc::alloc's
        // blocks.
        let p = self.free;
        if !p.is_null() {
            self.free = unsafe { (*p).class.cast_mut().cast() };
            return p;
        }
        if (self.end as usize) - (self.cursor as usize) >= size {
            let p = self.cursor;
            self.cursor = unsafe { p.add(size) };
            return p.cast();
        }
        self.grow(size, pages, spare)
    }

    #[cold]
    fn grow(
        &mut self,
        size: usize,
        pages: &mut Vec<Page>,
        spare: &mut Vec<*mut u8>,
    ) -> *mut Header {
        self.retire_cursor(size, pages);
        if spare.is_empty() {
            map_pages(spare);
        }
        let base = spare.pop().expect("map_pages filled the spare list");
        pages.push(Page { base, used: 0 });
        self.bump_through(pages, pages.len() - 1, size);
        self.take(size, pages, spare)
    }

    fn bump_through(&mut self, pages: &[Page], at: usize, size: usize) {
        let page = &pages[at];
        self.bump = at;
        unsafe {
            self.cursor = page.base.add(page.used * size);
            self.end = page.base.add(PAGE_BYTES / size * size);
        }
    }

    // Not tracked per bump: the page's high-water mark is written back only
    // when a sweep or a new page needs it.
    fn retire_cursor(&mut self, size: usize, pages: &mut [Page]) {
        if let Some(page) = pages.get_mut(self.bump) {
            page.used = (self.cursor as usize - page.base as usize) / size;
        }
        self.bump = usize::MAX;
        self.cursor = null_mut();
        self.end = null_mut();
    }
}

fn map_pages(spare: &mut Vec<*mut u8>) {
    let p = unsafe {
        libc::mmap(
            null_mut(),
            PAGE_BYTES * MAP_PAGES,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANON,
            -1,
            0,
        )
    };
    if p == libc::MAP_FAILED {
        handle_alloc_error(Layout::new::<[u8; PAGE_BYTES]>());
    }
    spare.extend(
        (0..MAP_PAGES)
            .rev()
            .map(|i| unsafe { p.cast::<u8>().add(i * PAGE_BYTES) }),
    );
}

/// # Safety
/// `slot` must stay valid for the rest of the program, like a global.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_gc_root(slot: *const *mut Header) {
    with_heap(|h| h.globals.push(slot));
}

/// Counts memory an object owns outside its own allocation, such as an
/// array's buffer, toward the next collection. Never collects.
pub fn account(bytes: usize) {
    with_heap(|h| h.allocated += bytes);
}

#[cfg(test)]
pub fn collections() -> u64 {
    with_heap(|h| h.collections)
}

#[cfg(test)]
pub fn live_objects() -> usize {
    with_heap(|h| {
        let mut n = h.large.len();
        for (i, (c, pages)) in h.classes.iter_mut().zip(&mut h.pages).enumerate() {
            let size = (i + 1) * GRAIN;
            c.retire_cursor(size, pages);
            for page in pages.iter() {
                for at in 0..page.used {
                    if unsafe { (*page.base.add(at * size).cast::<Header>()).class_id } != FREE {
                        n += 1;
                    }
                }
            }
        }
        n
    })
}

#[cfg(test)]
pub fn collect_now() {
    collect_with_pins(&[]);
}

#[cfg(test)]
pub fn collect_with_pins(pins: &[*const Header]) {
    // SAFETY: tests root what they keep through `pins`.
    with_heap(|h| unsafe { h.collect(pins) });
}

impl Heap {
    unsafe fn collect(&mut self, pins: &[*const Header]) {
        self.collections += 1;
        let mut frame = pleon_gc_top.load(Ordering::Relaxed);
        while !frame.is_null() {
            unsafe {
                let slots = core::slice::from_raw_parts((*frame).slots.as_ptr(), (*frame).len);
                for &p in slots {
                    self.mark(p);
                }
                frame = (*frame).prev;
            }
        }
        for &p in pins {
            unsafe { self.mark(p.cast_mut()) };
        }
        let globals = core::mem::take(&mut self.globals);
        for &slot in &globals {
            unsafe { self.mark(*slot) };
        }
        self.globals = globals;
        for &slot in crate::gvars() {
            unsafe { self.mark(*slot) };
        }
        crate::exc::roots(|p| unsafe { self.mark(p) });
        crate::kernel::roots(|p| unsafe { self.mark(p) });
        crate::fiber::roots(|p| unsafe { self.mark(p) });
        // Not marked: static objects are never swept, but what they hold is.
        for &obj in crate::statics() {
            unsafe { self.trace(obj) };
        }
        while let Some(obj) = self.marks.pop() {
            unsafe { self.trace(obj) };
        }
        let mut live = 0;
        for (i, (class, pages)) in self.classes.iter_mut().zip(&mut self.pages).enumerate() {
            live += unsafe { class.sweep((i + 1) * GRAIN, pages, self.stress, &mut self.spare) };
        }
        let stress = self.stress;
        self.large.retain(|&(p, layout)| unsafe {
            let header = p.as_ptr();
            if (*header).flags & FLAG_MARK != 0 {
                (*header).flags &= !FLAG_MARK;
                live += layout.size() + owned_bytes(header);
                return true;
            }
            release(header, layout.size(), stress);
            alloc::alloc::dealloc(header.cast(), layout);
            false
        });
        self.allocated = 0;
        self.threshold = next_threshold(live, stress);
        let in_use: usize = self.pages.iter().map(Vec::len).sum();
        // Not past the next budget: the coming cycle allocates at most
        // `threshold` bytes, so more spare pages than that only hold RSS.
        let keep = (self.threshold / PAGE_BYTES).max(in_use).max(16);
        while self.spare.len() > keep {
            let page = self.spare.pop().expect("longer than the bound");
            unsafe { libc::munmap(page.cast(), PAGE_BYTES) };
        }
    }

    fn alloc_large(&mut self, layout: Layout, zeroed: bool) -> NonNull<Header> {
        let raw = unsafe {
            if zeroed {
                alloc::alloc::alloc_zeroed(layout)
            } else {
                alloc::alloc::alloc(layout)
            }
        };
        let Some(p) = NonNull::new(raw.cast::<Header>()) else {
            handle_alloc_error(layout);
        };
        self.allocated += layout.size();
        self.large.push((p, layout));
        p
    }
}

impl Class {
    unsafe fn sweep(
        &mut self,
        size: usize,
        pages: &mut Vec<Page>,
        poison: bool,
        spare: &mut Vec<*mut u8>,
    ) -> usize {
        self.retire_cursor(size, pages);
        let mut live = 0;
        let mut head: *mut Header = null_mut();
        let mut tail: *mut *mut Header = &mut head;
        let mut at = 0;
        while at < pages.len() {
            let page = &pages[at];
            let mut page_head: *mut Header = null_mut();
            let mut page_tail: *mut *mut Header = null_mut();
            let (mut page_live, mut owned) = (0, 0);
            for slot in 0..page.used {
                unsafe {
                    let obj = page.base.add(slot * size).cast::<Header>();
                    if (*obj).class_id != FREE {
                        if (*obj).flags & FLAG_MARK != 0 {
                            (*obj).flags &= !FLAG_MARK;
                            page_live += 1;
                            owned += owned_bytes(obj);
                            continue;
                        }
                        release(obj, size, poison);
                        (*obj).class_id = FREE;
                    }
                    (*obj).class = null();
                    if page_tail.is_null() {
                        page_head = obj;
                    } else {
                        *page_tail = obj;
                    }
                    page_tail = (&raw mut (*obj).class).cast();
                }
            }
            if page_live == 0 && pages.len() > 1 {
                spare.push(pages.swap_remove(at).base);
                continue;
            }
            if page_live == 0 {
                pages[at].used = 0;
            } else if !page_head.is_null() {
                unsafe { *tail = page_head };
                tail = page_tail;
            }
            live += page_live * size + owned;
            at += 1;
        }
        self.free = head;
        // Not a new page: the first page with untouched slots keeps bumping.
        if let Some(i) = (0..pages.len()).find(|&i| pages[i].used < PAGE_BYTES / size) {
            self.bump_through(pages, i, size);
        }
        live
    }
}

impl Heap {
    // SAFETY: `p` must be null, a tagged immediate or a live object.
    unsafe fn mark(&mut self, p: *mut Header) {
        // Not only null: slots of union type hold tagged immediates too.
        if !crate::is_object(p as usize as u64) {
            return;
        }
        // SAFETY: the caller passes a live object; static ones are read-only.
        unsafe {
            if (*p).flags & (FLAG_STATIC | FLAG_MARK) != 0 {
                return;
            }
            (*p).flags |= FLAG_MARK;
        }
        self.marks.push(p);
    }

    // SAFETY: `obj` must be live and marked.
    unsafe fn trace(&mut self, obj: *mut Header) {
        // SAFETY: the object is live, and its class says where its pointers are.
        unsafe {
            match (*obj).class_id {
                CLASS_STRING | CLASS_INTEGER | CLASS_FLOAT => {}
                CLASS_HASH => crate::hash::objects(obj.cast(), |p| self.mark(p)),
                CLASS_FIBER => crate::fiber::trace(obj, |p| self.mark(p)),
                CLASS_ARRAY => {
                    let arr = obj.cast::<RArray>();
                    let elem = ((*obj).flags >> ELEM_SHIFT) & 0xff;
                    if crate::holds_objects(elem) {
                        for i in 0..(*arr).len as usize {
                            self.mark((*arr).ptr.add(i).cast::<*mut Header>().read());
                        }
                    }
                }
                _ => {
                    let class = (*obj).class;
                    let slots = obj.add(1).cast::<*mut Header>();
                    for i in 1..=*class as usize {
                        self.mark(slots.add(*class.add(i) as usize).read());
                    }
                }
            }
        }
    }
}

// SAFETY: `obj` must be live.
unsafe fn owned_bytes(obj: *mut Header) -> usize {
    // SAFETY: the caller passes a live object.
    unsafe {
        match (*obj).class_id {
            CLASS_ARRAY => {
                let gap = crate::array_gap((*obj).flags);
                ((*obj.cast::<RArray>()).cap as usize + gap) * size_of::<u64>()
            }
            CLASS_HASH => crate::hash::owned_bytes(obj.cast()),
            CLASS_STRING => (*obj.cast::<crate::RString>()).cap,
            CLASS_FIBER => crate::fiber::owned_bytes(obj),
            CLASS_INTEGER if crate::bignum::is_big(obj) => crate::bignum::owned_bytes(obj),
            _ => 0,
        }
    }
}

unsafe fn release(obj: *mut Header, size: usize, poison: bool) {
    // SAFETY: nothing reaches the object any more, so its memory is ours.
    unsafe {
        if (*obj).class_id == CLASS_ARRAY {
            let arr = obj.cast::<RArray>();
            let gap = crate::array_gap((*arr).header.flags);
            if (*arr).cap as usize + gap > 0 {
                let words = (*arr).cap as usize + gap;
                let buffer = Layout::array::<u64>(words).expect("allocated before");
                dealloc((*arr).ptr.sub(gap).cast(), buffer);
            }
        }
        if (*obj).class_id == CLASS_HASH {
            crate::hash::free(obj.cast());
        }
        if (*obj).class_id == CLASS_STRING {
            crate::string::free(obj.cast());
        }
        if crate::bignum::is_big(obj) {
            crate::bignum::drop_big(obj);
        }
        if (*obj).class_id == CLASS_FIBER {
            crate::fiber::release(obj);
        }
        // Not left as is under stress: a use after free then reads garbage
        // and fails the test instead of passing by luck.
        if poison {
            obj.cast::<u8>().write_bytes(0xdd, size);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{ELEM_STRING, RString, StringObj, pleon_rt_array_grow, pleon_rt_array_new};

    // Not parallel: `pleon_gc_top` is one global, and a frame pushed by one
    // test must not be walked by another thread's collection. Shared with the
    // fiber tests, which allocate and collect too.
    pub(crate) static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    static CLASS: [u32; 2] = [1, 1];

    fn string(s: &str) -> *mut Header {
        crate::pleon_rt_int_to_s(s.len() as i64).cast()
    }

    #[test]
    fn take_small_refuses_what_the_slow_path_must_size() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let header = size_of::<Header>();
        for size in [0, header - 8, header + 4, 20, SMALL_MAX + GRAIN, usize::MAX] {
            assert!(take_small(size).is_none(), "{size}");
        }
        for size in [header, header + GRAIN, SMALL_MAX] {
            let layout = Layout::from_size_align(size, GRAIN).unwrap();
            alloc(layout, false, &[]);
            assert!(take_small(size).is_some(), "{size}");
        }
    }

    #[test]
    fn threshold_is_three_times_live_within_bounds() {
        assert_eq!(next_threshold(0, false), MIN_THRESHOLD);
        assert_eq!(next_threshold(MIN_THRESHOLD, false), 3 * MIN_THRESHOLD);
        assert_eq!(next_threshold(100 << 20, false), 300 << 20);
        assert_eq!(next_threshold(900 << 20, false), 1 << 30);
        assert_eq!(next_threshold(2 << 30, false), 2 << 30);
        assert_eq!(next_threshold(usize::MAX, false), usize::MAX);
        assert_eq!(next_threshold(100 << 20, true), 0);
    }

    #[test]
    fn frees_what_nothing_reaches_and_keeps_what_pins_reach() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        collect_now();
        let before = live_objects();
        let kept = string("kept");
        let arr = pleon_rt_array_new(0, i64::from(ELEM_STRING));
        // SAFETY: `arr` is live, and the grown slot is below its length.
        unsafe { pleon_rt_array_grow(arr).cast::<*mut Header>().write(kept) };
        let obj = crate::alloc_zeroed(32, i64::from(crate::FIRST_USER_CLASS), CLASS.as_ptr());
        // SAFETY: the object has two slots after its header; the second holds a pointer.
        unsafe { obj.add(1).cast::<*mut Header>().add(1).write(arr.cast()) };
        let _garbage = (string("a"), string("b"), pleon_rt_array_new(4, 0));
        collect_with_pins(&[obj.cast_const()]);
        assert_eq!(live_objects(), before + 3);
        // SAFETY: the pinned object reaches the array, which reaches the string.
        unsafe {
            assert_eq!((*kept).class_id, crate::CLASS_STRING);
            assert_eq!((*arr.cast::<Header>()).flags & FLAG_MARK, 0);
            assert_eq!((*arr.cast::<Header>()).flags >> ELEM_SHIFT, ELEM_STRING);
            assert_eq!(RString::bytes(kept.cast()), b"4");
        }
        collect_now();
        assert_eq!(live_objects(), before);
    }

    #[test]
    fn a_swept_slot_is_handed_out_again() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        collect_now();
        let garbage = crate::alloc_zeroed(32, i64::from(crate::FIRST_USER_CLASS), CLASS.as_ptr());
        collect_now();
        let next = crate::alloc_zeroed(32, i64::from(crate::FIRST_USER_CLASS), CLASS.as_ptr());
        assert_eq!(next, garbage);
        unsafe { assert!(next.add(1).cast::<*mut Header>().add(1).read().is_null()) };
    }

    #[test]
    fn pages_emptied_by_a_sweep_are_reused_by_other_classes() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        collect_now();
        let before = live_objects();
        let per_page = PAGE_BYTES / 32 + 8;
        let kept: Vec<_> = (0..per_page)
            .map(|_| crate::alloc_zeroed(32, i64::from(crate::FIRST_USER_CLASS), CLASS.as_ptr()))
            .collect();
        let pins: Vec<_> = kept.iter().step_by(2).map(|p| p.cast_const()).collect();
        collect_with_pins(&pins);
        assert_eq!(live_objects(), before + pins.len());
        let again: Vec<_> = (0..per_page)
            .map(|_| crate::alloc_zeroed(32, i64::from(crate::FIRST_USER_CLASS), CLASS.as_ptr()))
            .collect();
        let mut all: Vec<_> = pins.iter().map(|p| p.cast_mut()).chain(again).collect();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), pins.len() + per_page);
        collect_now();
        assert_eq!(live_objects(), before);
        let other = crate::alloc_zeroed(64, i64::from(crate::FIRST_USER_CLASS), CLASS.as_ptr());
        collect_with_pins(&[other.cast_const()]);
        assert_eq!(live_objects(), before + 1);
        collect_now();
        assert_eq!(live_objects(), before);
    }

    #[test]
    fn objects_past_the_largest_class_are_collected_too() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        collect_now();
        let before = live_objects();
        let big = crate::alloc_zeroed(1024, i64::from(crate::FIRST_USER_CLASS), CLASS.as_ptr());
        collect_with_pins(&[big.cast_const()]);
        assert_eq!(live_objects(), before + 1);
        collect_now();
        assert_eq!(live_objects(), before);
    }

    #[test]
    fn frames_root_their_slots() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        collect_now();
        let before = live_objects();
        let s = string("x");
        #[repr(C)]
        struct OneSlot {
            prev: *mut Frame,
            len: usize,
            slot: *mut Header,
        }
        let mut frame = OneSlot {
            prev: pleon_gc_top.load(Ordering::Relaxed),
            len: 1,
            slot: s,
        };
        pleon_gc_top.store((&raw mut frame).cast(), Ordering::Relaxed);
        collect_now();
        assert_eq!(live_objects(), before + 1);
        pleon_gc_top.store(frame.prev, Ordering::Relaxed);
        collect_now();
        assert_eq!(live_objects(), before);
        assert!(collections() >= 3);
    }

    #[test]
    fn tagged_immediates_in_roots_are_skipped() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        collect_now();
        let before = live_objects();
        let boxed =
            crate::bignum::word(dashu_int::IBig::from(i64::MAX) << 70) as usize as *mut Header;
        #[repr(C)]
        struct Slots {
            prev: *mut Frame,
            len: usize,
            slots: [usize; 5],
        }
        let mut frame = Slots {
            prev: pleon_gc_top.load(Ordering::Relaxed),
            len: 5,
            slots: [
                crate::TAG_NIL as usize,
                crate::TAG_FALSE as usize,
                crate::TAG_TRUE as usize,
                (-7i64 << 1 | 1) as usize,
                boxed as usize,
            ],
        };
        pleon_gc_top.store((&raw mut frame).cast(), Ordering::Relaxed);
        collect_now();
        assert_eq!(live_objects(), before + 1);
        pleon_gc_top.store(frame.prev, Ordering::Relaxed);
        collect_now();
        assert_eq!(live_objects(), before);
    }
}
