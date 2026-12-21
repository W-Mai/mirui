use super::*;

#[test]
fn unknown_velocity_is_distinct_from_measured_zero() {
    let mut samples = VelocityTracker::default();
    assert_eq!(samples.velocity(0), None);
    samples.record(Fixed::ZERO, Fixed::ZERO, 0);
    assert_eq!(samples.velocity(0), None);
    samples.record(Fixed::ZERO, Fixed::ZERO, 8);
    assert_eq!(samples.velocity(8), Some((Fixed::ZERO, Fixed::ZERO)));
}

#[test]
fn wheel_velocity_accumulates_batched_displacement_without_position_drift() {
    let mut samples = VelocityTracker::default();
    for time in 0..128 {
        samples.record_delta(4.into(), (-4).into(), time * 8);
        samples.record_delta(4.into(), (-4).into(), time * 8);
    }
    assert_eq!(
        samples.velocity(127 * 8),
        Some((1000.into(), (-1000).into()))
    );
    assert!(
        samples
            .samples
            .iter()
            .all(|sample| sample.x.abs() < Fixed::from_int(32))
    );
}

#[test]
fn release_velocity_uses_time_and_expires_after_a_pause() {
    for interval in [4, 8, 16] {
        let mut samples = VelocityTracker::default();
        for i in 0..4 {
            samples.record(
                Fixed::ZERO,
                Fixed::from_int(100 - i * interval),
                (i * interval) as u32,
            );
        }
        assert_eq!(
            samples.velocity((3 * interval) as u32).unwrap().1,
            Fixed::from_int(1000)
        );
        assert_eq!(samples.velocity((3 * interval) as u32 + WINDOW_MS), None);
    }
}

#[test]
fn batched_samples_and_clock_wrap_do_not_invent_velocity() {
    let mut samples = VelocityTracker::default();
    samples.record(Fixed::ZERO, 100.into(), u32::MAX - 7);
    samples.record(Fixed::ZERO, 90.into(), u32::MAX - 7);
    assert_eq!(samples.velocity(u32::MAX - 7), None);
    samples.record(Fixed::ZERO, 82.into(), 0);
    assert_eq!(samples.velocity(0).unwrap().1, Fixed::from_int(1000));
}
