use super::*;

#[test]
fn the_action_changes_at_the_finish_line() {
    assert_eq!(action_label(true, 1199, 20), "Pause");
    assert_eq!(action_label(false, 1199, 20), "Resume");
    assert_eq!(action_label(false, 1200, 20), "New run");
}
