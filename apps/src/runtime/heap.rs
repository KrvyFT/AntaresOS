use core::{
    alloc::{GlobalAlloc, Layout},
    cell::UnsafeCell,
    ptr::{self, NonNull},
};

use linked_list_allocator::Heap;

struct AppAllocator(UnsafeCell<Heap>);

// SAFETY: Each app runs on one thread. All interrupt and fault handlers
// belong to the kernel and use a separate allocator.
unsafe impl Sync for AppAllocator {}

#[global_allocator]
static ALLOCATOR: AppAllocator = AppAllocator(UnsafeCell::new(Heap::empty()));

// SAFETY: The execution model above gives each call exclusive heap access.
unsafe impl GlobalAlloc for AppAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { &mut *self.0.get() }
            .allocate_first_fit(layout)
            .map_or(ptr::null_mut(), NonNull::as_ptr)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: GlobalAlloc callers supply a live allocation and its original layout.
        unsafe { (*self.0.get()).deallocate(NonNull::new_unchecked(ptr), layout) }
    }
}

// SAFETY: Call once for each newly loaded image, before entering main.
pub(super) unsafe fn init() {
    unsafe extern "C" {
        static mut __heap_start: u8;
        static __heap_end: u8;
    }
    let start = &raw mut __heap_start;
    let size = (&raw const __heap_end).addr() - start.addr();
    // SAFETY: The linker reserves this range for the app heap until the app exits.
    unsafe { (*ALLOCATOR.0.get()).init(start, size) }
}
