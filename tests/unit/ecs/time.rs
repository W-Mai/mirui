use super::{FixedTimestep, MonoClock};
use crate::types::Fixed;

#[test]
fn fixed_timestep_preserves_submillisecond_cadence_on_high_refresh_displays() {
    // 60 Hz simulation driven by a 240 Hz display (4.166667 ms per frame).
    let mut stepper = FixedTimestep::from_hz(60);
    assert_eq!(stepper.step_ns(), 16_666_667);

    let mut total_steps = 0u32;
    for _ in 0..240 {
        total_steps += stepper.advance(4_166_667);
    }
    // 240 frames * 4,166,667 ns = 1,000,000,080 ns -> exact 60 simulation steps.
    assert_eq!(total_steps, 60);
    assert!(stepper.accumulator_ns() < 100);
    assert_eq!(stepper.alpha(), Fixed::ZERO);
}

#[test]
fn fixed_timestep_clamps_frame_spikes_and_prevents_spiral_of_death() {
    let mut stepper = FixedTimestep::from_ms(16)
        .with_max_frame_ns(80_000_000)
        .with_max_substeps(3);
    assert_eq!(stepper.max_frame_ns(), 80_000_000);
    assert_eq!(stepper.max_substeps(), 3);

    // 500 ms spike is clamped to 80 ms, then capped at 3 substeps (48 ms),
    // and leftover backlog is bounded strictly below one step.
    assert_eq!(stepper.advance(500_000_000), 3);
    assert!(stepper.accumulator_ns() < stepper.step_ns());
    assert!(stepper.alpha() < Fixed::ONE);

    // Next normal 16 ms frame produces exactly 1 step (no permanent backlog wave).
    assert_eq!(stepper.advance(16_000_000), 1);

    // with_max_frame_ms, with_max_frame_ns(0), and max_substeps(0) clamping guard against freezing simulation.
    let mut guarded = FixedTimestep::from_ms(10)
        .with_max_frame_ms(50)
        .with_max_substeps(0);
    assert_eq!(guarded.max_frame_ns(), 50_000_000);
    assert_eq!(guarded.max_substeps(), 1);
    assert_eq!(guarded.advance(30_000_000), 1);

    assert_eq!(
        FixedTimestep::from_ms(10)
            .with_max_frame_ns(0)
            .max_frame_ns(),
        1
    );
    assert_eq!(
        FixedTimestep::from_ms(10)
            .with_max_frame_ms(0)
            .max_frame_ns(),
        1_000_000
    );
}

#[test]
fn fixed_timestep_alpha_and_monoclock_integration_and_resync() {
    let mut clock = MonoClock::manual(10_000_000);
    let mut stepper = FixedTimestep::from_ms(20);

    // First call anchors baseline without firing a spurious step.
    assert_eq!(stepper.advance_from_clock(&clock), 0);
    assert_eq!(stepper.alpha(), Fixed::ZERO);

    // Halfway through a 20 ms step -> 0 steps, alpha == 0.5.
    clock.advance_ms(10);
    assert_eq!(stepper.advance_from_clock(&clock), 0);
    assert_eq!(stepper.alpha(), Fixed::HALF);

    // Another 15 ms -> 25 ms total -> 1 step, 5 ms remainder -> alpha == 0.25.
    clock.advance_ms(15);
    assert_eq!(stepper.advance_from_clock(&clock), 1);
    assert_eq!(stepper.alpha(), Fixed::from_ratio(1, 4));

    // Resync after suspend drops paused wall time and remainder.
    clock.advance_ms(5_000);
    stepper.resync(clock.now_ns());
    assert_eq!(stepper.accumulator_ns(), 0);
    assert_eq!(stepper.advance_from_clock(&clock), 0);

    // Reset clears anchor so the next advance_from_clock re-anchors cleanly.
    clock.advance_ms(200);
    stepper.reset();
    assert_eq!(stepper.advance_from_clock(&clock), 0);
    clock.advance_ms(40);
    assert_eq!(stepper.advance_from_clock(&clock), 2);
}

#[test]
fn fixed_timestep_advances_with_zero_heap_allocations() {
    let allocs = crate::test_support::tracked_allocations(|| {
        let mut clock = MonoClock::manual(0);
        let mut stepper = FixedTimestep::from_hz(60)
            .with_max_frame_ms(100)
            .with_max_substeps(4);
        assert_eq!(stepper.advance_from_clock(&clock), 0);
        for _ in 0..120 {
            clock.advance_ns(8_333_333);
            let _ = stepper.advance_from_clock(&clock);
            let _ = stepper.alpha();
        }
        stepper.resync(clock.now_ns());
        stepper.reset();
    });
    assert_eq!(allocs, 0, "FixedTimestep must allocate 0 bytes");
}
