#[test]
fn wifi_software_input_capacity_is_prepared_and_reused_across_flow_epochs() {
    let mut state = super::Launcher::default();
    state.wifi_fixture(super::super::wifi::Page::Password);
    let capacity = state.input_edits.capacity();
    for _ in 0..=super::super::text_input::EDIT_CAPACITY {
        state.wifi_input(super::super::wifi::Action::Confirm);
    }
    assert_eq!(
        state.input_edits.len(),
        super::super::text_input::EDIT_CAPACITY
    );
    assert_eq!(state.input_edits.capacity(), capacity);
    state.wifi_fixture(super::super::wifi::Page::Password);
    assert!(state.input_edits.is_empty());
    assert_eq!(state.input_edits.capacity(), capacity);
    assert!(state.wifi_document.is_empty());
}
use super::*;
#[test]
fn detail_navigation_preserves_game_and_restores_each_parent_action() {
    use super::super::details::Section;
    let mut state = Launcher::default();
    state.choose_game(1, 1);
    assert_eq!(
        state.read_item(3).unwrap().action,
        MenuAction::ShowGameDetails
    );
    assert_eq!(
        state.read_item(4).unwrap().action,
        MenuAction::ShowGameSettings
    );
    assert_eq!(
        state.read_item(5).unwrap().action,
        MenuAction::ShowSaveManager
    );
    assert_eq!(state.read_item(6).unwrap().action, MenuAction::Back);
    state.show_game_details();
    assert_eq!(state.item_count(), 3);
    for (section, parent) in [
        (Section::Core, 0),
        (Section::Firmware, 1),
        (Section::Saves, 2),
    ] {
        state.detail_section(section);
        assert!(state.item_count() > 0);
        state.toggle_detail();
        assert!(state.details.expanded);
        state.move_detail(1, true);
        assert_eq!(state.details.scroll, 24);
        let current = state.menu_index;
        state.back();
        assert_eq!(state.overlay, Some(Overlay::Details(section)));
        assert!(!state.details.expanded);
        assert_eq!(state.menu_index, current);
        state.back();
        assert_eq!(state.overlay, Some(Overlay::Details(Section::Overview)));
        assert_eq!(state.menu_index, parent);
    }
    state.back();
    assert_eq!(state.overlay, Some(Overlay::Game));
    assert_eq!(state.menu_index, 3);
    state.back();
    assert!(!state.menu());
    assert_eq!((state.selected, state.selected_game), (1, Some(1)));
}

#[test]
fn detail_examples_distinguish_status_and_reject_unrelated_games() {
    use super::super::details::{FileStatus, Load, Requirement, Section};
    let mut state = Launcher::default();
    state.choose_game(0, 0);
    state.show_game_details();
    state.detail_section(Section::Firmware);
    let row = state.details.rows(Section::Firmware)[0];
    assert_eq!(row.status, FileStatus::Missing);
    assert_eq!(row.requirement, Some(Requirement::Optional));
    assert!(
        row.facts
            .iter()
            .all(|fact| !fact.label.is_empty() && !fact.value.is_empty())
    );
    state.set_detail_load(1, Load::Loading);
    assert_eq!(state.item_count(), 1);
    state.set_detail_load(0, Load::Loading);
    assert_eq!(state.item_count(), 0);
    assert_eq!(state.read_detail_heading(), "正在读取游戏信息…");
    state.set_detail_load(
        0,
        Load::Failed {
            message: "读取失败",
        },
    );
    assert!(state.read_detail_heading().contains("读取失败"));
    state.close();
    state.set_detail_load(0, Load::Loading);
    assert!(matches!(state.details.load, Load::Failed { .. }));
}

