//! Thread-local allocation tracking and deterministic OOM fault injection.
//!
//! Install once per test binary via [`crate::install_tracking_allocator!()`].
//! Counters live in thread-local storage so tests in a consolidated binary can
//! run concurrently without cross-thread interference.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

/// Snapshot of thread-local allocation activity inside a tracked closure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AllocationStats {
    /// Number of `alloc`, `alloc_zeroed`, and `realloc` calls.
    pub count: usize,
    /// Number of `dealloc` calls.
    pub dealloc_count: usize,
    /// Total requested bytes across `alloc`, `alloc_zeroed`, and `realloc`.
    pub allocated: usize,
    /// Total bytes released across `dealloc` and the prior size of `realloc`.
    pub freed: usize,
    /// Peak positive live bytes (`allocated.saturating_sub(freed)`) observed in the window.
    pub peak_live_bytes: usize,
}

impl AllocationStats {
    /// Net allocation count (`count - dealloc_count`).
    ///
    /// Note that `realloc` increments `count` without incrementing `dealloc_count`;
    /// use [`Self::net_live_bytes`] when reallocations may occur inside the tracked region.
    #[inline]
    pub const fn net_live_allocations(&self) -> isize {
        self.count as isize - self.dealloc_count as isize
    }

    /// Net retained bytes (`allocated - freed`) inside the tracked closure.
    #[inline]
    pub const fn net_live_bytes(&self) -> isize {
        self.allocated as isize - self.freed as isize
    }
}

/// Workspace-wide `GlobalAlloc` delegating to [`System`] with TLS accounting.
pub struct TrackingAllocator;

std::thread_local! {
    #[cfg_attr(target_os = "android", expect(clippy::missing_const_for_thread_local, reason = "Rust 1.97 Android TLS expansion flags an explicit const initializer"))]
    static TRACK: Cell<bool> = const { Cell::new(false) };
    #[cfg_attr(target_os = "android", expect(clippy::missing_const_for_thread_local, reason = "Rust 1.97 Android TLS expansion flags an explicit const initializer"))]
    static STATS: Cell<AllocationStats> = const {
        Cell::new(AllocationStats {
            count: 0,
            dealloc_count: 0,
            allocated: 0,
            freed: 0,
            peak_live_bytes: 0,
        })
    };
    #[cfg_attr(target_os = "android", expect(clippy::missing_const_for_thread_local, reason = "Rust 1.97 Android TLS expansion flags an explicit const initializer"))]
    static FAIL_AFTER: Cell<Option<usize>> = const { Cell::new(None) };
    #[cfg_attr(target_os = "android", expect(clippy::missing_const_for_thread_local, reason = "Rust 1.97 Android TLS expansion flags an explicit const initializer"))]
    static FAIL_SIZE: Cell<Option<usize>> = const { Cell::new(None) };
}

