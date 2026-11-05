// A precise, non-moving mark-sweep collector.
//
// Roots are the shadow-stack frames generated code pushes on `pleon_gc_top`
// (one slot per pointer live across a call that may collect), plus the
// objects runtime functions pin while they allocate.

use alloc::alloc::{Layout, alloc_zeroed, dealloc, handle_alloc_error};
use core::ptr::{NonNull, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering};

use crate::prelude::*;
use crate::{
    CLASS_ARRAY, CLASS_HASH, CLASS_INTEGER, CLASS_STRING, ELEM_SHIFT, FLAG_STATIC, Header, RArray,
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

struct Heap {
    objects: Vec<(NonNull<Header>, Layout)>,
    globals: Vec<*const *mut Header>,
    marks: Vec<*mut Header>,
    allocated: usize,
    threshold: usize,
    stress: bool,
    collections: u64,
}

const EMPTY_HEAP: Heap = Heap {
    objects: Vec::new(),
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
    with_heap(|h| h.stress = stress);
}

/// An object of `layout`, owned by the collector, zeroed if asked. May collect
/// first, keeping `pins` and what they reach alive.
pub fn alloc(layout: Layout, zeroed: bool, pins: &[*const Header]) -> NonNull<Header> {
    with_heap(|h| {
        if h.stress || h.allocated >= h.threshold {
            // SAFETY: every root generated code holds is in a pushed frame,
            // and `pins` are the objects the caller still reads.
            unsafe { h.collect(pins) };
        }
        // SAFETY: callers ask for at least a header, so the size is non-zero.
        let raw = unsafe {
            if zeroed {
                alloc_zeroed(layout)
            } else {
                alloc::alloc::alloc(layout)
            }
        };
        let Some(p) = NonNull::new(raw.cast::<Header>()) else {
            handle_alloc_error(layout);
        };
        h.allocated += layout.size();
        h.objects.push((p, layout));
        p
    })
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
    with_heap(|h| h.objects.len())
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
    // SAFETY: every object reachable from the roots must be live.
    unsafe fn collect(&mut self, pins: &[*const Header]) {
        self.collections += 1;
        let mut frame = pleon_gc_top.load(Ordering::Relaxed);
        while !frame.is_null() {
            // SAFETY: generated code links only live frames, each with `len` slots.
            unsafe {
                let slots = core::slice::from_raw_parts((*frame).slots.as_ptr(), (*frame).len);
                for &p in slots {
                    self.mark(p);
                }
                frame = (*frame).prev;
            }
        }
        for &p in pins {
            // SAFETY: pinned objects are live.
            unsafe { self.mark(p.cast_mut()) };
        }
        let globals = core::mem::take(&mut self.globals);
        for &slot in &globals {
            // SAFETY: a rooted global outlives the program's collections.
            unsafe { self.mark(*slot) };
        }
        self.globals = globals;
        // SAFETY: the pending exception is live until it is rescued.
        crate::exc::roots(|p| unsafe { self.mark(p) });
        crate::kernel::roots(|p| unsafe { self.mark(p) });
        // Not marked: static objects are never swept, but what they hold is.
        for &obj in crate::statics() {
            // SAFETY: the glue's static objects are live and have a class descriptor.
            unsafe { self.trace(obj) };
        }
        while let Some(obj) = self.marks.pop() {
            // SAFETY: only live objects are pushed.
            unsafe { self.trace(obj) };
        }
        let mut live = 0;
        self.objects.retain(|&(p, layout)| {
            // SAFETY: the heap owns every object in the list.
            unsafe {
                let header = p.as_ptr();
                if (*header).flags & FLAG_MARK != 0 {
                    (*header).flags &= !FLAG_MARK;
                    live += layout.size() + owned_bytes(header);
                    return true;
                }
                free(header, layout, self.stress);
                false
            }
        });
        self.allocated = 0;
        self.threshold = live.max(MIN_THRESHOLD);
    }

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
                CLASS_STRING | CLASS_INTEGER => {}
                CLASS_HASH => crate::hash::objects(obj.cast(), |p| self.mark(p)),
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
            CLASS_ARRAY => (*obj.cast::<RArray>()).cap as usize * size_of::<u64>(),
            CLASS_HASH => crate::hash::owned_bytes(obj.cast()),
            _ => 0,
        }
    }
}

// SAFETY: `obj` must be unreachable and allocated by `alloc` with `layout`.
unsafe fn free(obj: *mut Header, layout: Layout, poison: bool) {
    // SAFETY: nothing reaches the object any more, so its memory is ours.
    unsafe {
        if (*obj).class_id == CLASS_ARRAY {
            let arr = obj.cast::<RArray>();
            if (*arr).cap > 0 {
                let buffer = Layout::array::<u64>((*arr).cap as usize).expect("allocated before");
                dealloc((*arr).ptr.cast(), buffer);
            }
        }
        if (*obj).class_id == CLASS_HASH {
            crate::hash::free(obj.cast());
        }
        // Not left as is under stress: a use after free then reads garbage
        // and fails the test instead of passing by luck.
        if poison {
            obj.cast::<u8>().write_bytes(0xdd, layout.size());
        }
        dealloc(obj.cast(), layout);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ELEM_STRING, RString, StringObj, pleon_rt_alloc, pleon_rt_array_grow, pleon_rt_array_new,
    };

    // Not parallel: `pleon_gc_top` is one global, and a frame pushed by one
    // test must not be walked by another thread's collection.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    static CLASS: [u32; 2] = [1, 1];

    fn string(s: &str) -> *mut Header {
        crate::pleon_rt_int_to_s(s.len() as i64).cast()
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
        let obj = pleon_rt_alloc(32, i64::from(crate::FIRST_USER_CLASS), CLASS.as_ptr());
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
        let boxed = crate::pleon_rt_box_int(i64::MAX).cast::<Header>();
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
