use super::*;

#[test]
fn commit_keeps_latest_value() {
    let mut drag = DragTransaction::begin(4);
    drag.update(7);
    assert_eq!(drag.commit(), 7);
}

#[test]
fn cancel_restores_original_value() {
    let mut drag = DragTransaction::begin(4);
    drag.update(7);
    assert_eq!(drag.cancel(), 4);
}