fn allocation_allowed(size: usize) -> bool {
    let blocked_by_size = FAIL_SIZE
        .try_with(|target| {
            if target.get() == Some(size) {
                target.set(None);
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
    if blocked_by_size {
        return false;
    }
    FAIL_AFTER
        .try_with(|remaining| match remaining.get() {
            None => true,
            Some(0) => false,
            Some(count) => {
                remaining.set(Some(count - 1));
                true
            }
        })
        .unwrap_or(true)
}

fn record(allocated: usize, freed: usize, is_alloc: bool, is_dealloc: bool) {
    let _ = TRACK.try_with(|tracking| {
        if tracking.get() {
            let _ = STATS.try_with(|slot| {
                let mut stats = slot.get();
                if is_alloc {
                    stats.count += 1;
                }
                if is_dealloc {
                    stats.dealloc_count += 1;
                }
                stats.allocated += allocated;
                stats.freed += freed;
                let live = stats.allocated.saturating_sub(stats.freed);
                if live > stats.peak_live_bytes {
                    stats.peak_live_bytes = live;
                }
                slot.set(stats);
            });
        }
    });
}

unsafe impl GlobalAlloc for TrackingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !allocation_allowed(layout.size()) {
            return core::ptr::null_mut();
        }
        record(layout.size(), 0, true, false);
        // SAFETY: `layout` is forwarded unchanged to the system allocator.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if !allocation_allowed(layout.size()) {
            return core::ptr::null_mut();
        }
        record(layout.size(), 0, true, false);
        // SAFETY: `layout` is forwarded unchanged to the system allocator.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        record(0, layout.size(), false, true);
        // SAFETY: `ptr` and `layout` came from this allocator's system delegate.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if !allocation_allowed(new_size) {
            return core::ptr::null_mut();
        }
        record(new_size, layout.size(), true, false);
        // SAFETY: `ptr` and `layout` came from this allocator's system delegate.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// Install [`TrackingAllocator`] as the binary's `#[global_allocator]`.
#[macro_export]
macro_rules! install_tracking_allocator {
    () => {
        #[global_allocator]
        static __MIRUI_TRACKING_ALLOCATOR: $crate::alloc_track::TrackingAllocator =
            $crate::alloc_track::TrackingAllocator;
    };
}

struct StopTracking(bool);

impl Drop for StopTracking {
    fn drop(&mut self) {
        let _ = TRACK.try_with(|tracking| tracking.set(self.0));
    }
}

/// Enable or disable thread-local allocation tracking without scoping to a single closure.
pub fn set_tracking_enabled(enabled: bool) {
    let _ = TRACK.try_with(|tracking| tracking.set(enabled));
}

/// Reset current thread's tracking counters and peak live-byte watermark to zero.
pub fn reset_tracking_window() {
    let _ = STATS.try_with(|slot| slot.set(AllocationStats::default()));
}

/// Read the current thread's [`AllocationStats`] snapshot.
pub fn current_tracking_stats() -> AllocationStats {
    STATS.try_with(Cell::get).unwrap_or_default()
}

/// Execute `run` and return both its result and full [`AllocationStats`].
pub fn tracked_stats<R>(run: impl FnOnce() -> R) -> (R, AllocationStats) {
    STATS.with(|slot| slot.set(AllocationStats::default()));
    let prev = TRACK.with(|tracking| tracking.replace(true));
    let guard = StopTracking(prev);
    let result = run();
    drop(guard);
    (result, STATS.with(Cell::get))
}

/// Execute `run` and return only [`AllocationStats`].
pub fn tracked_storage(run: impl FnOnce()) -> AllocationStats {
    tracked_stats(run).1
}

/// Execute `run` and return the number of allocations and reallocations.
pub fn tracked_allocations(run: impl FnOnce()) -> usize {
    tracked_stats(run).1.count
}

/// Execute `run` and return `(result, allocation_count)`.
pub fn tracked_allocations_with<R>(run: impl FnOnce() -> R) -> (R, usize) {
    let (result, stats) = tracked_stats(run);
    (result, stats.count)
}

/// Number of allocations/reallocations and the sum of requested sizes.
/// The byte count includes all requests, even those freed within the call.
pub fn tracked_requests(run: impl FnOnce()) -> (usize, usize) {
    let stats = tracked_stats(run).1;
    (stats.count, stats.allocated)
}

/// Net bytes allocated minus freed on the current thread during `run`.
pub fn tracked_retained_bytes(run: impl FnOnce()) -> isize {
    let stats = tracked_stats(run).1;
    stats.allocated as isize - stats.freed as isize
}

/// Fail the next allocation whose exact size equals `size` on the current thread.
/// Returns `(result, triggered)`.
pub fn failing_next_allocation_of_size<R>(size: usize, run: impl FnOnce() -> R) -> (R, bool) {
    struct Restore(Option<usize>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = FAIL_SIZE.try_with(|slot| slot.set(self.0));
        }
    }
    let prev = FAIL_SIZE.with(|slot| slot.replace(Some(size)));
    let restore = Restore(prev);
    let result = run();
    let triggered = FAIL_SIZE.with(Cell::get).is_none();
    drop(restore);
    (result, triggered)
}

/// Allow `successful` allocations on the current thread, then return null on
/// subsequent allocations until `run` finishes or unwinds.
pub fn failing_allocations_after<R>(successful: usize, run: impl FnOnce() -> R) -> R {
    struct Restore(Option<usize>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = FAIL_AFTER.try_with(|remaining| remaining.set(self.0));
        }
    }
    let restore = Restore(FAIL_AFTER.with(|remaining| remaining.replace(Some(successful))));
    let result = run();
    drop(restore);
    result
}
