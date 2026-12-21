use super::*;

#[test]
fn fractional_time_survives_between_frames() {
    let mut clock = BoundedClock::new(100, 60, 8);
    assert_eq!(clock.steps(6, true), 0);
    assert_eq!(clock.steps(6, true), 1);
    assert_eq!(clock.steps(8, true), 1);
}

#[test]
fn catch_up_is_bounded_and_drops_excess_backlog() {
    let mut clock = BoundedClock::new(120, 60, 8);
    assert_eq!(clock.steps(u16::MAX, true), 7);
    assert!(clock.carry_us < clock.step_us);
}

#[test]
fn inactive_frames_do_not_accumulate_debt() {
    let mut clock = BoundedClock::new(100, 60, 8);
    assert_eq!(clock.steps(9, true), 0);
    assert_eq!(clock.steps(20, false), 0);
    assert_eq!(clock.steps(1, true), 0);
}
