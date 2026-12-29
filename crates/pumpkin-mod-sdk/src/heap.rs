//! The memory of a mod. The standard library can not be used for it, because it needs more from the
//! server than mods get.
//!
//! Sizes are rounded up to a power of two. Each has a list of free blocks, and new ones are cut from
//! the end of the memory.
use core::alloc::{GlobalAlloc, Layout};
use core::arch::wasm32;
use core::cell::UnsafeCell;
use core::panic::PanicInfo;
use core::ptr;

// The compiler uses `memcmp` and the like, which come with the target. None of them asks the server
// for anything.
#[link(name = "c")]
unsafe extern "C" {}

const PAGE: usize = 64 << 10;
const SMALLEST: usize = 16;

struct Lists {
    /// The first free block of each size. A free block starts with the address of the next one.
    free: [*mut u8; 32],
    next: usize,
    end: usize,
}

struct Heap(UnsafeCell<Lists>);

// SAFETY: A mod has a single thread.
unsafe impl Sync for Heap {}

#[global_allocator]
static HEAP: Heap = Heap(UnsafeCell::new(Lists {
    free: [ptr::null_mut(); 32],
    next: 0,
    end: 0,
}));

fn size_of_block(layout: Layout) -> Option<usize> {
    let size = layout.size().max(layout.align()).max(SMALLEST);
    size.checked_next_power_of_two()
}

// SAFETY: Every block has the size that `size_of_block` gives, is aligned to it, and is either in
// use or in the list of its size.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let Some(size) = size_of_block(layout) else {
            return ptr::null_mut();
        };
        // SAFETY: There is a single thread, and nothing here allocates.
        let lists = unsafe { &mut *self.0.get() };
        let free = &mut lists.free[size.trailing_zeros() as usize];
        if !free.is_null() {
            let block = *free;
            // SAFETY: A block in the list starts with an address.
            *free = unsafe { block.cast::<*mut u8>().read_unaligned() };
            return block;
        }
        let start = lists.next.next_multiple_of(size);
        let Some(end) = start.checked_add(size) else {
            return ptr::null_mut();
        };
        if end > lists.end {
            let pages = (end - lists.end).div_ceil(PAGE);
            let old = wasm32::memory_grow(0, pages);
            if old == usize::MAX {
                return ptr::null_mut();
            }
            lists.end = (old + pages) * PAGE;
            if lists.next == 0 {
                // The first memory starts behind what the mod came with.
                lists.next = old * PAGE;
                // SAFETY: This only starts again with the memory that is there now.
                return unsafe { self.alloc(layout) };
            }
        }
        lists.next = end;
        ptr::with_exposed_provenance_mut(start)
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        let Some(size) = size_of_block(layout) else {
            return;
        };
        // SAFETY: There is a single thread, and nothing here allocates.
        let lists = unsafe { &mut *self.0.get() };
        let free = &mut lists.free[size.trailing_zeros() as usize];
        // SAFETY: Nobody uses the block now, and it has room for an address.
        unsafe { block.cast::<*mut u8>().write_unaligned(*free) };
        *free = block;
    }
}

/// The server stops the mod and names it.
#[panic_handler]
fn stop(_: &PanicInfo<'_>) -> ! {
    wasm32::unreachable()
}
