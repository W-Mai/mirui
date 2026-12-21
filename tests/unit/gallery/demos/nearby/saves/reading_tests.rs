use super::*;
#[test]
fn read_only_session_scroll_is_bounded_and_never_emits_a_file_action() {
    let mut view = super::fixture();
    view.document.as_mut().unwrap().session = (0..8)
        .map(|i| Fact::new(format!("目录{i}"), "/private/session/path".repeat(12)))
        .collect();
    let mut model = Manager::default();
    model.sync(Some(&view));
    model.input(Action::Left);
    assert_eq!(model.tab, Tab::Session);
    model.reading_viewport(Fixed::from_int(100), 4);
    for i in 0..8 {
        model.fact_height(i, Fixed::from_int(48));
    }
    for _ in 0..40 {
        model.input(Action::Down);
        model.input(Action::Confirm);
    }
    assert_eq!(model.reading_offset, Fixed::from_int(344));
    assert!(model.take_request().is_none());
    model.input(Action::Right);
    assert_eq!(model.reading_offset, Fixed::ZERO);
    assert_eq!(model.tab, Tab::States);
}
