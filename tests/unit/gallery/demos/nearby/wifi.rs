use super::*;

#[test]
fn loading_span_stays_bounded_and_continuous_across_reversals() {
    let mut previous = loading_span(0);
    for now in (16..=6000).step_by(16) {
        let span = loading_span(now);
        assert!(span.0 >= Fixed::ZERO && span.1 <= Fixed::ONE);
        assert!(span.1 - span.0 >= Fixed::from_ratio(19, 100));
        assert!((span.0 - previous.0).abs() < Fixed::from_ratio(1, 20));
        assert!((span.1 - previous.1).abs() < Fixed::from_ratio(1, 20));
        previous = span;
    }
}

#[test]
fn four_layers_cover_printable_ascii_and_apostrophe_follows_l() {
    let mut editor = Editor::default();
    let mut seen = [false; 95];
    seen[0] = true;
    for mode in 0..4 {
        editor.mode = mode;
        for index in 0..30 {
            let ch = editor.character(index);
            seen[ch as usize - 32] = true;
        }
    }
    assert!(seen.into_iter().all(|value| value));
    editor.mode = 0;
    assert_eq!(editor.character(18), 'l');
    assert_eq!(editor.character(19), '\'');
    editor.mode = 1;
    assert_eq!(editor.character(19), '\'');
}

#[test]
fn editor_borrows_exact_text_and_returns_framework_edit_intents() {
    let mut editor = Editor::default();
    assert_eq!(editor.text(false, "  'camp'  "), "**********");
    editor.input(Action::Auxiliary);
    assert_eq!(editor.text(false, "  'camp'  "), "  'camp'  ");
    assert!(editor.submit(Page::Password, "  'camp'  "));
    assert!(!editor.submit(Page::Password, "short"));
    assert!(matches!(
        editor.input(Action::Refresh),
        Some(Edit::Backspace)
    ));
    assert!(matches!(editor.input(Action::Start), Some(Edit::Submit)));
    assert!(editor.submit(Page::Password, &"a".repeat(64)));
    assert!(!editor.submit(Page::Hidden, &"a".repeat(64)));
}

#[test]
fn every_keyboard_selection_stays_in_range() {
    for start in 0..35 {
        for action in [Action::Up, Action::Down, Action::Left, Action::Right] {
            let mut editor = Editor {
                selected: start,
                ..Editor::default()
            };
            editor.input(action);
            assert!(editor.selected < 35);
        }
    }
}

#[test]
fn cancellation_is_coalesced_restores_prior_connection_and_clears_draft() {
    let mut state = State::default();
    state.open(false);
    state.select(2);
    state.input(Action::Confirm);
    assert_eq!(state.page, Page::Password);
    assert!(state.submit("password"));
    assert_eq!(state.page, Page::Connecting);
    state.input(Action::Back);
    state.tick(300);
    state.input(Action::Back);
    state.tick(400);
    assert_eq!(state.page, Page::Restoring);
    state.input(Action::Back);
    state.tick(700);
    assert_eq!(state.page, Page::List);
    assert_eq!(state.selected, 2);
    assert_eq!(state.connected, Some(0));
}

#[test]
fn success_saved_reconnect_wrong_password_and_forget_have_distinct_paths() {
    let mut state = State::default();
    state.set_scenario(Scenario::WrongPassword);
    state.select(2);
    state.input(Action::Confirm);
    assert!(state.submit("password"));
    state.tick(700);
    state.tick(700);
    assert_eq!(state.page, Page::Password);
    assert_eq!(state.connected, Some(0));
    state.scenario = Scenario::Normal;
    assert!(state.submit("password"));
    state.tick(700);
    state.tick(700);
    assert_eq!(state.page, Page::Success);
    state.input(Action::Back);
    state.input(Action::Confirm);
    assert_eq!(state.page, Page::Details);
    state.select(1);
    state.input(Action::Confirm);
    assert_eq!(state.page, Page::Forget);
    state.input(Action::Confirm);
    assert_eq!(state.page, Page::Details);
    assert_eq!(state.selected, 1);
    state.input(Action::Confirm);
    state.select(1);
    state.input(Action::Confirm);
    assert_eq!(state.page, Page::List);
    assert!(!state.row(2).unwrap().saved);
    assert!(state.connected.is_none());
}

