use super::*;
use core::cell::Cell;
std::thread_local! {
    #[cfg_attr(target_os = "android", expect(clippy::missing_const_for_thread_local, reason = "Rust 1.97 Android TLS expansion flags an explicit const initializer"))]
    static SLEPT: Cell<u64> = const { Cell::new(0) };
}

#[test]
fn blocking_and_host_scheduling_share_deadlines_and_reanchor_after_stalls() {
    let mut pacing = FramePacing {
        period_ns: 10,
        next_tick_ns: None,
        sleep_ns: |ns| SLEPT.set(SLEPT.get() + ns),
    };
    assert_eq!(pacing.remaining(100), 0);
    pacing.complete(100, true);
    assert_eq!(SLEPT.get(), 0);
    assert_eq!(pacing.remaining(104), 6);
    pacing.complete(104, true);
    assert_eq!(SLEPT.get(), 6);
    assert_eq!(pacing.remaining(112), 8);
    pacing.complete(500, false);
    assert_eq!(pacing.remaining(500), 10);
    assert_eq!(SLEPT.get(), 6);
    pacing.complete(510, false);
    assert_eq!(pacing.remaining(511), 9);
}
