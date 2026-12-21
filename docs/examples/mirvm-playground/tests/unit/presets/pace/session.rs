use super::*;

#[test]
fn pausing_freezes_both_clock_and_distance() {
    let mut run = Pace::new();
    let start = (run.seconds, run.meters);
    run.toggle();
    run.tick();
    run.toggle();
    run.tick();
    assert_eq!((run.seconds, run.meters), (start.0 + 1, start.1 + 3));
}

#[test]
fn finishing_then_starting_a_new_run_clears_distance() {
    let mut run = Pace::new();
    run.seconds = run.goal * 60 - 1;
    run.toggle();
    run.tick();
    assert!(!run.moving);
    run.toggle();
    assert!(run.moving);
    assert_eq!((run.seconds, run.meters), (0, 0));
}
