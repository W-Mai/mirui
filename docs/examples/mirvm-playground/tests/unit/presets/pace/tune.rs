use super::*;

#[test]
fn goal_buttons_and_slider_share_the_same_limits() {
    let mut run = Pace::new();
    run.set_goal(15);
    assert_eq!(run.goal, 20);
    run.set_goal(65);
    assert_eq!(run.goal, 60);
}