#[test]
fn hidden_network_flows_through_security_and_preserves_name_after_success() {
    let mut state = State::default();
    state.open(false);
    state.select(4);
    state.input(Action::Confirm);
    assert_eq!(state.page, Page::Hidden);
    assert!(state.submit("  Hidden's Wi-Fi  "));
    assert_eq!(state.page, Page::Security);
    state.select(1);
    state.input(Action::Confirm);
    state.tick(700);
    state.tick(700);
    assert_eq!(state.fact(0), "  Hidden's Wi-Fi  ");
    state.input(Action::Back);
    assert_eq!(state.selected, 0);
    assert_eq!(state.name(0), "  Hidden's Wi-Fi  ");
    assert!(state.row(0).unwrap().connected);
}

#[test]
fn off_empty_busy_info_and_refresh_keep_their_owners() {
    let mut state = State::default();
    state.set_scenario(Scenario::RadioOff);
    assert_eq!(state.page, Page::Off);
    state.input(Action::Confirm);
    assert_eq!(state.page, Page::List);
    state.set_scenario(Scenario::Empty);
    state.select(1);
    state.input(Action::Confirm);
    assert_eq!(state.page, Page::Hidden);
    state.input(Action::Back);
    assert_eq!(state.page, Page::Empty);
    state.set_scenario(Scenario::Busy);
    assert!(matches!(state.input(Action::Back), Response::Close));
    state.set_scenario(Scenario::Normal);
    state.select(2);
    state.input(Action::Auxiliary);
    assert_eq!(state.page, Page::Info);
    assert!(matches!(state.input(Action::Back), Response::Stay));
    assert_eq!(state.selected, 2);
    state.open(true);
    assert!(matches!(state.input(Action::Back), Response::Close));
    state.open(false);
    state.input(Action::Refresh);
    state.tick(700);
    assert!(!state.scanning);
    state.select(3);
    state.input(Action::Confirm);
    assert_eq!(state.page, Page::List);
    assert!(!state.notice.is_empty());
}

#[test]
fn list_window_and_fixtures_are_bounded_and_stable() {
    let mut state = State::default();
    for rows in 1..=8 {
        state.visible_rows = rows;
        for selected in 0..=state.count {
            state.selected = selected;
            let window = state.window();
            assert!(window.contains(&selected));
            assert!(window.len() <= rows);
            assert!(window.end <= state.count + 1);
        }
    }
    state.fixture(Page::Connecting);
    assert!(!state.tick(2000));
    assert_eq!(state.stage, 1);
}

#[test]
fn mock_clock_only_publishes_visible_changes() {
    let mut state = State::default();
    state.open(false);
    assert!(!state.tick(16));
    assert!(state.tick(125));
    state.tick(700);
    assert!(!state.tick(16));
    state.select(1);
    state.input(Action::Confirm);
    assert!(!state.tick(16));
    assert!(state.tick(700));
    assert!(!state.tick(16));
}

#[test]
fn connected_first_order_preserves_selected_network_identity() {
    let mut state = State::default();
    state.open(false);
    state.select(1);
    let name = state.name(1);
    state.input(Action::Confirm);
    state.tick(700);
    state.tick(700);
    state.input(Action::Back);
    assert_eq!(state.selected, 0);
    assert_eq!(state.name(state.selected), name);
    assert!(state.row(0).unwrap().connected);
    state.input(Action::Confirm);
    state.input(Action::Confirm);
    assert_eq!(state.page, Page::List);
    assert_eq!(state.selected, 1);
    assert_eq!(state.name(state.selected), name);
    state.input(Action::Confirm);
    assert_eq!(state.page, Page::Connecting);
    state.close();
    assert!(!state.scanning);
    assert_eq!(state.target, None);
}
