//! Regression coverage for the time-plumbing spec:
//! `mirui::info!` timestamps must be non-zero and monotonic on std,
//! even without any clock plugin installed. Instance-local
//! `MonoClock::manual` advances deterministic simulation time without
//! perturbing the process wall clock used by logging and profiling.

use mirui::core::log::sinks::RingBufferSink;
use mirui::core::log::{Level, clear_sinks, install_sink, set_max_level};
use mirui::core::time::{clock_now_ns, is_clock_installed};
use mirui::ecs::MonoClock;

#[test]
fn std_auto_anchors_first_log_and_stays_monotonic() {
    let _serial = crate::GLOBAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_sinks();
    set_max_level(Level::Info);
    let sink = RingBufferSink::new(4);
    let handle = sink.handle();
    install_sink(Box::new(sink));

    assert!(is_clock_installed(), "std auto-anchors");

    mirui::info!("first");
    std::thread::sleep(std::time::Duration::from_millis(2));
    mirui::info!("second");

    let recs = handle.records();
    assert_eq!(recs.len(), 2);
    // A ~1 µs anchor delay is enough to prove the epoch is real; the
    // key assertion is strict monotonic growth on the second event.
    assert!(
        recs[1].time_ns > recs[0].time_ns,
        "second time_ns {} must exceed first {}",
        recs[1].time_ns,
        recs[0].time_ns,
    );
    // 2 ms sleep on any reasonable clock produces >= 500 µs of delta.
    assert!(
        recs[1].time_ns - recs[0].time_ns > 500_000,
        "delta {} ns too small — clock likely stuck",
        recs[1].time_ns - recs[0].time_ns,
    );
}

#[test]
fn manual_simulation_clock_is_isolated_from_wall_clock() {
    let _serial = crate::GLOBAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let wall_before = clock_now_ns();
    let mut sim = MonoClock::manual(42_000);
    assert!(sim.is_manual());
    assert_eq!(sim.now_ns(), 42_000);
    assert_eq!(sim.advance_ms(10), 42_000 + 10_000_000);
    sim.set_ns(1);
    assert_eq!(sim.now_ns(), 1);

    let wall_after = clock_now_ns();
    assert!(
        wall_after >= wall_before,
        "wall clock regressed across manual clock operations: before={wall_before} after={wall_after}"
    );
    assert_ne!(
        wall_after, 1,
        "manual simulation clock must not override core::time::clock_now_ns"
    );
}
