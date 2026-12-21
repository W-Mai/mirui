use super::*;

#[test]
fn pause_brakes_and_resume_uses_relative_time() {
    let mut motion = BrakedPhase::default();
    let period = Fixed::from_int(360);
    let speed = Fixed::from_int(90);

    let moving = motion.advance(50, 500, speed, Fixed::ONE, false, period);
    for _ in 0..11 {
        motion.advance(50, 500, speed, Fixed::ONE, true, period);
    }
    let stopped = motion.phase();
    assert!(stopped > moving);
    assert_eq!(motion.rate(), Fixed::ZERO);
    assert_eq!(
        motion.advance(50, 500, speed, Fixed::ONE, true, period),
        stopped
    );
    assert!(motion.advance(50, 500, speed, Fixed::ONE, false, period) > stopped);
    assert!(motion.rate() < Fixed::ONE);
}

#[test]
fn phase_wraps_in_both_directions() {
    let period = Fixed::from_int(360);
    let speed = Fixed::from_int(7_200);
    let mut forward = BrakedPhase::default();
    let mut reverse = BrakedPhase::default();

    let forward_phase = forward.advance(50, 1, speed, Fixed::ONE, false, period);
    let reverse_phase = reverse.advance(50, 1, speed, -Fixed::ONE, false, period);

    assert_eq!(forward_phase, Fixed::ZERO);
    assert_eq!(reverse_phase, Fixed::ZERO);
}
