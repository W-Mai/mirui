use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct TrackingAllocator;

std::thread_local! {
    static TRACK_ALLOCATIONS: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

fn record_request(bytes: usize) {
    if TRACK_ALLOCATIONS.with(Cell::get) {
        ALLOCATIONS.with(|totals| {
            let (calls, requested) = totals.get();
            totals.set((calls + 1, requested + bytes));
        });
    }
}

unsafe impl GlobalAlloc for TrackingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_request(layout.size());
        // SAFETY: `layout` is forwarded unchanged to the system allocator.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` and `layout` came from this allocator's system allocation.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record_request(new_size);
        // SAFETY: the allocation remains owned by the system allocator.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: TrackingAllocator = TrackingAllocator;

pub fn tracked_allocations(run: impl FnOnce()) -> usize {
    tracked_requests(run).0
}

/// Number of allocations/reallocations and the sum of requested sizes.
/// The byte count includes all requests, even those freed within the call.
pub fn tracked_requests(run: impl FnOnce()) -> (usize, usize) {
    ALLOCATIONS.with(|totals| totals.set((0, 0)));
    TRACK_ALLOCATIONS.with(|tracking| tracking.set(true));
    run();
    TRACK_ALLOCATIONS.with(|tracking| tracking.set(false));
    ALLOCATIONS.with(Cell::get)
}
