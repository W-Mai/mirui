use super::*;

#[test]
fn choosing_a_session_reuses_its_duration() {
    let mut run = Pace::new();
    run.show(Page::Activity);
    run.show(Page::Session(1));
    run.use_goal(1);
    assert_eq!(run.goal, 41);
    assert_eq!(run.page, Page::Run);
    assert!(run.back);
}
