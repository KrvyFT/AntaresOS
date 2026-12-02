use core::{
    alloc::{GlobalAlloc, Layout},
    cell::RefCell,
    ptr::{self, NonNull},
};

use cortex_m::interrupt::{self, Mutex};
use linked_list_allocator::Heap;

struct KernelAllocator(Mutex<RefCell<Heap>>);

#[global_allocator]
static ALLOCATOR: KernelAllocator = KernelAllocator(Mutex::new(RefCell::new(Heap::empty())));

// SAFETY: All access to the free list is serialized on the single core by
// masking interrupts. NMI and HardFault handlers must never allocate.
unsafe impl GlobalAlloc for KernelAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        interrupt::free(|cs| {
            self.0
                .borrow(cs)
                .borrow_mut()
                .allocate_first_fit(layout)
                .map_or(ptr::null_mut(), NonNull::as_ptr)
        })
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        interrupt::free(|cs| {
            // SAFETY: GlobalAlloc callers supply a live allocation and its original layout.
            unsafe {
                self.0
                    .borrow(cs)
                    .borrow_mut()
                    .deallocate(NonNull::new_unchecked(ptr), layout)
            }
        })
    }
}

// SAFETY: Call once during startup, before any allocations.
pub(super) unsafe fn init() {
    unsafe extern "C" {
        static mut __heap_start: u8;
        static __heap_end: u8;
    }
    let start = &raw mut __heap_start;
    let size = (&raw const __heap_end).addr() - start.addr();
    interrupt::free(|cs| {
        // SAFETY: The linker reserves this entire range exclusively for the kernel heap.
        unsafe { ALLOCATOR.0.borrow(cs).borrow_mut().init(start, size) }
    });
}
