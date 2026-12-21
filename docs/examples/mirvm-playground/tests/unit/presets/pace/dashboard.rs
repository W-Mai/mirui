use super::*;

#[test]
fn shortening_a_goal_never_overfills_the_dial() {
    assert_eq!(completed_ticks(0, 20), 0);
    assert_eq!(completed_ticks(600, 20), 18);
    assert_eq!(completed_ticks(1500, 20), 36);
}