#[test]
fn expanded_detail_scroll_and_horizontal_navigation_have_separate_ownership() {
    use super::super::details::Section;
    let mut state = Launcher::default();
    state.choose_game(0, 0);
    state.show_game_details();
    state.detail_section(Section::Saves);
    state.toggle_detail();
    for _ in 0..400 {
        state.move_detail(1, true);
    }
    assert_eq!(state.details.scroll, 8192);
    assert_eq!(state.menu_index, 0);
    state.move_detail(1, false);
    assert_eq!(state.menu_index, 1);
    assert!(!state.details.expanded);
    assert_eq!(state.details.scroll, 0);
}
#[test]
fn simulated_levels_keep_confirmed_values_bounds_and_parent_focus() {
    let mut state = Launcher::default();
    state.show_overlay(Overlay::Controls);
    assert_eq!(state.item_count(), 4);
    state.adjust_level(SystemLevel::Volume, -1);
    assert_eq!(state.volume, 55);
    for _ in 0..30 {
        state.adjust_level(SystemLevel::Brightness, -1);
    }
    assert_eq!(state.brightness, 1);
    state.set_level_status(SystemLevel::Volume, LevelStatus::Reading);
    assert_eq!(state.read_level(0).unwrap().value, None);
    assert!(!state.read_item(0).unwrap().enabled);
    state.adjust_level(SystemLevel::Volume, 1);
    assert_eq!(state.volume, 55);
    state.set_level_status(
        SystemLevel::Volume,
        LevelStatus::Unavailable("设置读取失败"),
    );
    assert_eq!(state.read_level(0).unwrap().value, Some(55));
    assert!(!state.read_item(0).unwrap().enabled);
    state.set_level_status(SystemLevel::Volume, LevelStatus::Pending);
    assert!(state.read_level(0).unwrap().pending);
    assert!(state.read_item(0).unwrap().enabled);
    state.show_overlay(Overlay::Tools);
    state.back();
    assert_eq!(state.overlay, Some(Overlay::Controls));
    assert_eq!(state.menu_index, 2);
    state.back();
    assert_eq!(state.overlay, Some(Overlay::System));
    assert_eq!(state.menu_index, 2);
    assert_eq!(state.volume, 55);
}

#[test]
fn level_tweens_redirect_from_the_displayed_value() {
    let mut state = Launcher::default();
    state.set_level(SystemLevel::Volume, 90);
    state.animate(75);
    let middle = state.level_positions[0];
    assert!(middle > 60 && middle < 90);
    state.set_level(SystemLevel::Volume, 30);
    assert_eq!(state.level_positions[0], middle);
    state.animate(150);
    assert_eq!(state.level_positions[0], 30);
    state.set_level(SystemLevel::Volume, 30);
    assert!(state.level_motion[0].is_finished());
}

#[test]
fn retained_layers_keep_independent_motion_and_collection_identity() {
    let mut launcher = Launcher::default();
    launcher.select(4);
    launcher.animate(70);
    let shelf = launcher.shelf_card_motion();
    launcher.open(Screen::Platforms);
    launcher.select(2);
    launcher.animate(90);
    assert_eq!(launcher.shelf_card_motion(), shelf);
    let catalog = launcher.card_motion();
    launcher.show_overlay(Overlay::System);
    launcher.select_action(2);
    launcher.animate(300);
    assert_eq!(launcher.shelf_card_motion(), shelf);
    assert_eq!(launcher.card_motion(), catalog);
    launcher.dismiss_menu();
    launcher.open(Screen::Favorites);
    let identities: alloc::vec::Vec<_> = launcher
        .games
        .entries()
        .map(|(id, game)| (game.key(), id))
        .collect();
    launcher.sort_favorites();
    for (key, id) in identities {
        assert_eq!(launcher.games.get_by_id(id).unwrap().key(), key);
    }
    launcher.choose_game(8, 8);
    assert_eq!(launcher.screen, Screen::Platforms);
    assert!(!launcher.menu());
}
#[test]
fn nested_overlays_preserve_the_browser_and_return_to_their_parent() {
    let mut launcher = Launcher::default();
    launcher.choose_platform(2);
    launcher.select(3);
    launcher.show_overlay(Overlay::System);
    launcher.show_overlay(Overlay::Controls);
    launcher.show_overlay(Overlay::Tools);
    launcher.back();
    assert_eq!(launcher.overlay, Some(Overlay::Controls));
    assert_eq!(launcher.menu_index, 2);
    launcher.back();
    assert_eq!(launcher.overlay, Some(Overlay::System));
    assert_eq!(launcher.menu_index, 2);
    launcher.back();
    assert_eq!(launcher.overlay, None);
    assert_eq!((launcher.screen, launcher.selected), (Screen::Games, 3));
    launcher.show_overlay(Overlay::Power);
    launcher.back();
    assert_eq!(launcher.overlay, None);
    launcher.show_overlay(Overlay::System);
    assert_eq!(launcher.item_count(), 6);
    assert!(!launcher.read_item(3).unwrap().enabled);
    assert!(!launcher.read_item(3).unwrap().reason.is_empty());
}
#[test]
fn game_overlay_keeps_details_settings_and_save_manager_before_back() {
    let mut launcher = Launcher::default();
    launcher.choose_game(2, 2);
    assert_eq!(launcher.item_count(), 7);
    assert!(!launcher.read_item(1).unwrap().enabled);
    launcher.back();
    assert!(!launcher.menu());
    assert_eq!(launcher.selected_game, Some(2));
    launcher.close();
    launcher.resume();
    assert!(launcher.active);
}
