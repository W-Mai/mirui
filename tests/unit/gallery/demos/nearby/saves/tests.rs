use super::*;
#[test]
fn list_and_modal_windows_keep_independent_viewport_capacities() {
    let mut app = App::headless(10, 10);
    let manager = app.add_model(Manager::default()).finish();
    manager.sync(Some(&fixture()));
    manager.viewport(Fixed::from_int(400), 100);
    for _ in 0..9 {
        manager.input(Action::Down);
    }
    assert_eq!(manager.list_window().len(), 4);
    manager.input(Action::Refresh);
    manager.modal_viewport(Fixed::from_int(100), 100);
    assert_eq!(manager.window().len(), 1);
    assert_eq!(manager.list_window().len(), 4);
    assert!(manager.list_window().contains(&9));
    manager.viewport(Fixed::from_int(300), 100);
    assert_eq!(manager.window().len(), 1);
    assert_eq!(manager.list_window().len(), 3);
    manager.modal_viewport(Fixed::from_int(800), 100);
    assert_eq!(manager.window().len(), manager.count().min(8));
    assert_eq!(manager.list_window().len(), 3);
}

#[test]
fn record_identity_and_scoped_effect_survive_modal_return_and_async_completion() {
    let mut m = Manager::default();
    let mut v = fixture();
    m.sync(Some(&v));
    m.input(Action::Down);
    m.input(Action::Down);
    m.input(Action::Refresh);
    assert_eq!(m.page, Page::Options);
    m.input(Action::Back);
    assert_eq!(m.selected, 2);
    m.input(Action::Confirm);
    assert_eq!(m.page, Page::Confirm(Operation::Load));
    m.input(Action::Confirm);
    assert!(
        matches!(m.take_request(),Some(Request::Manage{epoch:4,key,operation:Operation::Load,..}) if key=="state2")
    );
    v.completed = 1;
    m.sync(Some(&v));
    assert_eq!(m.selected, 2);
    assert_eq!(m.page, Page::Browse);
    m.input(Action::Right);
    assert_eq!(m.tab, Tab::Sram);
    m.input(Action::Refresh);
    assert_eq!(
        m.options()
            .iter()
            .filter(|(_, op)| *op == Some(Operation::Delete))
            .count(),
        0
    );
    m.input(Action::Back);
    m.input(Action::Right);
    assert_eq!(m.tab, Tab::Session);
    m.input(Action::Confirm);
    assert!(m.take_request().is_none());
}
#[test]
fn destructive_actions_default_to_return_and_busy_close_emits_no_file_operation() {
    let mut m = Manager::default();
    let mut v = fixture();
    m.sync(Some(&v));
    m.input(Action::Refresh);
    while m.selected + 1 < m.options().len() {
        m.input(Action::Down);
    }
    m.input(Action::Up);
    m.input(Action::Confirm);
    assert_eq!(m.page, Page::Confirm(Operation::Delete));
    assert_eq!(m.selected, 1);
    m.input(Action::Confirm);
    assert!(m.take_request().is_none());
    v.busy = true;
    m.sync(Some(&v));
    m.input(Action::Confirm);
    assert!(m.take_request().is_none());
    m.input(Action::Back);
    assert_eq!(m.take_request(), Some(Request::Close { epoch: 4 }));
    v.busy = false;
    v.epoch = 5;
    v.return_key = "state7".into();
    m.sync(Some(&v));
    assert_eq!(m.selected, 7);
    assert_eq!(m.page, Page::Browse);
}
