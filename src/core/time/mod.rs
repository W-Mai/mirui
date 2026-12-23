//! Single-source wall & profiling clock plumbing.
//!
//! One process, one epoch, one fn-ptr hook, one read entry. Wall-clock
//! consumers — `core::perf`, `core::log`, `FrameTimings`,
//! `SystemScheduler` profiling, `quad_perf`, and default `ecs::MonoClock`
//! — delegate here. `std` auto-anchors on first read (uptime); `no_std`
//! needs `set_clock(f)` from a board plugin.
//!
//! For deterministic simulation or headless testing, use an instance-local
//! [`crate::ecs::MonoClock::manual`] (or `AppBuilder::manual_clock()`),
//! which isolates simulation time from this wall clock so profiling and
//! frame-phase timings continue measuring real elapsed nanoseconds.

#[cfg(feature = "std")]
mod imp {
    use std::sync::OnceLock;
    use web_time::Instant;

    static EPOCH: OnceLock<Instant> = OnceLock::new();

    pub fn try_clock_now_ns() -> Option<u64> {
        Some(EPOCH.get_or_init(Instant::now).elapsed().as_nanos() as u64)
    }

    pub fn is_clock_installed() -> bool {
        true
    }

    /// API symmetry with the no_std imp; std auto-anchors.
    pub fn set_clock(_f: fn() -> u64) {}
}

#[cfg(not(feature = "std"))]
mod imp {
    struct State {
        clock: usize,
    }

    static mut STATE: State = State { clock: 0 };

    fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
        critical_section::with(|_| {
            #[allow(static_mut_refs)]
            unsafe {
                f(&mut STATE)
            }
        })
    }

    pub fn set_clock(f: fn() -> u64) {
        with_state(|s| s.clock = f as usize);
    }

    fn read_clock() -> Option<fn() -> u64> {
        let raw = with_state(|s| s.clock);
        if raw == 0 {
            None
        } else {
            // SAFETY: only `set_clock` writes this slot, only with a
            // valid `fn() -> u64` cast to usize.
            Some(unsafe { core::mem::transmute::<usize, fn() -> u64>(raw) })
        }
    }

    pub fn try_clock_now_ns() -> Option<u64> {
        read_clock().map(|f| f())
    }

    pub fn is_clock_installed() -> bool {
        with_state(|s| s.clock) != 0
    }
}

pub use imp::{is_clock_installed, set_clock, try_clock_now_ns};

/// Returns 0 both before the first tick and when no clock is installed;
/// disambiguate with `is_clock_installed`.
#[mirui::native]
pub fn clock_now_ns() -> u64 {
    try_clock_now_ns().unwrap_or(0)
}

#[cfg(test)]
#[path = "../../../tests/unit/core/time/tests.rs"]
mod tests;
