use super::*;

#[test]
fn backup_exit_restores_the_origin_record_after_reordering() {
    let mut view = fixture();
    let mut manager = Manager::default();
    manager.sync(Some(&view));
    manager.input(Action::Down);
    manager.input(Action::Down);
    manager.input(Action::Refresh);
    manager.input(Action::Down);
    manager.input(Action::Confirm);
    assert_eq!(manager.tab, Tab::Backups);
    view.document.as_mut().unwrap().records.swap(1, 2);
    manager.sync(Some(&view));
    manager.input(Action::Back);
    assert_eq!(manager.tab, Tab::States);
    assert_eq!(manager.selected, 1);
    assert_eq!(manager.record().unwrap().key, "state2");
}

#[test]
fn fact_fields_are_bounded_and_conflicting_sources_never_load() {
    let mut view = fixture();
    view.document.as_mut().unwrap().records[0].source = SourceMatch::Conflict;
    let mut manager = Manager::default();
    manager.sync(Some(&view));
    manager.input(Action::Confirm);
    assert_eq!(manager.page, Page::Browse);
    assert!(manager.take_request().is_none());
    assert_eq!(manager.snapshot_fact_count(), 3);
    assert!(manager.snapshot_fact(3).is_none());
    manager.fact_height(16, Fixed::ONE);
    assert!(manager.fact_sizes.is_empty());
    manager.viewport(Fixed::from_int(9999), 1);
    assert_eq!(manager.rows, 8);
    manager.viewport(Fixed::ZERO, 0);
    assert_eq!(manager.rows, 1);
}

#[test]
fn repeated_read_failure_keeps_the_retry_route_open() {
    let mut view = fixture();
    view.document = None;
    view.error = "Read failed".into();
    let mut manager = Manager::default();
    manager.sync(Some(&view));
    assert_eq!(manager.page, Page::Failure);
    manager.input(Action::Confirm);
    assert!(matches!(
        manager.take_request(),
        Some(Request::Reload { .. })
    ));
    manager.sync(Some(&view));
    assert_eq!(manager.page, Page::Failure);
}
