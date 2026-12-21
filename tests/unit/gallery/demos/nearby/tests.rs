use super::data::{LaunchSource, Outcome, Page, Phase, Scenario};
use super::*;
use crate::surface::FramebufferAccess;
use crate::ui::widgets::navigation::transition;

type TestApp = App<crate::surface::framebuf::FramebufSurface<fn(&[u8], PhysicalRect)>>;

#[test]
fn save_session_reading_updates_before_paint_without_a_polling_system() {
    use crate::input::event::scroll::ScrollOffset;
    for (width, height) in [(480, 320), (640, 480)] {
        let (mut app, state) = fixture_at(width, height);
        let library = state.launcher();
        library.resume();
        library.saves_fixture();
        app.tick();
        app.render_dirty().unwrap();
        let manager = library.saves();
        let mut view = saves::fixture();
        view.document.as_mut().unwrap().session = (0..8)
            .map(|index| {
                configuration::schema::Fact::new(
                    alloc::format!("目录 {index}"),
                    "/private/session/path".repeat(12),
                )
            })
            .collect();
        manager.sync(Some(&view));
        manager.input(wifi::Action::Left);
        assert_eq!(manager.tab(), saves::schema::Tab::Session);
        app.render_dirty().unwrap();
        let panel = app.world.find_by_id("nearby_actions_panel").unwrap();
        let readers: alloc::vec::Vec<_> = app
            .world
            .query::<ScrollOffset>()
            .iter()
            .filter_map(|(entity, _)| {
                (crate::ui::branch::is_in_subtree(&app.world, panel, entity)
                    && !crate::ui::branch::is_hidden_in_tree(&app.world, entity))
                .then_some(entity)
            })
            .collect();
        assert_eq!(readers.len(), 1);
        let reader = readers[0];
        for _ in 0..4 {
            manager.input(wifi::Action::Down);
            app.render_dirty().unwrap();
            assert!(manager.reading_offset() > Fixed::ZERO);
            assert_eq!(
                app.world.get::<ScrollOffset>(reader).unwrap().y,
                manager.reading_offset()
            );
            app.tick();
            app.render_dirty().unwrap();
        }
        let partial = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.render().unwrap();
        let full = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        let first = full
            .chunks_exact(4)
            .zip(partial.chunks_exact(4))
            .position(|(a, b)| a != b);
        assert!(
            first.is_none(),
            "partial/full first differing pixel: {first:?}, viewport={width}x{height}"
        );
        assert!(!app.systems.iter().any(|system| matches!(
            system.name,
            "scroll_reading" | "scroll_config" | "scroll_details"
        )));
    }
}

#[test]
fn configuration_slot_facts_keep_the_exact_draft_and_return_focus() {
    use crate::ui::widgets::Text;
    use configuration::schema::Section;
    for (width, height) in [(480, 320), (640, 480)] {
        for (entry, auto_index, startup) in [
            (None, false, "槽位 0"),
            (Some(7), false, "槽位 7"),
            (None, true, "前端自动编号"),
        ] {
            let (mut app, state) = fixture_at(width, height);
            let library = state.launcher();
            library.resume();
            library.configuration_slot_fixture(entry, auto_index);
            for _ in 0..3 {
                library.configuration_input(wifi::Action::Down);
            }
            library.configuration_input(wifi::Action::Confirm);
            let editor = library.configuration();
            assert_eq!(editor.section(), Section::Saves);
            library.configuration_input(wifi::Action::Down);
            library.configuration_input(wifi::Action::Right);
            library.configuration_input(wifi::Action::Right);
            for _ in 0..20 {
                app.tick();
            }
            assert!(editor.dirty());
            assert_eq!(editor.row(1).label, "配置槽位");
            assert_eq!(editor.row(1).value, "槽位 5");
            let selected = editor.count() - 1;
            editor.select(selected);
            library.configuration_input(wifi::Action::Confirm);
            for _ in 0..20 {
                app.tick();
            }
            app.render_dirty().unwrap();
            assert_eq!(editor.section(), Section::Sources);
            let facts: alloc::vec::Vec<_> =
                (0..editor.count()).map(|index| editor.row(index)).collect();
            for (label, value) in [
                ("配置槽位", "槽位 3"),
                ("保存后 配置槽位", "槽位 5"),
                ("启动后槽位", startup),
            ] {
                assert!(
                    facts
                        .iter()
                        .any(|row| row.label == label && row.value == value),
                    "{width}x{height}: {label}={value}"
                );
            }
            assert!(
                !facts
                    .iter()
                    .any(|row| row.label == "保存后 启动后槽位"
                        || row.label == "保存后 显式载入槽位")
            );
            let text: alloc::vec::Vec<_> = app
                .world
                .query::<Text>()
                .iter()
                .map(|(_, text)| text.resolve(app.world.resource()).into_owned())
                .collect();
            assert!(text.iter().any(|text| text == "保存后 配置槽位"));
            library.configuration_input(wifi::Action::Back);
            assert_eq!(editor.section(), Section::Saves);
            assert_eq!(editor.selected(), selected);
            assert_eq!(editor.row(1).value, "槽位 5");
        }
    }
}

#[test]
fn menu_membership_remains_stable_after_returning_from_save_management() {
    use crate::ui::{Parent, Style};
    use launcher::Overlay;

    fn settle(app: &mut TestApp) {
        for _ in 0..24 {
            app.tick();
        }
        app.render_dirty().unwrap();
    }

    fn visible(app: &TestApp, mut entity: Entity) -> bool {
        loop {
            if crate::ui::branch::is_effectively_hidden(&app.world, entity) {
                return false;
            }
            let Some(parent) = app.world.get::<Parent>(entity) else {
                return true;
            };
            entity = parent.0;
        }
    }

    for (width, height) in [(480, 320), (640, 480)] {
        let (mut app, state) = fixture_at(width, height);
        let library = state.launcher();
        library.resume();
        library.choose_game(0, 0);
        library.open_saves();
        settle(&mut app);
        assert!(!library.saves().busy());
        library.saves_input(wifi::Action::Confirm);
        settle(&mut app);
        assert!(library.saves().modal());
        library.saves_input(wifi::Action::Back);
        settle(&mut app);
        assert!(!library.saves().modal());
        library.saves_input(wifi::Action::Back);
        settle(&mut app);
        assert!(!library.saves_active());
        library.dismiss_menu();
        settle(&mut app);

        for (overlay, count) in [
            (Overlay::System, 6),
            (Overlay::Game, 7),
            (Overlay::System, 6),
            (Overlay::Exit, 2),
        ] {
            library.show_overlay(overlay);
            settle(&mut app);
            assert_eq!(library.item_count(), count);
            let node_count = app.world.query::<Style>().iter().count();
            let mut members = None;
            for step in 0..count * 3 {
                library.select_action(step % count);
                settle(&mut app);
                let mut anchors: alloc::vec::Vec<_> = app
                    .world
                    .query::<actions::ActionAnchor>()
                    .iter()
                    .filter_map(|(entity, anchor)| match anchor {
                        actions::ActionAnchor::Item {
                            index,
                            layout: actions::ActionLayout::Grid,
                        } if visible(&app, entity) => Some((*index, entity)),
                        _ => None,
                    })
                    .collect();
                anchors.sort_unstable_by_key(|(index, _)| *index);
                assert_eq!(
                    anchors
                        .iter()
                        .map(|(index, _)| *index)
                        .collect::<alloc::vec::Vec<_>>(),
                    (0..count).collect::<alloc::vec::Vec<_>>(),
                    "Every menu action has one visible owner: {width}x{height} {overlay:?} step={step}"
                );
                assert_eq!(
                    members.get_or_insert_with(|| anchors.clone()),
                    &anchors,
                    "Focus preserves entity identities: {width}x{height} {overlay:?} step={step}"
                );
                assert_eq!(
                    app.world.query::<Style>().iter().count(),
                    node_count,
                    "Focus preserves the mounted subtree: {width}x{height} {overlay:?} step={step}"
                );
            }
        }
    }
}

#[test]
fn save_manager_keys_route_one_actor_to_the_active_list_or_modal_at_both_sizes() {
    use crate::input::event::input::PhysicalKey;
    use crate::ui::{ComputedRect, Hidden, widgets::FollowBounds};
    for (width, height) in [(480, 320), (640, 480)] {
        let (mut app, state) = fixture_at(width, height);
        let library = state.launcher();
        library.resume();
        library.saves_fixture();
        for stage in 0..7 {
            let keys = match stage {
                0 => alloc::vec![],
                1 => alloc::vec![PhysicalKey::ArrowDown; 9],
                2 => alloc::vec![PhysicalKey::KeyA],
                3 => alloc::vec![PhysicalKey::KeyB],
                4 => alloc::vec![PhysicalKey::KeyX],
                5 => alloc::vec![PhysicalKey::KeyB, PhysicalKey::ArrowRight],
                _ => alloc::vec![PhysicalKey::ArrowRight],
            };
            for key in keys {
                let root = app.root();
                crate::input::event::dispatch_input(
                    &mut app.world,
                    root,
                    &crate::test_support::physical_key(key).into(),
                    1,
                    width,
                    height,
                );
            }
            for _ in 0..6 {
                app.tick();
                app.render_dirty().unwrap();
            }
            let manager = library.saves();
            assert!(!library.holding());
            assert_eq!(library.menu_selection(), manager.selected());
            let expected = if manager.modal() {
                actions::ActionLayout::SavesModal
            } else {
                actions::ActionLayout::SavesList
            };
            let active: alloc::vec::Vec<_> = app
                .world
                .query::<actor::ActorFrame>()
                .iter()
                .filter_map(|(entity, frame)| {
                    (frame.launcher && !app.world.has::<Hidden>(entity))
                        .then(|| app.world.get::<FollowBounds>(entity))
                        .flatten()
                })
                .collect();
            assert_eq!(active.len(), 1);
            let target = active[0].target;
            let anchor = app.world.get::<actions::ActionAnchor>(target).unwrap();
            assert!(
                matches!(anchor, actions::ActionAnchor::Item { index, layout } if *index == manager.selected() && *layout == expected)
            );
            let rect = app.world.get::<ComputedRect>(target).unwrap().0;
            assert!(
                rect.y >= Fixed::ZERO && rect.y + rect.h <= Fixed::from_int(i32::from(height)),
                "{width} {stage} {rect:?}"
            );
            assert_eq!(
                manager.page() == saves::Page::Browse,
                stage != 2 && stage != 4
            );
        }
    }
}

#[test]
fn save_row_windows_fit_their_viewport_including_shadows() {
    use crate::ui::{ComputedRect, Parent};
    for (width, height) in [
        (480, 320),
        (640, 360),
        (640, 380),
        (640, 440),
        (640, 460),
        (640, 520),
    ] {
        let (mut app, state) = fixture_at(width, height);
        let library = state.launcher();
        library.resume();
        library.saves_fixture();
        for _ in 0..4 {
            app.tick();
            app.render_dirty().unwrap();
        }
        for _ in 0..20 {
            library.saves_input(wifi::Action::Down);
        }
        for _ in 0..4 {
            app.tick();
            app.render_dirty().unwrap();
        }
        let mut count = 0;
        for (entity, anchor) in app.world.query::<actions::ActionAnchor>().iter() {
            if !matches!(
                anchor,
                actions::ActionAnchor::Item {
                    layout: actions::ActionLayout::SavesList,
                    ..
                }
            ) || crate::ui::branch::is_effectively_hidden(&app.world, entity)
            {
                continue;
            }
            let row = app.world.get::<Parent>(entity).unwrap().0;
            let viewport = app.world.get::<Parent>(row).unwrap().0;
            let row = app.world.get::<ComputedRect>(row).unwrap().0;
            let viewport = app.world.get::<ComputedRect>(viewport).unwrap().0;
            assert!(
                row.y >= viewport.y && row.y + row.h <= viewport.y + viewport.h,
                "{width}x{height}: complete row {row:?} is clipped by {viewport:?}"
            );
            count += 1;
        }
        assert!((1..=8).contains(&count));
    }
}

#[test]
fn save_progress_uses_one_direct_frontier_and_busy_back_finishes_before_exit() {
    use crate::ui::{Hidden, widgets::FollowBounds};
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    library.choose_game(0, 0);
    library.open_saves();
    app.tick();
    app.render_dirty().unwrap();
    let target = app
        .world
        .query::<actor::ActorFrame>()
        .iter()
        .find_map(|(entity, frame)| {
            (frame.launcher && !app.world.has::<Hidden>(entity))
                .then(|| app.world.get::<FollowBounds>(entity))
                .flatten()
        })
        .unwrap();
    assert!(target.transition.is_none());
    assert!(matches!(
        app.world.get::<actions::ActionAnchor>(target.target),
        Some(actions::ActionAnchor::Item {
            index: 0,
            layout: actions::ActionLayout::SavesProgress
        })
    ));
    library.saves_input(wifi::Action::Back);
    assert!(library.saves().busy());
    for _ in 0..16 {
        app.tick();
        app.render_dirty().unwrap();
    }
    assert!(!library.saves_active());
    assert_eq!(library.menu_selection(), 5);
}

#[test]
fn unavailable_configuration_owns_one_retry_and_recovers_through_the_same_input_route() {
    use crate::input::event::input::PhysicalKey;
    use crate::ui::{Parent, widgets::Text};
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    library.choose_game(0, 0);
    library.set_configuration_scenario(configuration::service::Scenario::ReadFailure);
    library.open_configuration();
    for _ in 0..16 {
        app.tick();
        app.render_dirty().unwrap();
    }
    assert!(!library.configuration().ready());
    assert!(!library.configuration().loading());
    let labels = |app: &TestApp| {
        let panel = app.world.find_by_id("nearby_actions_panel").unwrap();
        app.world
            .query::<Text>()
            .iter()
            .filter(|(node, _)| {
                !crate::ui::branch::is_hidden_in_tree(&app.world, *node)
                    && input::contains(panel, *node, |entity| {
                        app.world.get::<Parent>(entity).map(|parent| parent.0)
                    })
            })
            .map(|(_, text)| text.resolve(app.world.resource()).into_owned())
            .collect::<alloc::vec::Vec<_>>()
    };
    let failed = labels(&app);
    assert_eq!(failed.iter().filter(|text| text.as_str() == "X").count(), 1);
    assert_eq!(
        failed.iter().filter(|text| text.as_str() == "重试").count(),
        1
    );
    assert!(
        !failed
            .iter()
            .any(|text| text == "Y" || text == "此核心未提供可编辑选项")
    );
    library.set_configuration_scenario(configuration::service::Scenario::Success);
    let root = app.root();
    crate::input::event::dispatch_input(
        &mut app.world,
        root,
        &crate::test_support::physical_key(PhysicalKey::KeyX).into(),
        1,
        640,
        480,
    );
    assert!(!library.holding());
    for _ in 0..16 {
        app.tick();
        app.render_dirty().unwrap();
    }
    assert!(library.configuration().ready());
    assert_eq!(library.configuration().count(), 4);
    let ready = labels(&app);
    assert!(ready.iter().any(|text| text == "Y"));
    assert!(!ready.iter().any(|text| text == "重试"));
}

#[test]
fn configuration_input_keeps_the_actual_row_actor_and_nested_routes_inside_the_panel() {
    use crate::input::event::input::PhysicalKey;
    use crate::ui::{ComputedRect, widgets::FollowBounds};
    use configuration::schema::Section;
    for (width, height) in [(480, 320), (640, 480)] {
        let (mut app, state) = fixture_at(width, height);
        let library = state.launcher();
        library.resume();
        library.configuration_fixture();
        app.add_resource(crate::ecs::DeltaTimeMs(250));
        for stage in 0..7 {
            let keys = match stage {
                0 => alloc::vec::Vec::new(),
                1 => alloc::vec![PhysicalKey::ArrowDown, PhysicalKey::KeyA],
                2 => alloc::vec![PhysicalKey::ArrowDown; 20],
                3 => alloc::vec![PhysicalKey::KeyA],
                4 => alloc::vec![PhysicalKey::ArrowDown; 3],
                _ => alloc::vec![PhysicalKey::KeyB],
            };
            for key in keys {
                let root = app.root();
                crate::input::event::dispatch_input(
                    &mut app.world,
                    root,
                    &crate::test_support::physical_key(key).into(),
                    stage as u32 + 1,
                    width,
                    height,
                );
            }
            for _ in 0..8 {
                app.tick();
                app.render_dirty().unwrap();
            }
            let actor = app
                .world
                .query::<actor::ActorFrame>()
                .iter()
                .find_map(|(node, marker)| marker.launcher.then_some(node))
                .unwrap();
            let target = app.world.get::<FollowBounds>(actor).unwrap().target;
            let anchor = app.world.get::<actions::ActionAnchor>(target).unwrap();
            assert!(matches!(
                anchor,
                actions::ActionAnchor::Item {
                    layout: actions::ActionLayout::Configuration,
                    ..
                }
            ));
            assert_eq!(anchor.index(), Some(library.configuration().selected()));
            assert_eq!(library.menu_selection(), library.configuration().selected());
            assert_eq!(library.selection_age(), library.configuration().age());
            let rect = app.world.get::<ComputedRect>(target).unwrap().0;
            let top = if width == 480 { 8 } else { 32 };
            assert!(rect.y >= Fixed::from_int(top));
            assert!(
                rect.y + rect.h <= Fixed::from_int(i32::from(height) - top),
                "{width} stage{stage} {rect:?}"
            );
            assert!(!library.holding());
        }
        assert_eq!(library.configuration().section(), Section::Home);
    }
}

#[test]
fn wifi_actor_follows_all_real_keys_and_the_transformed_loading_frontier() {
    use crate::ui::{ComputedRect, LayoutGeometry, Outputs, widgets::FollowBounds};
    for (width, height) in [(480, 320), (640, 480)] {
        let (mut app, state) = fixture_at(width, height);
        let library = state.launcher();
        library.resume();
        for page in [
            wifi::Page::List,
            wifi::Page::Password,
            wifi::Page::Connecting,
            wifi::Page::Password,
            wifi::Page::Info,
            wifi::Page::List,
            wifi::Page::Success,
        ] {
            library.wifi_fixture(page);
            for _ in 0..4 {
                app.tick();
                app.render_dirty().unwrap();
            }
            let actor = app
                .world
                .query::<actor::ActorFrame>()
                .iter()
                .find_map(|(node, marker)| marker.launcher.then_some(node))
                .unwrap();
            let bounds = *app.world.get::<FollowBounds>(actor).unwrap();
            let anchor = app
                .world
                .get::<actions::ActionAnchor>(bounds.target)
                .unwrap();
            assert!(anchor.active(&library));
            if page == wifi::Page::Password {
                let field = app
                    .world
                    .query::<text_input::WifiEditor>()
                    .iter()
                    .find_map(|(node, editor)| {
                        (editor.0 == library.wifi_epoch())
                            .then(|| app.world.get::<ComputedRect>(node).unwrap().0)
                    })
                    .unwrap();
                for index in 0..35 {
                    library.select_action(index);
                    app.tick();
                    app.render_dirty().unwrap();
                    let target = app.world.get::<FollowBounds>(actor).unwrap().target;
                    assert!(matches!(app.world.get::<actions::ActionAnchor>(target),
                        Some(actions::ActionAnchor::Item { index: key, layout: actions::ActionLayout::WifiKeyboard }) if *key == index));
                    let rect = app.world.get::<ComputedRect>(target).unwrap().0;
                    assert!(rect.w > Fixed::ZERO && rect.h > Fixed::ZERO);
                    assert!(rect.y >= field.y + field.h);
                }
            } else if page.pending() {
                assert!(bounds.transition.is_none());
                let track = app
                    .world
                    .query::<wifi_view::LoadingTrack>()
                    .iter()
                    .find_map(|(node, _)| app.world.get::<ComputedRect>(node).map(|rect| rect.0))
                    .unwrap();
                let outputs = app.world.resource::<Outputs<LayoutGeometry>>().unwrap();
                let geometry = outputs.get(bounds.target).unwrap();
                let ink = Rect::bounding_quad(
                    &geometry
                        .transform()
                        .apply_rect(geometry.border_rect())
                        .unwrap(),
                );
                let expected = track.x + library.wifi_loading_end() * track.w;
                assert!((ink.x - expected).abs() <= 2, "{ink:?} {track:?}");
                assert!(ink.x >= track.x && ink.x <= track.x + track.w + Fixed::ONE);
            }
        }
    }
}

#[test]
fn wifi_actor_scope_facts_and_keyboard_pointer_input_follow_the_active_page() {
    use crate::ui::{
        ComputedRect, Parent,
        widgets::{FollowBounds, Text},
    };
    for (width, height) in [(480, 320), (640, 480)] {
        let (mut app, state) = fixture_at(width, height);
        let library = state.launcher();
        library.resume();
        for page in [
            wifi::Page::Password,
            wifi::Page::Connecting,
            wifi::Page::List,
            wifi::Page::Info,
        ] {
            library.wifi_fixture(page);
            for _ in 0..4 {
                app.tick();
                app.render_dirty().unwrap();
            }
            let actor = app
                .world
                .query::<actor::ActorFrame>()
                .iter()
                .find_map(|(node, marker)| marker.launcher.then_some(node))
                .unwrap();
            let target = app.world.get::<FollowBounds>(actor).unwrap().target;
            assert!(!app.world.has::<crate::ui::Hidden>(actor));
            assert!(
                app.world
                    .resource::<crate::ui::Outputs<crate::ui::LayoutGeometry>>()
                    .and_then(|outputs| outputs.get(target))
                    .is_some()
            );
            let anchor = app.world.get::<actions::ActionAnchor>(target).unwrap();
            assert!(anchor.active(&library));
            match page {
                wifi::Page::Password => {
                    assert!(matches!(
                        anchor,
                        actions::ActionAnchor::Item {
                            index: 0,
                            layout: actions::ActionLayout::WifiKeyboard
                        }
                    ));
                    let text = app
                        .world
                        .query::<Text>()
                        .iter()
                        .find_map(|(node, text)| {
                            (text.resolve(app.world.resource()) == "q").then_some(node)
                        })
                        .unwrap();
                    let key = app.world.get::<Parent>(text).unwrap().0;
                    let rect = app.world.get::<ComputedRect>(key).unwrap().0;
                    crate::ui::delivery::dispatch_gesture(
                        &mut app.world,
                        &crate::input::event::gesture::GestureEvent::Tap {
                            x: rect.x + Fixed::ONE,
                            y: rect.y + Fixed::ONE,
                            target: text,
                        },
                        1,
                    )
                    .unwrap();
                    app.tick();
                    app.render_dirty().unwrap();
                    assert_eq!(library.wifi_length(), 1);
                    assert_eq!(library.overlay_title(), "Camp Wi-Fi");
                }
                wifi::Page::Connecting => assert!(matches!(
                    anchor,
                    actions::ActionAnchor::Item {
                        index: 0,
                        layout: actions::ActionLayout::WifiProgress
                    }
                )),
                _ => assert_eq!(anchor.index(), Some(0)),
            }
            if page == wifi::Page::Info {
                let texts: alloc::vec::Vec<_> = app
                    .world
                    .query::<Text>()
                    .iter()
                    .map(|(_, text)| text.resolve(app.world.resource()).to_string())
                    .collect();
                for field in [
                    "网络",
                    "Camp Wi-Fi",
                    "IP 地址",
                    "192.168.1.14/24",
                    "网关",
                    "192.168.1.1",
                    "信号",
                    "82%",
                    "安全",
                    "WPA / WPA2",
                ] {
                    assert!(
                        texts.iter().any(|text| text == field),
                        "missing field {field}"
                    );
                }
            }
            let panel = app.world.find_by_id("nearby_actions_panel").unwrap();
            let panel = app.world.get::<ComputedRect>(panel).unwrap().0;
            let target = app.world.get::<ComputedRect>(target).unwrap().0;
            assert!(target.x >= panel.x && target.y >= panel.y);
            assert!(target.x + target.w <= panel.x + panel.w);
            assert!(target.y + target.h <= panel.y + panel.h);
        }
    }
}

#[test]
fn wifi_keys_use_the_shared_tools_owner_and_never_enter_game_hold() {
    use crate::input::event::input::PhysicalKey;
    let (mut app, state) = fixture();
    let root = app.root().unwrap();
    let library = state.launcher();
    library.resume();
    library.open_wifi(false);
    library.select_action(2);
    launcher_view::confirm(&state);
    assert_eq!(library.wifi_page(), wifi::Page::Password);
    for _ in 0..4 {
        app.tick();
        app.render_dirty().unwrap();
    }
    let mut press = |key, now| {
        crate::input::event::dispatch_input(
            &mut app.world,
            Some(root),
            &crate::test_support::physical_key(key).into(),
            now,
            640,
            480,
        );
        app.tick();
        app.render_dirty().unwrap();
    };
    press(PhysicalKey::KeyA, 1);
    assert_eq!(library.wifi_length(), 1);
    press(PhysicalKey::KeyX, 2);
    assert_eq!(library.wifi_length(), 0);
    assert!(!library.holding());
    assert!(library.pending_play().is_none());
    press(PhysicalKey::KeyK, 3);
    assert_eq!(library.wifi_page(), wifi::Page::Password);
    assert!(!library.wifi_text(1).is_empty());
    press(PhysicalKey::KeyJ, 4);
    assert!(library.active());
    press(PhysicalKey::KeyB, 5);
    assert_eq!(library.wifi_page(), wifi::Page::List);
    assert_eq!(library.menu_selection(), 2);
    press(PhysicalKey::KeyB, 6);
    assert_eq!(library.overlay(), Some(launcher::Overlay::Tools));
    assert_eq!(library.menu_selection(), 0);
    library.open_wifi(true);
    press(PhysicalKey::KeyB, 7);
    assert_eq!(library.overlay(), Some(launcher::Overlay::Tools));
    assert_eq!(library.menu_selection(), 1);
}

#[test]
fn wifi_software_input_orders_a_burst_and_retires_old_editor_sessions() {
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    library.wifi_fixture(wifi::Page::Password);
    for _ in 0..4 {
        app.tick();
        app.render_dirty().unwrap();
    }
    let session = library.input_session().expect("software editor session");
    let document = library.wifi_document();
    for _ in 0..8 {
        library.wifi_input(wifi::Action::Confirm);
    }
    library.wifi_input(wifi::Action::Refresh);
    library.wifi_input(wifi::Action::Confirm);
    library.wifi_input(wifi::Action::Start);
    assert_eq!(document.len(), 0);
    for length in 1..=8 {
        app.tick();
        app.render_dirty().unwrap();
        assert_eq!(document.len(), length);
    }
    for _ in 0..3 {
        app.tick();
        app.render_dirty().unwrap();
    }
    document.read(|text| assert_eq!(text, "qqqqqqqq"));
    assert_eq!(library.wifi_page(), wifi::Page::Connecting);
    library.wifi_fixture(wifi::Page::Password);
    let root = app.root();
    crate::input::event::deliver_input(&mut app.world, root, &session.commit("stale"), 1, 640, 480);
    for _ in 0..4 {
        app.tick();
        app.render_dirty().unwrap();
    }
    assert!(document.is_empty());
    assert_ne!(library.input_session(), Some(session));
    library.wifi_input(wifi::Action::Confirm);
    library.dismiss_menu();
    app.tick();
    app.render_dirty().unwrap();
    assert!(document.is_empty());
    assert!(library.input_edit().is_none());
    assert!(library.input_session().is_none());
}

#[test]
fn detail_reading_keeps_fields_separate_and_actor_inside_the_clipped_viewport() {
    use crate::input::event::scroll::ScrollOffset;
    use crate::ui::{
        ComputedRect,
        widgets::{FollowBounds, Text},
    };
    for (width, height) in [(480, 320), (640, 480)] {
        let (mut app, state) = fixture_at(width, height);
        let library = state.launcher();
        library.resume();
        library.choose_game(0, 0);
        library.show_game_details();
        app.tick();
        app.render_dirty().unwrap();
        let row = app
            .world
            .query::<actions::ActionAnchor>()
            .iter()
            .find_map(|(node, anchor)| {
                (anchor.active(&library) && anchor.index() == Some(0)).then_some(node)
            })
            .unwrap();
        let rect = app.world.get::<ComputedRect>(row).unwrap().0;
        crate::ui::delivery::dispatch_gesture(
            &mut app.world,
            &crate::input::event::gesture::GestureEvent::Tap {
                x: rect.x + Fixed::from_int(8),
                y: rect.y + Fixed::from_int(8),
                target: row,
            },
            1,
        )
        .unwrap();
        assert_eq!(
            library.overlay(),
            Some(launcher::Overlay::Details(details::Section::Core))
        );
        for section in [
            details::Section::Core,
            details::Section::Firmware,
            details::Section::Saves,
        ] {
            library.detail_section(section);
            library.select_action(library.item_count() - 1);
            library.toggle_detail();
            for _ in 0..4 {
                app.tick();
                app.render_dirty().unwrap();
            }
            let reading = app
                .world
                .query::<actions::ActionAnchor>()
                .iter()
                .find_map(|(node, anchor)| {
                    matches!(anchor, actions::ActionAnchor::Reading).then_some(node)
                })
                .unwrap();
            let rect = app.world.get::<ComputedRect>(reading).unwrap().0;
            assert!(rect.w > Fixed::ZERO && rect.h > Fixed::ZERO);
            let actor = app
                .world
                .query::<actor::ActorFrame>()
                .iter()
                .find_map(|(node, marker)| marker.launcher.then_some(node))
                .unwrap();
            assert_eq!(
                app.world.get::<FollowBounds>(actor).unwrap().target,
                reading
            );
            let values = app
                .world
                .query::<Text>()
                .iter()
                .map(|(_, text)| text.resolve(app.world.resource()).to_string())
                .collect::<alloc::vec::Vec<_>>();
            for field in 0..library.detail_fact_count(library.menu_selection()) {
                let fact = library.detail_fact(library.menu_selection(), field);
                assert!(values.iter().any(|value| value == fact.label));
                assert!(values.iter().any(|value| value == fact.value));
            }
            library.move_detail(1, true);
            for _ in 0..3 {
                app.tick();
                app.render_dirty().unwrap();
            }
            assert_eq!(
                app.world.get::<ScrollOffset>(reading).unwrap().y,
                library.detail_offset()
            );
            assert_eq!(app.world.get::<ComputedRect>(reading).unwrap().0, rect);
            let partial = app
                .backend
                .framebuffer()
                .read_pixels()
                .unwrap()
                .bytes()
                .to_vec();
            app.render().unwrap();
            assert_eq!(
                partial,
                app.backend.framebuffer().read_pixels().unwrap().bytes()
            );
            library.back();
            assert!(!library.detail_expanded());
        }
    }
}

#[test]
fn detail_keys_remain_inside_the_modal_and_restore_the_original_game_action() {
    use crate::input::event::input::{Key, PhysicalKey};
    use launcher::Overlay;
    let mut app = App::headless(640, 480);
    let root = app.spawn_root().id();
    let state = app.add_model(model::DisplayState::default()).finish();
    app.on_event(Key::EVENT, input::keyboard::callback(state.clone()));
    let library = state.launcher();
    library.choose_game(2, 2);
    library.select_action(3);
    launcher_view::confirm(&state);
    assert_eq!(
        library.overlay(),
        Some(Overlay::Details(details::Section::Overview))
    );
    let mut press = |key, now| {
        crate::input::event::dispatch_input(
            &mut app.world,
            Some(root),
            &crate::test_support::physical_key(key).into(),
            now,
            640,
            480,
        );
    };
    press(PhysicalKey::KeyA, 1);
    press(PhysicalKey::KeyA, 2);
    assert!(library.detail_expanded());
    press(PhysicalKey::ArrowDown, 3);
    assert_eq!(library.menu_selection(), 0);
    press(PhysicalKey::ArrowRight, 4);
    assert!(!library.detail_expanded());
    assert_eq!(library.menu_selection(), 1);
    press(PhysicalKey::KeyB, 5);
    assert_eq!(
        library.overlay(),
        Some(Overlay::Details(details::Section::Overview))
    );
    assert_eq!(library.menu_selection(), 0);
    press(PhysicalKey::KeyB, 6);
    assert_eq!(library.overlay(), Some(Overlay::Game));
    assert_eq!(library.menu_selection(), 3);
    press(PhysicalKey::KeyB, 7);
    assert!(!library.menu());
    assert_eq!((library.selected(), library.game_key()), (2, Some(2)));
}

#[test]
fn level_track_pointer_callbacks_share_the_typed_level_owner() {
    use crate::input::event::gesture::GestureEvent;
    use crate::ui::{ComputedRect, Parent, Style};

    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    library.show_overlay(launcher::Overlay::Controls);
    app.render_dirty().unwrap();
    let row = app
        .world
        .query::<actions::ActionAnchor>()
        .iter()
        .find_map(|(entity, anchor)| {
            (anchor.index() == Some(0)
                && anchor.active(&library)
                && app
                    .world
                    .get::<ComputedRect>(entity)
                    .is_some_and(|rect| rect.0.w > 400))
            .then_some(entity)
        })
        .unwrap();
    let track = app
        .world
        .query::<Style>()
        .iter()
        .find_map(|(entity, style)| {
            (style.layout.height == Dimension::px(14)
                && input::contains(row, entity, |node| {
                    app.world.get::<Parent>(node).map(|parent| parent.0)
                }))
            .then_some(entity)
        })
        .unwrap();
    let rect = app.world.get::<ComputedRect>(track).unwrap().0;
    crate::ui::delivery::dispatch_gesture(
        &mut app.world,
        &GestureEvent::Tap {
            x: rect.x + rect.w / 2,
            y: rect.y + rect.h / 2,
            target: track,
        },
        1,
    )
    .unwrap();
    assert_eq!(library.level(0).unwrap().value, Some(50));
    crate::ui::delivery::dispatch_gesture(
        &mut app.world,
        &GestureEvent::DragMove {
            x: rect.x + rect.w,
            y: rect.y,
            dx: rect.w / 2,
            dy: Fixed::ZERO,
            target: track,
        },
        2,
    )
    .unwrap();
    assert_eq!(library.level(0).unwrap().value, Some(100));
    library.set_level_status(
        launcher::SystemLevel::Volume,
        launcher::LevelStatus::Reading,
    );
    crate::ui::delivery::dispatch_gesture(
        &mut app.world,
        &GestureEvent::Tap {
            x: rect.x,
            y: rect.y,
            target: track,
        },
        3,
    )
    .unwrap();
    assert_eq!(library.volume(), 100);
    assert_eq!(library.level(0).unwrap().value, None);
}

#[test]
fn menu_actor_targets_only_its_active_layout_independently_of_the_background() {
    use crate::ui::Children;
    use crate::ui::widgets::FollowBounds;
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    for screen in [
        launcher::Screen::Favorites,
        launcher::Screen::Platforms,
        launcher::Screen::Search,
    ] {
        library.open(screen);
        if screen == launcher::Screen::Search {
            library.set_query("not-a-game".into());
        }
        for overlay in [
            launcher::Overlay::System,
            launcher::Overlay::Controls,
            launcher::Overlay::Tools,
        ] {
            library.show_overlay(overlay);
            for selected in 0..library.item_count() {
                library.select_action(selected);
                app.tick();
                app.render_dirty().unwrap();
                let frame = app
                    .world
                    .query::<actor::ActorFrame>()
                    .iter()
                    .find_map(|(entity, frame)| frame.launcher.then_some(entity))
                    .unwrap();
                let target = app.world.get::<FollowBounds>(frame).unwrap().target;
                let anchor = app.world.get::<actions::ActionAnchor>(target).unwrap();
                assert!(anchor.active(&library));
                assert_eq!(anchor.index(), Some(selected));
                assert!(!state.actor_stage());
                let body = app.world.get::<Children>(frame).unwrap().0[0];
                let style = app.world.get::<crate::ui::Style>(body).unwrap();
                assert_eq!(style.layout.left, Dimension::FULL);
                assert_eq!(style.layout.top, Dimension::FULL);
            }
        }
        library.dismiss_menu();
    }
}

#[test]
fn level_menu_keys_adjust_values_without_entering_an_edit_mode_or_escaping() {
    use crate::input::event::input::{Key, PhysicalKey};
    let mut app = App::headless(640, 480);
    let root = app.spawn_root().id();
    let state = app.add_model(model::DisplayState::default()).finish();
    app.on_event(Key::EVENT, input::keyboard::callback(state.clone()));
    let library = state.launcher();
    library.select(8);
    library.show_overlay(launcher::Overlay::Controls);
    launcher_view::confirm(&state);
    assert_eq!(library.volume(), 60);
    for key in [
        PhysicalKey::ArrowRight,
        PhysicalKey::ArrowDown,
        PhysicalKey::ArrowLeft,
    ] {
        crate::input::event::dispatch_input(
            &mut app.world,
            Some(root),
            &crate::test_support::physical_key(key).into(),
            1,
            640,
            480,
        );
    }
    assert_eq!(library.volume(), 65);
    assert_eq!(library.brightness(), 75);
    assert_eq!(library.menu_selection(), 1);
    library.back();
    assert_eq!(library.overlay(), Some(launcher::Overlay::System));
    assert_eq!(library.menu_selection(), 2);
    assert_eq!(library.selected(), 8);
}

#[test]
fn page_marker_nodes_keep_absolute_page_identity_while_width_and_window_change() {
    use crate::core::reactive::flush_signal_dirty;
    use crate::ui::Children;

    let mut app = App::headless(640, 480);
    let root = app.spawn_root().id();
    let shelf = app.add_model(shelf::Shelf::default()).finish();
    shelf.present(80, 0);
    shelf.advance(260);
    let row = app.compose(root, library::page_markers(shelf.clone()));
    let initial = app.world.get::<Children>(row).unwrap().0.clone();
    let capacity = shelf.plan().grid.capacity();
    shelf.present(80, capacity);
    shelf.advance(80);
    flush_signal_dirty(&mut app.world);
    assert_eq!(app.world.get::<Children>(row).unwrap().0, initial);
    shelf.present(80, capacity * 4);
    flush_signal_dirty(&mut app.world);
    let window = &app.world.get::<Children>(row).unwrap().0;
    assert_eq!(&window[..6], &initial[1..]);
    assert_ne!(window[6], initial[0]);
    shelf.present(80, 0);
    shelf.advance(260);
    flush_signal_dirty(&mut app.world);
    assert!(shelf.markers_settled());
}

#[test]
fn favorites_navigation_uses_the_layout_grid_and_modal_back_keeps_its_owner() {
    let mut app = App::headless(640, 480);
    let state = app.add_model(model::DisplayState::default()).finish();
    let library = state.launcher();
    library.shelf().set_size(560.into(), 350.into());
    let grid = library.shelf().plan().grid;
    assert_eq!(
        grid,
        shelf::Grid {
            columns: 3,
            rows: 2
        }
    );
    library.select(2);
    launcher_view::navigate_favorites(&state, 1, 0);
    assert_eq!(library.selected(), 8);
    assert_eq!(library.screen(), launcher::Screen::Favorites);
    launcher_view::navigate_favorites(&state, -1, 0);
    assert_eq!(library.selected(), 2);
    library.select(8);
    library.show_overlay(launcher::Overlay::System);
    library.back();
    assert_eq!(library.selected(), 8);
    assert_eq!(library.screen(), launcher::Screen::Favorites);
    library.back();
    assert_eq!(library.selected(), 0);
    launcher_view::navigate_favorites(&state, 0, 1);
    assert_eq!(library.selected(), 3);
    library.select(8);
    launcher_view::navigate_favorites(&state, 0, 1);
    assert_ne!(library.screen(), launcher::Screen::Favorites);
}

#[test]
fn launcher_query_bindings_subscribe_without_manual_revision_reads() {
    use crate::core::reactive::flush_signal_dirty;
    use crate::ui::widgets::Text;

    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let library = app.add_model(launcher::Launcher::default()).finish();
    let read = library.clone();
    let label = app.compose(root, |cx| {
        ui! {
            Text (text: ${ if read.query().trim().is_empty() { "empty" } else { "no matches" } })
        }
    });
    for (query, expected) in [("", "empty"), ("not-a-game", "no matches"), ("  ", "empty")] {
        library.set_query(query.into());
        flush_signal_dirty(&mut app.world);
        assert_eq!(app.world.query::<Text>().collect(), [label]);
        assert_eq!(
            app.world
                .get::<Text>(label)
                .unwrap()
                .resolve(app.world.resource()),
            expected
        );
    }
}

#[test]
fn composed_live_label_updates_through_both_text_helpers() {
    use crate::core::reactive::flush_signal_dirty;
    use crate::ui::widgets::{Text, TextAlign};

    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let state = app.add_model(model::DisplayState::default()).finish();
    let label = app.compose(
        root,
        widgets::live_label(
            state.clone(),
            model::TextField::Headline,
            12,
            style::FOREGROUND,
            TextAlign::Start,
        ),
    );
    let initial = state.text(model::TextField::Headline);
    assert_eq!(
        app.world
            .get::<Text>(label)
            .unwrap()
            .resolve(app.world.resource()),
        initial
    );
    state.activate(0);
    state.activate(0);
    flush_signal_dirty(&mut app.world);
    let expected = state.text(model::TextField::Headline);
    assert_ne!(expected, initial);
    assert_eq!(
        app.world
            .get::<Text>(label)
            .unwrap()
            .resolve(app.world.resource()),
        expected
    );
    assert_eq!(app.world.query::<Text>().collect(), [label]);
}

fn fixture() -> (TestApp, model::DisplayStateHandle) {
    fixture_at(640, 480)
}

fn fixture_at(width: u16, height: u16) -> (TestApp, model::DisplayStateHandle) {
    fixture_from(
        super::app_builder(crate::surface::framebuf::FramebufSurface::headless(
            width, height,
        ))
        .build(),
    )
}

fn fixture_from(mut app: TestApp) -> (TestApp, model::DisplayStateHandle) {
    let root = app.spawn_root().id();
    let state = setup_app(&mut app, root);
    state.launcher().close();
    app.world.remove_resource::<crate::ecs::MonoClock>();
    app.add_resource(crate::ecs::DeltaTimeMs(16));
    app.prepare_text_layout().unwrap();
    app.render().unwrap();
    (app, state)
}

#[test]
fn catalog_windows_resize_from_their_content_and_keep_selected_entry_identity() {
    use crate::surface::framebuf::FramebufSurface;
    use crate::ui::{ComputedRect, Parent, Style, widgets::Text};
    use launcher::Screen;

    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    library.open(Screen::Platforms);
    library.select(2);
    library.deck().advance(true, 1000, false);
    let mut selected_entity = None;
    let mut counts = alloc::vec::Vec::new();
    for (width, height) in [(640, 480), (640, 900), (640, 480)] {
        let flush: fn(&[u8], PhysicalRect) = |_, _| {};
        app.backend = FramebufSurface::new(width, height, flush);
        for _ in 0..3 {
            app.tick();
            app.render_dirty().unwrap();
        }
        let targets: alloc::vec::Vec<_> = app
            .world
            .query::<library::LibraryTarget>()
            .iter()
            .filter(|(_, row)| row.screen == Screen::Platforms)
            .map(|(entity, row)| (entity, row.key))
            .collect();
        assert_eq!(
            targets.len(),
            library.list_layout().rows().min(launcher::PLATFORMS.len())
        );
        let entity = targets.iter().find(|(_, key)| *key == 2).unwrap().0;
        assert_eq!(*selected_entity.get_or_insert(entity), entity);
        assert_eq!(library.selected(), 2);
        for (target, _) in &targets {
            let rect = app.world.get::<ComputedRect>(*target).unwrap().0;
            assert!(rect.h >= Fixed::from_int(24 + style::ROW_LEADING));
            assert!(rect.y >= Fixed::ZERO && rect.y + rect.h <= Fixed::from_int(i32::from(height)));
            let title = app.world.query::<Text>().iter().find_map(|(node, _)| {
                (input::contains(*target, node, |parent| {
                    app.world.get::<Parent>(parent).map(|parent| parent.0)
                }) && app
                    .world
                    .get::<Style>(node)
                    .is_some_and(|style| style.font_size == crate::ui::FontSize::Pixels(24)))
                .then_some(node)
            });
            assert!(title.is_some());
        }
        counts.push(targets.len());
    }
    assert!(counts[1] > counts[0]);
    assert_eq!(counts[0], counts[2]);
}

#[test]
fn short_catalog_search_and_connection_lists_use_native_titles_and_bounded_windows() {
    use crate::ui::{Parent, Style, widgets::Text};
    use launcher::Screen;
    let (mut app, state) = fixture_at(480, 320);
    let library = state.launcher();
    library.resume();
    library.deck().advance(true, 1000, false);
    for screen in [Screen::Platforms, Screen::Search, Screen::Games] {
        if screen == Screen::Games {
            library.choose_platform(0);
        } else {
            library.open(screen);
        }
        if screen == Screen::Search {
            library.set_query("a".into());
        }
        for _ in 0..80 {
            app.tick();
        }
        for _ in 0..3 {
            app.tick();
            app.render_dirty().unwrap();
        }
        let selected = app
            .world
            .query::<library::LibraryTarget>()
            .iter()
            .find_map(|(node, row)| {
                (row.screen == screen && row.key == library.selected()).then_some(node)
            })
            .unwrap_or_else(|| {
                panic!(
                    "missing selected row for {screen:?}: {}",
                    library.selected()
                )
            });
        assert!(app.world.query::<Text>().iter().any(|(node, _)| {
            input::contains(selected, node, |node| {
                app.world.get::<Parent>(node).map(|parent| parent.0)
            }) && app
                .world
                .get::<Style>(node)
                .is_some_and(|style| style.font_size == crate::ui::FontSize::Pixels(24))
        }));
        assert!((1..=8).contains(&library.list_layout().rows()));
    }
    library.close();
    state.activate(1);
    for _ in 0..80 {
        app.tick();
    }
    for _ in 0..3 {
        app.tick();
        app.render_dirty().unwrap();
    }
    assert_eq!(state.snapshot().page, Page::Games);
    assert!((1..=8).contains(&state.list_layout().rows()));
    let body = app
        .world
        .query::<input::SelectionFrame>()
        .iter()
        .find_map(|(_, frame)| (frame.page == state.page_key()).then_some(frame.body))
        .unwrap();
    let visible = app
        .world
        .query::<input::SelectionTarget>()
        .iter()
        .filter(|(node, _)| {
            input::contains(body, *node, |node| {
                app.world.get::<Parent>(node).map(|parent| parent.0)
            })
        })
        .map(|(node, _)| node)
        .collect::<alloc::vec::Vec<_>>();
    assert_eq!(
        visible.len(),
        state
            .list_layout()
            .rows()
            .min(state.snapshot().entries.len())
    );
    for target in visible {
        assert!(app.world.query::<Text>().iter().any(|(node, _)| {
            input::contains(target, node, |node| {
                app.world.get::<Parent>(node).map(|parent| parent.0)
            }) && app
                .world
                .get::<Style>(node)
                .is_some_and(|style| style.font_size == crate::ui::FontSize::Pixels(24))
        }));
    }
}

fn discovery_deck(app: &TestApp, state: &model::DisplayStateHandle) -> Entity {
    use crate::ui::{LayoutContainer, Parent};
    let body = app
        .world
        .query::<input::SelectionFrame>()
        .iter()
        .find(|(_, frame)| {
            frame.page == state.page_key() && frame.room == state.return_to_launcher()
        })
        .unwrap()
        .1
        .body;
    let pane = app
        .world
        .query::<input::PaneScope>()
        .iter()
        .find(|(entity, scope)| {
            scope.0 == Page::Lobby
                && input::contains(body, *entity, |e| app.world.get::<Parent>(e).map(|p| p.0))
        })
        .unwrap()
        .0;
    let mut parent = app.world.get::<Parent>(pane).map(|p| p.0);
    while let Some(entity) = parent {
        if app.world.has::<LayoutContainer>(entity) {
            return entity;
        }
        parent = app.world.get::<Parent>(entity).map(|p| p.0);
    }
    panic!("discovery pane must have a local layout container");
}

#[test]
fn all_palettes_define_the_same_paint_roles_and_cycle_without_replacing_models() {
    use super::style::*;
    for index in 0..3 {
        let theme = palette::theme(index);
        for token in [
            BACKGROUND,
            FOREGROUND,
            ACCENT,
            ON_ACCENT,
            PANEL,
            SECONDARY,
            DIVIDER,
            WARNING,
            SKY,
            HILL,
            DEEP,
            CLAY,
            HEADER_TEXT,
            HEADER_DETAIL,
        ] {
            assert_ne!(theme.resolve(token), Color::rgb(255, 0, 255));
        }
    }
    let (mut app, state) = fixture();
    for expected in ["sunset", "night", "forest"] {
        state.launcher().adjust(launcher::MenuAction::CycleTheme);
        app.tick();
        assert_eq!(app.theme().id().as_str(), expected);
    }
}

#[test]
fn character_follows_the_active_choice_and_sessions_own_their_character() {
    use crate::ui::{Hidden, widgets::FollowBounds};
    let (mut app, state) = fixture();
    for _ in 0..3 {
        app.tick();
    }
    let actor = app
        .world
        .query::<actor::ActorFrame>()
        .iter()
        .find(|(_, marker)| !marker.launcher)
        .unwrap()
        .0;
    assert!(app.world.get::<FollowBounds>(actor).is_some());
    assert!(app.world.get::<Hidden>(actor).is_none());
    state.activate(0);
    finish_transition(&mut app);
    assert!(app.world.is_alive(actor));
    assert!(app.world.get::<Hidden>(actor).is_none());
    state.activate(0);
    for _ in 0..3 {
        app.tick();
    }
    assert!(app.world.get::<Hidden>(actor).is_some());
    assert!(
        app.world
            .query::<pixel::SessionSprite>()
            .iter()
            .next()
            .is_some()
    );
}

#[test]
fn initial_launcher_binds_focus_and_character_before_the_first_tick() {
    use crate::ui::{ComputedRect, Hidden, widgets::FollowBounds};
    let mut app = super::app_builder(crate::surface::framebuf::FramebufSurface::headless(
        640, 480,
    ))
    .build();
    let root = app.spawn_root().id();
    let state = setup_app(&mut app, root);
    app.prepare_text_layout().unwrap();
    app.render().unwrap();
    let actor = app
        .world
        .query::<actor::ActorFrame>()
        .iter()
        .find(|(_, marker)| marker.launcher)
        .unwrap()
        .0;
    let target = app.world.get::<FollowBounds>(actor).unwrap().target;
    assert!(app.world.get::<ComputedRect>(target).is_some());
    assert!(app.world.get::<Hidden>(actor).is_none());
    let frame = app
        .world
        .query::<library::LibraryFocus>()
        .iter()
        .find(|(_, marker)| marker.screen == state.launcher().screen())
        .unwrap()
        .0;
    assert_eq!(app.world.get::<FollowBounds>(frame).unwrap().target, target);
}

#[test]
fn first_tick_keeps_entity_bindings_before_layout_geometry_exists() {
    use crate::ui::{Hidden, widgets::FollowBounds};
    let mut app = super::app_builder(crate::surface::framebuf::FramebufSurface::headless(
        640, 480,
    ))
    .build();
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.tick();
    for (entity, marker) in app.world.query::<actor::ActorFrame>().iter() {
        if marker.launcher {
            assert!(app.world.get::<FollowBounds>(entity).is_some());
            assert!(app.world.get::<Hidden>(entity).is_none());
        }
    }
}

#[test]
fn discovery_loading_motion_uses_the_visible_mock_state() {
    let (mut app, state) = fixture();
    while state.scenario() != Scenario::EmptyRooms {
        state.next_scenario();
    }
    state.open_network();
    app.tick();
    assert!(state.presentation().rooms_empty);
    assert!(state.search_motion().wave.is_some());
    state.expand_discovery(true);
    app.tick();
    assert!(state.search_motion().wave.is_none());
}

#[test]
fn action_overlay_keeps_all_game_actions_inside_the_panel() {
    use crate::ui::ComputedRect;
    for (width, height) in [(360, 480), (640, 480), (900, 600)] {
        let (mut app, state) = fixture_at(width, height);
        let library = state.launcher();
        library.resume();
        library.choose_game(0, 0);
        app.render_dirty().unwrap();
        let panel = app.world.find_by_id("nearby_actions_panel").unwrap();
        let panel = app.world.get::<ComputedRect>(panel).unwrap().0;
        assert!(panel.w > Fixed::from_int(i32::from(width) * 4 / 5));
        assert!(panel.h > Fixed::from_int(i32::from(height) * 3 / 5));
        let tiles: alloc::vec::Vec<_> = app
            .world
            .query::<actions::ActionAnchor>()
            .iter()
            .filter_map(|(entity, anchor)| {
                anchor
                    .active(&library)
                    .then_some((anchor.index()?, app.world.get::<ComputedRect>(entity)?.0))
            })
            .collect();
        assert_eq!(tiles.len(), 7);
        for (index, rect) in &tiles {
            assert!(rect.x >= panel.x, "{index}: {rect:?}");
            assert!(rect.w > Fixed::ZERO && rect.h > Fixed::ZERO);
            assert!(rect.x + rect.w <= panel.x + panel.w);
            assert!(rect.y >= panel.y && rect.y + rect.h <= panel.y + panel.h);
        }
        let partial = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.render().unwrap();
        assert_eq!(
            partial,
            app.backend.framebuffer().read_pixels().unwrap().bytes()
        );
        library.dismiss_menu();
        app.render_dirty().unwrap();
        let closed = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        assert_ne!(closed, partial);
        app.render().unwrap();
        assert_eq!(
            closed,
            app.backend.framebuffer().read_pixels().unwrap().bytes()
        );
    }
}

#[test]
fn launcher_hold_launches_once_and_cancels_across_navigation() {
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    launcher_view::begin_play(&state);
    for _ in 0..10 {
        app.tick();
    }
    assert!(library.hold_progress() > Fixed::ZERO);
    launcher_view::finish_play(&state);
    assert_eq!(library.notice(), "单机游玩 · LOCAL DEMO");
    assert!(!library.holding());
    launcher_view::finish_play(&state);
    assert_eq!(library.notice(), "单机游玩 · LOCAL DEMO");
    library.back();
    launcher_view::begin_play(&state);
    for _ in 0..50 {
        app.tick();
    }
    assert!(!library.active());
    let key = state.page_key();
    launcher_view::finish_play(&state);
    assert_eq!(state.page_key(), key);
    assert_eq!(library.hold_progress(), Fixed::ZERO);
    assert_eq!(state.snapshot().source, LaunchSource::Game);
    library.resume();
    launcher_view::begin_play(&state);
    library.show_overlay(launcher::Overlay::System);
    assert!(!library.holding());
    launcher_view::finish_play(&state);
    assert_eq!(library.overlay(), Some(launcher::Overlay::System));
}

#[test]
fn hold_feedback_and_stale_frames_cannot_retrigger_a_consumed_press() {
    let mut library = launcher::Launcher::default();
    library.begin_hold(0);
    library.advance_hold(129);
    assert_eq!(library.pending_play(), None);
    assert_eq!(library.hold_progress, Fixed::ZERO);
    library.advance_hold(1);
    assert!(library.hold_progress > Fixed::ZERO);
    library.advance_hold(251);
    library.begin_hold(0);
    assert!(!library.holding());
    library.release_hold();
    assert_eq!(library.pending_play(), None);
    library.begin_hold(0);
    for _ in 0..6 {
        library.advance_hold(100);
        assert_eq!(library.pending_play(), None);
    }
    library.advance_hold(100);
    assert_eq!(library.pending_play(), Some((0, true)));
    library.acknowledge_play();
    library.begin_hold(0);
    library.advance_hold(200);
    library.release_hold();
    assert_eq!(library.pending_play(), None);
    library.begin_hold(1);
    library.advance_hold(100);
    library.release_hold();
    assert_eq!(library.pending_play(), Some((1, false)));
}

#[test]
fn native_menu_hierarchy_reflows_without_replacing_the_browser() {
    use crate::ui::ComputedRect;
    use launcher::Overlay;
    for (width, height) in [(320, 240), (640, 480)] {
        let (mut app, state) = fixture_at(width, height);
        let library = state.launcher();
        library.resume();
        library.select(4);
        for overlay in [
            Overlay::System,
            Overlay::Controls,
            Overlay::Tools,
            Overlay::Exit,
            Overlay::Power,
            Overlay::Network,
        ] {
            library.show_overlay(overlay);
            app.render_dirty().unwrap();
            let host = app.world.find_by_id("nearby_actions_panel").unwrap();
            let panel = app.world.get::<ComputedRect>(host).unwrap().0;
            let tiles: alloc::vec::Vec<_> = app
                .world
                .query::<actions::ActionAnchor>()
                .iter()
                .filter_map(|(entity, anchor)| {
                    if !anchor.active(&library) {
                        return None;
                    }
                    let mut ancestor = entity;
                    loop {
                        if crate::ui::branch::is_effectively_hidden(&app.world, ancestor) {
                            return None;
                        }
                        let Some(parent) = app.world.get::<crate::ui::Parent>(ancestor) else {
                            break;
                        };
                        ancestor = parent.0;
                    }
                    app.world.get::<ComputedRect>(entity).map(|r| r.0)
                })
                .collect();
            assert_eq!(tiles.len(), library.item_count());
            for rect in tiles {
                assert!(rect.w > Fixed::ZERO && rect.h > Fixed::ZERO);
                assert!(rect.x >= panel.x && rect.x + rect.w <= panel.x + panel.w);
                assert!(rect.y >= panel.y && rect.y + rect.h <= panel.y + panel.h);
            }
            assert_eq!(library.selected(), 4);
        }
        library.show_overlay(Overlay::Controls);
        library.adjust_level(launcher::SystemLevel::Volume, 1);
        app.render_dirty().unwrap();
        assert_eq!(library.item(0).unwrap().level.unwrap().value, Some(65));
        library.show_overlay(Overlay::Game);
        library.choose_game(2, 2);
        library.select_action(1);
        launcher_view::confirm(&state);
        assert!(library.active());
        assert_eq!(library.notice(), "此游戏暂未接入联机");
    }
}

#[test]
fn launcher_filtered_selection_and_all_tools_are_reachable() {
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    library.choose_platform(1);
    launcher_view::move_selection(&state, 1);
    assert_eq!(library.selected(), 7);
    launcher_view::confirm(&state);
    assert_eq!(library.game_key(), Some(7));
    library.dismiss_menu();
    for overlay in [
        launcher::Overlay::System,
        launcher::Overlay::Controls,
        launcher::Overlay::Tools,
        launcher::Overlay::Exit,
        launcher::Overlay::Power,
        launcher::Overlay::Network,
    ] {
        library.show_overlay(overlay);
        let count = library.item_count();
        for index in 0..count {
            library.show_overlay(overlay);
            library.select_action(index);
            launcher_view::confirm(&state);
            assert!(library.volume() <= 100 && library.brightness() <= 100);
            if !library.active() {
                library.resume();
            }
            app.tick();
        }
    }
    library.dismiss_menu();
    assert_eq!(library.screen(), launcher::Screen::Games);
}

#[test]
fn launcher_deck_retains_shelf_members_and_independent_selection_on_reversal() {
    use super::launcher::Screen;
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    library.select(4);
    for _ in 0..3 {
        app.tick();
        app.render_dirty().unwrap();
    }
    let shelf = app.world.find_by_id("nearby_shelf").unwrap();
    let children = app
        .world
        .get::<crate::ui::Children>(shelf)
        .unwrap()
        .0
        .clone();
    library.open(Screen::Platforms);
    for _ in 0..12 {
        app.tick();
        app.render_dirty().unwrap();
    }
    let middle = library.deck().expansion();
    assert!(middle > Fixed::ZERO && middle < Fixed::ONE);
    library.select(2);
    library.open(Screen::Favorites);
    assert_eq!(library.selected(), 4);
    for _ in 0..50 {
        app.tick();
        app.render_dirty().unwrap();
    }
    assert_eq!(library.deck().expansion(), Fixed::ZERO);
    assert_eq!(app.world.find_by_id("nearby_shelf"), Some(shelf));
    assert_eq!(
        app.world.get::<crate::ui::Children>(shelf).unwrap().0,
        children
    );
    library.open(Screen::Platforms);
    assert_eq!(library.selected(), 2);
}

#[test]
fn modal_keys_and_repeats_do_not_escape_or_trigger_a_pending_game_launch() {
    use crate::input::event::input::PhysicalKey;
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    library.choose_game(0, 0);
    let mut press = |position, repeat| {
        let mut key = crate::test_support::physical_key(position);
        key.repeat = Some(repeat);
        let root = app.root();
        crate::input::event::dispatch_input(&mut app.world, root, &key.into(), 1, 640, 480);
    };
    for key in [PhysicalKey::Tab, PhysicalKey::KeyJ, PhysicalKey::KeyK] {
        press(key, false);
        assert_eq!(library.overlay(), Some(launcher::Overlay::Game));
        assert!(library.active());
    }
    library.dismiss_menu();
    launcher_view::begin_play(&state);
    assert!(library.holding());
    press(PhysicalKey::KeyY, false);
    assert!(!library.holding());
    launcher_view::finish_play(&state);
    assert!(!library.menu());
    press(PhysicalKey::KeyK, true);
    assert!(!library.menu());
    press(PhysicalKey::KeyK, false);
    assert_eq!(library.overlay(), Some(launcher::Overlay::System));
    press(PhysicalKey::KeyB, true);
    assert!(library.menu());
    press(PhysicalKey::KeyB, false);
    assert!(!library.menu());
    assert!(library.games().iter().all(|game| game.played() == 0));
}

#[test]
fn launcher_tabs_and_parent_navigation_restore_the_current_catalog_location() {
    let (_app, state) = fixture();
    let library = state.launcher();
    library.resume();
    library.choose_platform(3);
    library.select(3);
    library.toggle_tab();
    assert_eq!(library.screen(), launcher::Screen::Favorites);
    library.toggle_tab();
    assert_eq!(library.screen(), launcher::Screen::Games);
    assert_eq!(library.selected(), 3);
    library.back();
    assert_eq!(library.screen(), launcher::Screen::Platforms);
    assert_eq!(library.selected(), 3);
    library.choose_platform(2);
    library.select(2);
    library.toggle_tab();
    library.choose_game(8, 8);
    assert_eq!(library.screen(), launcher::Screen::Games);
    assert_eq!(library.selected(), 2);
}

#[test]
fn retained_network_launch_and_management_use_their_existing_confirmation_paths() {
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    library.select(0);
    library.retain_network();
    launcher_view::begin_play(&state);
    launcher_view::finish_play(&state);
    assert_eq!(library.overlay(), Some(launcher::Overlay::Network));
    assert_eq!(
        library
            .games()
            .iter()
            .find(|game| game.key() == 0)
            .unwrap()
            .played(),
        0
    );
    launcher_view::confirm(&state);
    assert!(library.connected());
    assert!(!library.menu());
    library.choose_game(0, 0);
    launcher_view::confirm(&state);
    assert_eq!(library.overlay(), Some(launcher::Overlay::Network));
    library.select_action(1);
    launcher_view::confirm(&state);
    assert!(!library.connected());
    assert_eq!(
        library
            .games()
            .iter()
            .find(|game| game.key() == 0)
            .unwrap()
            .played(),
        2
    );
    library.retain_network();
    library.show_overlay(launcher::Overlay::System);
    library.select_action(3);
    launcher_view::confirm(&state);
    assert!(!library.active());
    assert!(state.snapshot().network_only);
    assert_eq!(state.snapshot().page, Page::Host);
    assert_eq!(state.snapshot().phase, Phase::NetworkConnected);
    app.render_dirty().unwrap();
    state.back_page();
    state.advance();
    assert!(!library.connected());
    assert_eq!(state.snapshot().page, Page::Choice);
    state.back_page();
    assert!(library.active());
    app.render_dirty().unwrap();
}

#[test]
fn cancelling_launcher_multiplayer_does_not_request_single_player() {
    let (_app, state) = fixture();
    for supported in [true, false] {
        state.launch_game("双人冒险".into(), supported);
        state.back_page();
        assert!(state.launcher().active());
        assert_eq!(state.snapshot().outcome, Outcome::System);
    }
    state.launch_game("双人冒险".into(), true);
    state.activate(0);
    let snapshot = state.snapshot();
    assert!(snapshot.busy);
    state.select(1);
    state.confirm();
    assert_eq!(state.snapshot(), snapshot);
}

#[test]
fn retained_client_network_management_keeps_the_joined_role() {
    let (_app, state) = fixture();
    state.launcher().resume();
    state.open_network();
    state.choose_connection(0);
    state.activate(1);
    state.advance();
    state.choose_room(0);
    for _ in 0..4 {
        state.advance();
    }
    assert_eq!(state.snapshot().phase, Phase::NetworkConnected);
    state.confirm();
    assert!(state.launcher().connected());
    state.manage_network();
    assert_eq!(state.snapshot().page, Page::Joined);
    assert_eq!(state.snapshot().phase, Phase::NetworkConnected);
}

#[test]
fn cancelling_network_only_returns_to_the_discovery_pane_and_room_selection() {
    let (_app, state) = fixture();
    state.open_network();
    state.select(1);
    state.expand_discovery(true);
    state.choose_connection(0);
    assert_eq!(state.snapshot().page, Page::Choice);
    assert!(state.snapshot().network_only);
    state.back_page();
    assert_eq!(state.snapshot().page, Page::Lobby);
    assert_eq!(state.selected(), 1);
    assert!(!state.snapshot().network_only);
    assert!(!state.launcher().active());
}

#[test]
fn retained_catalog_handles_directory_and_keyboard_selection_changes() {
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    library.choose_platform(0);
    for _ in 0..40 {
        app.tick();
        app.render_dirty().unwrap();
    }
    library.open(launcher::Screen::Favorites);
    library.select(8);
    app.render_dirty().unwrap();
    launcher_view::confirm(&state);
    app.render_dirty().unwrap();
    assert_eq!(library.screen(), launcher::Screen::Games);
    library.open(launcher::Screen::Search);
    for _ in 0..40 {
        app.tick();
        app.render_dirty().unwrap();
    }
    library.select(139);
    app.render_dirty().unwrap();
    library.back();
    app.render_dirty().unwrap();
}

#[test]
fn discovery_game_action_returns_to_the_retained_catalog_before_expanding_it() {
    for restore_catalog in [false, true] {
        let (mut app, state) = fixture();
        let library = state.launcher();
        library.resume();
        if restore_catalog {
            library.choose_platform(1);
            library.select(1);
        }
        for _ in 0..60 {
            app.tick();
            app.render_dirty().unwrap();
        }
        let screen = library.catalog_screen();
        let shelf = app.world.find_by_id("nearby_shelf").unwrap();
        let expansion = library.deck().expansion();
        state.open_network();
        for _ in 0..40 {
            app.tick();
            app.render_dirty().unwrap();
        }
        state.expand_discovery(true);
        finish_transition(&mut app);
        let route = state.page_key();
        state.choose_connection(1);
        assert!(library.active());
        assert!(!state.return_to_launcher());
        assert_eq!(library.screen(), screen);
        assert_eq!(state.page_key(), route);
        for _ in 0..5 {
            app.tick();
            app.render_dirty().unwrap();
        }
        assert!(library.deck().panel() > Fixed::ZERO);
        assert_eq!(library.deck().expansion(), expansion);
        state.open_network();
        for _ in 0..5 {
            app.tick();
            app.render_dirty().unwrap();
        }
        assert!(!library.active());
        assert!(library.deck().panel() > Fixed::ZERO);
        state.choose_connection(1);
        assert!(library.active());
        assert_eq!(library.screen(), screen);
        for _ in 0..60 {
            app.tick();
            app.render_dirty().unwrap();
        }
        assert_eq!(library.deck().panel(), Fixed::ZERO);
        assert_eq!(library.deck().expansion(), Fixed::ONE);
        assert_eq!(app.world.find_by_id("nearby_shelf"), Some(shelf));
        let partial = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.render().unwrap();
        assert_eq!(
            partial,
            app.backend.framebuffer().read_pixels().unwrap().bytes()
        );
    }
}

#[test]
fn room_panel_retains_browser_entities_and_returns_to_the_same_selection() {
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    library.select(4);
    for _ in 0..40 {
        app.tick();
        app.render_dirty().unwrap();
    }
    let shelf = app.world.find_by_id("nearby_shelf").unwrap();
    state.launch_game("双人冒险".into(), true);
    for _ in 0..40 {
        app.tick();
        app.render_dirty().unwrap();
    }
    assert!(state.return_to_launcher());
    assert_eq!(library.deck().panel(), Fixed::ONE);
    assert_eq!(app.world.find_by_id("nearby_shelf"), Some(shelf));
    let panel = app.world.find_by_id("nearby_room_panel").unwrap();
    let rect = app.world.get::<crate::ui::ComputedRect>(panel).unwrap().0;
    assert!(rect.w > 500 && rect.h > Fixed::from_int(350));
    let actor = app
        .world
        .query::<actor::ActorFrame>()
        .iter()
        .find(|(_, frame)| frame.launcher)
        .unwrap()
        .0;
    let target = app
        .world
        .get::<crate::ui::widgets::FollowBounds>(actor)
        .unwrap()
        .target;
    let body = app
        .world
        .query::<input::SelectionFrame>()
        .iter()
        .find(|(_, frame)| frame.room && frame.page == state.page_key())
        .unwrap()
        .1
        .body;
    assert!(input::contains(body, target, |e| app
        .world
        .get::<crate::ui::Parent>(e)
        .map(|p| p.0)));
    state.back_page();
    assert!(library.active());
    for _ in 0..40 {
        app.tick();
        app.render_dirty().unwrap();
    }
    assert_eq!(library.deck().panel(), Fixed::ZERO);
    assert_eq!(library.selected(), 4);
    assert_eq!(app.world.find_by_id("nearby_shelf"), Some(shelf));
}

#[test]
fn modal_background_uses_output_history_until_the_overlay_closes() {
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    app.render().unwrap();
    library.show_overlay(launcher::Overlay::System);
    for _ in 0..40 {
        app.tick();
        app.render_dirty().unwrap();
    }
    let pixel =
        |app: &mut TestApp| app.backend.framebuffer().read_pixels().unwrap().bytes()[..4].to_vec();
    let frozen = pixel(&mut app);
    library.adjust(launcher::MenuAction::CycleTheme);
    for _ in 0..5 {
        app.tick();
        app.render_dirty().unwrap();
    }
    assert_eq!(app.theme().id().as_str(), "sunset");
    assert_eq!(pixel(&mut app), frozen);
    library.dismiss_menu();
    for _ in 0..5 {
        app.tick();
        app.render_dirty().unwrap();
    }
    assert_ne!(pixel(&mut app), frozen);
    let partial = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    app.render().unwrap();
    assert_eq!(
        partial,
        app.backend.framebuffer().read_pixels().unwrap().bytes()
    );
}

#[test]
fn modal_panels_remain_drawable_without_offscreen_capacity() {
    let surface = crate::surface::framebuf::FramebufSurface::headless(640, 480);
    let (mut app, state) = fixture_from(
        super::app_builder(surface)
            .config(crate::app::AppConfig::default().offscreen_pool_budget(0))
            .build(),
    );
    state.launcher().resume();
    state.launcher().show_overlay(launcher::Overlay::System);
    app.render().unwrap();
    assert!(app.world.find_by_id("nearby_actions_panel").is_some());
    let tile = app
        .world
        .query::<actions::ActionAnchor>()
        .iter()
        .find(|(_, marker)| marker.index() == Some(0) && marker.active(&state.launcher()))
        .unwrap()
        .0;
    let rect = app.world.get::<crate::ui::ComputedRect>(tile).unwrap().0;
    let expected = app.theme().resolve(style::ACCENT);
    assert_eq!(
        app.backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .get_pixel(rect.x.to_int() + 4, rect.y.to_int() + 4),
        expected
    );
}

#[test]
fn launcher_pages_and_actions_reuse_the_application_and_keep_game_identity() {
    use super::launcher::Screen;
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    app.render_dirty().unwrap();
    let identity = library.games().entries().next().unwrap().0;
    for screen in [Screen::Platforms, Screen::Search, Screen::Favorites] {
        library.open(screen);
        for _ in 0..90 {
            app.tick();
        }
        app.render_dirty().unwrap();
        assert_eq!(library.screen(), screen);
        assert_eq!(library.games().entries().next().unwrap().0, identity);
    }
    library.choose_game(0, 0);
    app.render_dirty().unwrap();
    library.toggle_favorite();
    assert!(!library.games().get_by_id(identity).unwrap().favorite());
    app.render_dirty().unwrap();
    library.toggle_favorite();
    library.dismiss_menu();
    library.open(Screen::Platforms);
    library.choose_platform(2);
    library.choose_game(2, 2);
    library.dismiss_menu();
    assert_eq!(library.screen(), Screen::Games);
    assert_eq!(library.platform(), 2);
    state.launch_game("方块世界".into(), false);
    app.render_dirty().unwrap();
    assert_eq!(state.snapshot().page, Page::Unavailable);
    library.resume();
    app.render_dirty().unwrap();
    assert_eq!(library.games().entries().next().unwrap().0, identity);
}

#[test]
fn launcher_search_and_tools_are_local_and_reversible() {
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    library.open(launcher::Screen::Search);
    library.type_key("X");
    assert_eq!(library.query(), "X");
    library.type_key("退格");
    assert!(library.query().is_empty());
    library.set_query("冒险".into());
    assert_eq!(
        library
            .games()
            .iter()
            .filter(|game| game.matches("adventure"))
            .count(),
        1
    );
    app.render_dirty().unwrap();
    library.show_overlay(launcher::Overlay::System);
    library.show_overlay(launcher::Overlay::Controls);
    library.show_overlay(launcher::Overlay::Tools);
    library.network();
    library.back();
    assert_eq!(library.overlay(), Some(launcher::Overlay::Controls));
    library.back();
    assert_eq!(library.overlay(), Some(launcher::Overlay::System));
    assert!(library.connected());
    state.open_network();
    assert!(!library.active());
    assert_eq!(state.snapshot().source, LaunchSource::Menu);
    assert_eq!(state.snapshot().page, Page::Lobby);
}

#[test]
fn discovery_panes_share_the_mounted_page_and_join_through_candidates() {
    let (mut app, state) = fixture();
    state.launcher().resume();
    state.open_network();
    finish_transition(&mut app);
    let deck = discovery_deck(&app, &state);
    let key = state.page_key();
    state.expand_discovery(true);
    assert_eq!(state.page_key(), key);
    finish_transition(&mut app);
    for _ in 0..24 {
        app.tick();
    }
    assert_eq!(discovery_deck(&app, &state), deck);
    assert_eq!(state.motion().deck, Fixed::ONE);
    state.back_page();
    finish_transition(&mut app);
    for _ in 0..24 {
        app.tick();
    }
    assert_eq!(state.motion().deck, Fixed::ZERO);
    assert_eq!(discovery_deck(&app, &state), deck);
    state.choose_room(0);
    assert_eq!(state.snapshot().phase, Phase::ResolvingGame);
    state.advance();
    assert_eq!(state.snapshot().page, Page::Candidates);
    assert_eq!(state.snapshot().phase, Phase::SelectingGame);
    state.activate(0);
    assert_eq!(state.snapshot().page, Page::Joined);
    assert_eq!(state.snapshot().phase, Phase::Connecting);
    state.back_page();
    state.advance();
    assert_eq!(state.snapshot().page, Page::Lobby);
    finish_transition(&mut app);
    let partial = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    app.render().unwrap();
    assert_eq!(
        partial,
        app.backend.framebuffer().read_pixels().unwrap().bytes()
    );
}

#[test]
fn discovery_focus_and_characters_stay_in_the_active_pane_at_native_sizes() {
    use crate::ui::{Hidden, widgets::FollowBounds};
    for (width, height) in [(320, 240), (640, 480), (900, 600)] {
        let (mut app, state) = fixture_at(width, height);
        state.open_network();
        for expanded in [false, true, false] {
            state.expand_discovery(expanded);
            finish_transition(&mut app);
            let body = discovery_deck(&app, &state);
            let frames: alloc::vec::Vec<_> = app
                .world
                .query::<input::SelectionFrame>()
                .iter()
                .filter(|(e, frame)| {
                    frame.page == state.page_key()
                        && frame.room
                        && app.world.get::<Hidden>(*e).is_none()
                })
                .map(|(e, _)| e)
                .collect();
            assert_eq!(frames.len(), 1);
            let target = app.world.get::<FollowBounds>(frames[0]).unwrap().target;
            let marker = app.world.get::<input::SelectionTarget>(target).unwrap();
            assert!(marker.active(&state));
            assert!(input::contains(body, target, |e| app
                .world
                .get::<crate::ui::Parent>(e)
                .map(|p| p.0)));
            assert!(state.deck_height() > Fixed::ZERO);
        }
    }
}

#[test]
fn catalog_windows_keyboard_and_game_selection_share_the_native_routes() {
    use launcher::Screen;
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    library.open(Screen::Search);
    assert!(library.keyboard());
    assert_eq!(library.selected(), 100);
    library.select(100);
    launcher_view::confirm(&state);
    assert_eq!(library.query(), "Q");
    library.type_key("退格");
    library.type_key("空格");
    library.type_key("清空");
    assert!(library.query().is_empty());
    library.set_query("racing".into());
    assert!(!library.keyboard());
    assert_eq!(library.selected(), 1);
    for _ in 0..40 {
        app.tick();
        app.render_dirty().unwrap();
    }
    launcher_view::confirm(&state);
    assert_eq!(library.game_key(), Some(1));
    library.dismiss_menu();
    library.open(Screen::Platforms);
    for selection in 0..6 {
        library.select(selection);
        app.tick();
        app.render_dirty().unwrap();
        let target =
            app.world
                .query::<library::LibraryTarget>()
                .iter()
                .find_map(|(entity, row)| {
                    (row.screen == Screen::Platforms && row.key == selection).then_some(entity)
                });
        assert!(target.is_some());
    }
    library.open(Screen::Search);
    library.set_query("not-a-game".into());
    for _ in 0..40 {
        app.tick();
        app.render_dirty().unwrap();
    }
    let partial = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    app.render().unwrap();
    assert_eq!(
        partial,
        app.backend.framebuffer().read_pixels().unwrap().bytes()
    );
}

#[test]
fn launcher_j_k_shortcuts_keep_connection_and_settings_interactive() {
    use crate::input::event::input::PhysicalKey;
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    app.render_dirty().unwrap();
    let mut press = |key, now| {
        let root = app.root();
        crate::input::event::dispatch_input(
            &mut app.world,
            root,
            &crate::test_support::physical_key(key).into(),
            now,
            640,
            480,
        );
        for _ in 0..20 {
            app.tick();
            app.render_dirty().unwrap();
        }
    };
    press(PhysicalKey::KeyK, 1);
    assert!(library.menu());
    assert_eq!(library.overlay(), Some(launcher::Overlay::System));
    press(PhysicalKey::KeyB, 2);
    assert!(!library.menu());
    press(PhysicalKey::KeyJ, 3);
    assert!(!library.active());
    assert_eq!(state.focus_page(), Page::Lobby);
    press(PhysicalKey::ArrowDown, 4);
    press(PhysicalKey::KeyB, 5);
    assert!(library.active());
    for cycle in 0..3 {
        press(PhysicalKey::KeyJ, 10 + cycle * 2);
        assert_eq!(state.focus_page(), Page::Lobby);
        press(PhysicalKey::KeyB, 11 + cycle * 2);
        assert!(library.active());
    }
    library.open(launcher::Screen::Search);
    assert!(library.keyboard());
    press(PhysicalKey::KeyK, 6);
    assert!(!library.keyboard());
    press(PhysicalKey::KeyK, 7);
    assert!(library.keyboard());
    library.open(launcher::Screen::Favorites);
    press(PhysicalKey::Space, 8);
    press(PhysicalKey::F1, 9);
    assert!(library.active());
    assert!(!library.menu());
}

#[test]
fn physical_keyboard_controls_the_active_launcher_instead_of_the_hidden_connection_page() {
    use crate::input::event::input::PhysicalKey;
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    app.render_dirty().unwrap();
    let root = app.root();
    crate::input::event::dispatch_input(
        &mut app.world,
        root,
        &crate::test_support::physical_key(PhysicalKey::KeyA).into(),
        1,
        640,
        480,
    );
    assert!(library.menu());
    assert_eq!(state.snapshot().page, Page::Mode);
    crate::input::event::dispatch_input(
        &mut app.world,
        root,
        &crate::test_support::physical_key(PhysicalKey::KeyB).into(),
        2,
        640,
        480,
    );
    assert!(!library.menu());
    assert_eq!(state.snapshot().page, Page::Mode);
}

#[test]
fn launcher_rapid_route_changes_and_partial_repaint_match_full_repaint() {
    let (mut app, state) = fixture();
    let library = state.launcher();
    library.resume();
    for screen in [
        launcher::Screen::Platforms,
        launcher::Screen::Search,
        launcher::Screen::Favorites,
    ] {
        library.open(screen);
        for _ in 0..3 {
            app.tick();
        }
    }
    for _ in 0..120 {
        app.tick();
    }
    library.choose_game(0, 0);
    app.render_dirty().unwrap();
    let partial = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    app.render().unwrap();
    assert_eq!(
        partial,
        app.backend.framebuffer().read_pixels().unwrap().bytes()
    );
    library.dismiss_menu();
    library.open(launcher::Screen::Platforms);
    library.choose_platform(3);
    for _ in 0..120 {
        app.tick();
    }
    library.back();
    for _ in 0..120 {
        app.tick();
    }
    assert_eq!(library.screen(), launcher::Screen::Platforms);
}

#[test]
fn resizing_keeps_the_page_and_matches_direct_layout_at_the_same_size() {
    use crate::surface::framebuf::FramebufSurface;
    use crate::ui::{ComputedRect, widgets::Text};

    assert_eq!(DEMO_SIZE.fixed_size(), None);
    let (mut app, state) = fixture_at(640, 480);
    for (width, height) in [(640, 480), (360, 640), (900, 480)] {
        let flush: fn(&[u8], PhysicalRect) = |_, _| {};
        app.backend = FramebufSurface::new(width, height, flush);
        app.render_dirty().unwrap();
        app.render_dirty().unwrap();
        assert_eq!(state.snapshot().page, Page::Mode);
        let (direct, _) = fixture_at(width, height);
        let geometry = |app: &TestApp| {
            app.world
                .query::<Text>()
                .iter()
                .filter_map(|(entity, text)| {
                    Some((
                        text.resolve(app.world.resource()).to_string(),
                        app.world.get::<ComputedRect>(entity)?.0,
                    ))
                })
                .collect::<alloc::vec::Vec<_>>()
        };
        assert_eq!(geometry(&app), geometry(&direct), "{width} x {height}");
        for (_, text) in &geometry(&app) {
            assert!(text.w >= 12, "{width} x {height}: {text:?}");
            assert!(text.h >= 12, "{width} x {height}: {text:?}");
        }
    }
}

fn finish_transition(app: &mut TestApp) {
    let host = app.world.find_by_id("nearby_pages").unwrap();
    for _ in 0..240 {
        app.tick();
        if transition::running(&app.world, host).is_none() {
            return;
        }
    }
    panic!("Nearby page transition did not settle");
}

fn frames(app: &TestApp) -> alloc::vec::Vec<Entity> {
    app.world
        .query::<input::SelectionFrame>()
        .iter()
        .map(|(entity, _)| entity)
        .collect()
}

#[test]
fn page_intent_and_direction_are_published_together_and_reverse_without_jumping() {
    use crate::ui::widgets::{
        WidgetTransform,
        navigation::{PageDirection, PageTransition},
    };
    let (mut app, state) = fixture();
    let host = app.world.find_by_id("nearby_pages").unwrap();
    let x = |app: &TestApp, entity| {
        app.world
            .get::<WidgetTransform>(entity)
            .unwrap()
            .0
            .apply_point(crate::types::Point::ZERO)
            .x
    };
    state.activate(0);
    app.render_dirty().unwrap();
    let pair = transition::running(&app.world, host).unwrap();
    assert!(x(&app, pair.to) > Fixed::ZERO);
    app.tick();
    app.tick();
    let position = x(&app, pair.to);
    state.back_page();
    app.render_dirty().unwrap();
    assert_eq!(x(&app, pair.to), position);
    assert_eq!(
        transition::running(&app.world, host).unwrap().destination(),
        pair.from
    );
    state.activate(1);
    app.render_dirty().unwrap();
    finish_transition(&mut app);
    assert_eq!(state.snapshot().page, Page::Games);
    state.back_page();
    app.render_dirty().unwrap();
    let returning = transition::running(&app.world, host).unwrap();
    assert!(x(&app, returning.to) < Fixed::ZERO);
    finish_transition(&mut app);
    assert_eq!(state.snapshot().page, Page::Mode);
    state.activate(0);
    app.render_dirty().unwrap();
    finish_transition(&mut app);
    state.activate(0);
    app.render_dirty().unwrap();
    finish_transition(&mut app);
    state.back_page();
    app.render_dirty().unwrap();
    finish_transition(&mut app);
    state.advance();
    app.render_dirty().unwrap();
    let returning = transition::running(&app.world, host).unwrap();
    assert!(x(&app, returning.to) < Fixed::ZERO);
    assert!(
        state.transition()
            == PageTransition::slide(crate::anim::SNAPPY).with_direction(PageDirection::Backward)
    );
    finish_transition(&mut app);
    assert_eq!(state.snapshot().page, Page::Choice);
}

#[test]
fn page_transitions_animate_but_session_progress_retains_the_mounted_page() {
    let (mut app, state) = fixture();
    let initial_frame = frames(&app)[0];
    assert!(
        app.world
            .get::<crate::ui::widgets::FollowBounds>(initial_frame)
            .is_some()
    );
    state.activate(0);
    app.render_dirty().unwrap();
    let host = app.world.find_by_id("nearby_pages").unwrap();
    assert!(transition::running(&app.world, host).is_some());
    assert_eq!(frames(&app).len(), 2);
    for _ in 0..8 {
        app.tick();
        let pixels = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.render().unwrap();
        assert_eq!(
            pixels,
            app.backend.framebuffer().read_pixels().unwrap().bytes()
        );
    }
    finish_transition(&mut app);
    assert!(!app.world.is_alive(initial_frame));
    state.activate(0);
    app.render_dirty().unwrap();
    finish_transition(&mut app);
    let mounted = frames(&app);
    let route = state.page_key();
    for _ in 0..3 {
        state.advance();
        app.render_dirty().unwrap();
    }
    state.confirm();
    state.advance();
    app.render_dirty().unwrap();
    assert_eq!(state.snapshot().phase, Phase::NetworkConnected);
    assert_eq!(state.page_key(), route);
    assert_eq!(frames(&app), mounted);
    assert!(transition::running(&app.world, host).is_none());
    assert!(
        app.world
            .query::<crate::ui::widgets::Text>()
            .iter()
            .any(|(_, text)| text.resolve(app.world.resource()) == "192.168.4.1")
    );
    state.confirm();
    app.render_dirty().unwrap();
    assert!(state.launcher().active());
    assert!(state.launcher().connected());
    assert_eq!(state.snapshot().outcome, Outcome::KeepNetwork);
    assert!(!state.return_to_launcher());
}

#[test]
fn direct_game_entry_and_current_game_shortcut_use_the_same_session_flow() {
    let (mut app, state) = fixture();
    state.launcher().resume();
    state.switch_entry();
    assert!(!state.launcher().active());
    assert!(!state.return_to_launcher());
    assert_eq!(state.snapshot().page, Page::Choice);
    state.back_page();
    assert!(state.launcher().active());
    assert_eq!(state.snapshot().outcome, Outcome::SinglePlayer);
    state.open_network();
    state.expand_discovery(true);
    assert!(state.current_game());
    state.choose_connection(2);
    assert_eq!(state.snapshot().page, Page::Host);
    assert_eq!(state.snapshot().phase, Phase::Creating);
    assert_eq!(state.snapshot().source, LaunchSource::Game);
    for _ in 0..3 {
        state.advance();
    }
    state.confirm();
    state.confirm();
    state.advance();
    app.render_dirty().unwrap();
    assert!(state.launcher().active());
    assert_eq!(state.snapshot().outcome, Outcome::Multiplayer);
}

#[test]
fn connection_catalog_edits_the_same_favorites_without_replacing_entries() {
    let (mut app, state) = fixture();
    let library = state.launcher();
    let identities: alloc::vec::Vec<_> = library.games().entries().map(|item| item.0).collect();
    state.activate(1);
    finish_transition(&mut app);
    state.select(1);
    assert!(state.selected_platform() == consoles::Platform::from_id(launcher::PLATFORMS[1].1));
    assert!(state.entry_favorite(1));
    state.toggle_game_favorite();
    assert!(!state.entry_favorite(1));
    assert_eq!(
        library
            .games()
            .entries()
            .map(|item| item.0)
            .collect::<alloc::vec::Vec<_>>(),
        identities
    );
    app.render_dirty().unwrap();
    let partial = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    app.render().unwrap();
    assert_eq!(
        partial,
        app.backend.framebuffer().read_pixels().unwrap().bytes()
    );
}

#[test]
fn discovery_refresh_and_rapid_return_do_not_replace_the_wrong_page() {
    let (mut app, state) = fixture();
    state.switch_entry();
    app.render_dirty().unwrap();
    finish_transition(&mut app);
    state.activate(1);
    app.render_dirty().unwrap();
    finish_transition(&mut app);
    let mounted = frames(&app);
    state.advance();
    app.render_dirty().unwrap();
    assert_eq!(frames(&app), mounted);
    state.refresh_rooms();
    app.render_dirty().unwrap();
    state.advance();
    app.render_dirty().unwrap();
    assert_eq!(frames(&app), mounted);
    state.activate(0);
    app.render_dirty().unwrap();
    app.tick();
    state.back_page();
    app.render_dirty().unwrap();
    state.advance();
    app.render_dirty().unwrap();
    finish_transition(&mut app);
    assert_eq!(state.snapshot().page, Page::Rooms);
    assert_eq!(frames(&app).len(), 1);
    let pixels = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    app.render().unwrap();
    assert_eq!(
        pixels,
        app.backend.framebuffer().read_pixels().unwrap().bytes()
    );
}

#[test]
fn pixel_fonts_cover_the_demo_charset_at_native_sizes() {
    for (size, bytes) in [
        (
            12,
            include_bytes!("../../../../../src/gallery/demos/assets/nearby-menu.mirx").as_slice(),
        ),
        (
            24,
            include_bytes!("../../../../../src/gallery/demos/assets/nearby-title.mirx").as_slice(),
        ),
    ] {
        let font = Font::from_mirx_with("Nearby", size, bytes, &mirx::reader::PayloadLimits::HOST)
            .unwrap();
        for character in include_str!("../../../../../src/gallery/demos/assets/nearby-charset.txt")
            .chars()
            .filter(|c| !c.is_control())
        {
            assert!(
                font.map_char(character).is_some(),
                "missing {character} at {size}px"
            );
        }
    }
}

#[test]
fn local_session_transitions_do_not_retain_closed_network_state() {
    let mut model = model::DisplayState::default();
    model.activate(0);
    assert_eq!(model.snapshot().page, Page::Choice);
    model.activate(0);
    for _ in 0..3 {
        model.advance();
    }
    assert_eq!(model.snapshot().phase, Phase::ApprovalPending);
    model.advance();
    assert_eq!(model.snapshot().phase, Phase::ApprovalPending);
    model.confirm();
    assert_eq!(model.snapshot().phase, Phase::NetworkConfirming);
    model.advance();
    assert_eq!(model.snapshot().phase, Phase::NetworkConnected);
    assert!(!model.snapshot().peers.is_empty());
    model.back_page();
    assert_eq!(model.snapshot().page, Page::Leaving);
    model.advance();
    assert_eq!(model.snapshot().page, Page::Choice);
    assert!(model.snapshot().peers.is_empty());
    assert!(model.snapshot().local_address.is_empty());
}

fn set_scenario(model: &mut model::DisplayState, scenario: Scenario) {
    for _ in 0..10 {
        if model.scenario() == scenario {
            return;
        }
        model.next_scenario();
    }
    panic!("scenario is not reachable");
}

#[test]
fn simulation_remote_replies_preserve_local_host_approval_and_start() {
    use super::simulation::{Action, Route};
    let mut state = model::DisplayState::default();
    state.run_simulation(Route::Host, Scenario::Normal);
    for phase in [Phase::Creating, Phase::WaitingPeer, Phase::PeerPreparing] {
        assert_eq!(state.presentation().phase, phase);
        state.simulate(Action::Advance);
    }
    assert_eq!(state.presentation().phase, Phase::ApprovalPending);
    state.simulate(Action::Advance);
    assert_eq!(state.presentation().phase, Phase::ApprovalPending);
    state.confirm();
    assert_eq!(state.presentation().phase, Phase::HostReady);
    state.simulate(Action::Advance);
    assert_eq!(state.presentation().phase, Phase::HostReady);
    state.confirm();
    state.simulate(Action::Advance);
    assert!(state.launcher.active());
    assert_eq!(state.presentation().outcome, Outcome::Multiplayer);
}

#[test]
fn simulation_client_can_be_rejected_reconnect_and_keep_the_network() {
    use super::simulation::{Action, Route};
    let mut state = model::DisplayState::default();
    state.run_simulation(Route::NetworkJoin, Scenario::Normal);
    assert_eq!(state.presentation().phase, Phase::Connecting);
    state.simulate(Action::Advance);
    assert_eq!(state.presentation().phase, Phase::ApprovalPendingClient);
    state.simulate(Action::Reject);
    assert_eq!(state.presentation().phase, Phase::Failed);
    assert!(!state.simulation_note.is_empty());
    state.run_simulation(Route::NetworkJoin, Scenario::Normal);
    for _ in 0..3 {
        state.simulate(Action::Advance);
    }
    assert_eq!(state.presentation().phase, Phase::NetworkConnected);
    state.simulate(Action::Disconnect);
    assert_eq!(state.presentation().phase, Phase::NetworkReconnecting);
    state.simulate(Action::Advance);
    assert_eq!(state.presentation().phase, Phase::NetworkConnected);
    state.confirm();
    assert_eq!(state.presentation().outcome, Outcome::KeepNetwork);
    assert!(state.launcher.connected());
    state.stop_simulation();
    assert!(state.launcher.active());
    assert!(!state.launcher.connected());
    assert!(!state.presentation().connected);
}

#[test]
fn simulation_faults_only_apply_to_the_current_operation_and_restore_is_retryable() {
    use super::simulation::{Action, Route};
    let mut state = model::DisplayState::default();
    state.run_simulation(Route::Host, Scenario::Normal);
    for action in [Action::Reject, Action::Disconnect, Action::RestoreFailure] {
        let before = state.snapshot();
        state.simulate(action);
        assert_eq!(state.snapshot(), before);
    }
    state.simulate(Action::Failure);
    assert_eq!(state.presentation().phase, Phase::Failed);
    state.run_simulation(Route::Host, Scenario::Normal);
    assert!(state.simulation_note.is_empty());
    state.simulate(Action::Advance);
    state.simulate(Action::Timeout);
    assert_eq!(state.presentation().phase, Phase::Failed);
    state.run_simulation(Route::NetworkHost, Scenario::RestoreFailure);
    state.simulate(Action::RestoreFailure);
    assert_eq!(state.presentation().phase, Phase::RestoreFailed);
    state.simulate(Action::RestoreSuccess);
    assert_eq!(state.presentation().phase, Phase::RestoreFailed);
    state.confirm();
    assert_eq!(state.presentation().phase, Phase::Leaving);
    state.simulate(Action::RestoreSuccess);
    assert_eq!(state.presentation().phase, Phase::Idle);
    assert_eq!(state.presentation().page, Page::Choice);
    assert!(!state.presentation().connected);
}

#[test]
fn every_simulation_preset_restarts_and_reaches_its_advertised_condition() {
    use super::simulation::{Action, Route, SCENARIOS};
    let mut state = model::DisplayState::default();
    for scenario in SCENARIOS {
        for _ in 0..2 {
            state.run_simulation(Route::InGame.for_scenario(scenario), scenario);
            match scenario {
                Scenario::Normal => {
                    assert_eq!(state.presentation().source, LaunchSource::Game);
                    assert_eq!(state.presentation().page, Page::Choice);
                }
                Scenario::ConnectionFailure | Scenario::RestoreFailure => {
                    state.simulate(Action::Advance);
                    assert_eq!(
                        state.presentation().phase,
                        if scenario == Scenario::ConnectionFailure {
                            Phase::Failed
                        } else {
                            Phase::RestoreFailed
                        }
                    );
                }
                Scenario::ExistingRoom => {
                    assert_eq!(state.presentation().phase, Phase::RoomActive);
                }
                Scenario::EmptyRooms => {
                    assert_eq!(state.presentation().page, Page::Rooms);
                    assert!(state.presentation().rooms_empty);
                }
                Scenario::Reconnect => {
                    for _ in 0..3 {
                        state.simulate(Action::Advance);
                    }
                    assert_eq!(state.presentation().phase, Phase::NetworkConnected);
                    state.simulate(Action::Advance);
                    assert_eq!(state.presentation().phase, Phase::NetworkReconnecting);
                    state.simulate(Action::Advance);
                    assert_eq!(state.presentation().phase, Phase::NetworkConnected);
                }
                Scenario::PeerClosed => {
                    for _ in 0..3 {
                        state.simulate(Action::Advance);
                    }
                    state.confirm();
                    state.simulate(Action::Advance);
                    assert_eq!(state.presentation().phase, Phase::Closed);
                }
                Scenario::EmptyGames => {
                    assert_eq!(state.presentation().phase, Phase::ResolvingGame);
                    state.simulate(Action::Advance);
                    assert_eq!(state.presentation().page, Page::Candidates);
                    assert!(state.presentation().entries_empty);
                }
                Scenario::UnsupportedGame => {
                    assert_eq!(state.presentation().page, Page::Unavailable);
                }
            }
        }
    }
}

#[test]
fn fixed_surfaces_do_not_replace_the_demo_with_an_inspector_overlay() {
    let (mut app, state) = fixture();
    app.render().unwrap();
    let body = app.world.find_by_id("nearby_demo_content").unwrap();
    let original = app.world.get::<crate::ui::ComputedRect>(body).unwrap().0;
    state.toggle_controls();
    app.prepare_text_layout().unwrap();
    app.render_dirty().unwrap();
    assert!(
        app.world
            .find_by_id("nearby_simulation")
            .is_none_or(|entity| crate::ui::branch::is_hidden_in_tree(&app.world, entity))
    );
    assert_eq!(
        app.world.get::<crate::ui::ComputedRect>(body).unwrap().0,
        original
    );
}

fn enter_host(model: &mut model::DisplayState, network: bool) {
    if network {
        model.activate(0);
    } else {
        model.switch_entry();
    }
    model.activate(0);
}

#[test]
fn game_entry_returns_to_game_instead_of_the_game_picker() {
    let mut model = model::DisplayState::default();
    model.switch_entry();
    assert_eq!(model.snapshot().source, LaunchSource::Game);
    assert_eq!(model.snapshot().page, Page::Choice);
    model.back_page();
    assert!(model.launcher.active());
    assert_eq!(model.snapshot().outcome, Outcome::SinglePlayer);
    model.restart();
    model.activate(1);
    assert_eq!(model.snapshot().page, Page::Rooms);
    model.advance();
    model.activate(0);
    assert_eq!(model.snapshot().page, Page::Joined);
    model.back_page();
    model.advance();
    assert_eq!(model.snapshot().page, Page::Rooms);
    model.back_page();
    model.back_page();
    assert_eq!(model.snapshot().outcome, Outcome::SinglePlayer);
    model.switch_entry();
    model.expand_discovery(true);
    model.activate(1);
    model.activate(0);
    model.back_page();
    assert_eq!(model.snapshot().page, Page::Games);
}

#[test]
fn mock_progress_cannot_replace_local_confirmation_and_has_a_launch_outcome() {
    let mut model = model::DisplayState::default();
    enter_host(&mut model, false);
    for phase in [Phase::Creating, Phase::WaitingPeer, Phase::PeerPreparing] {
        assert_eq!(model.snapshot().phase, phase);
        model.confirm();
        assert_eq!(model.snapshot().phase, phase);
        model.advance();
    }
    assert_eq!(model.snapshot().phase, Phase::ApprovalPending);
    model.confirm();
    assert_eq!(model.snapshot().phase, Phase::HostReady);
    model.advance();
    assert_eq!(model.snapshot().phase, Phase::HostReady);
    model.confirm();
    assert_eq!(model.snapshot().phase, Phase::Starting);
    model.advance();
    assert_eq!(model.snapshot().outcome, Outcome::Multiplayer);
    assert!(model.launcher.active());
}

#[test]
fn mock_faults_have_recovery_paths_and_do_not_leak_into_new_sessions() {
    for scenario in [
        Scenario::ConnectionFailure,
        Scenario::RestoreFailure,
        Scenario::ExistingRoom,
    ] {
        let mut model = model::DisplayState::default();
        set_scenario(&mut model, scenario);
        enter_host(&mut model, false);
        match scenario {
            Scenario::ConnectionFailure => {
                model.advance();
                assert_eq!(model.snapshot().phase, Phase::Failed);
                model.back_page();
            }
            Scenario::RestoreFailure => {
                model.back_page();
                model.advance();
                assert_eq!(model.snapshot().phase, Phase::RestoreFailed);
                model.confirm();
            }
            Scenario::ExistingRoom => {
                assert_eq!(model.snapshot().phase, Phase::RoomActive);
                model.confirm();
            }
            _ => unreachable!(),
        }
        model.advance();
        assert_eq!(model.snapshot().page, Page::Choice);
        assert_eq!(model.snapshot().phase, Phase::Idle);
        model.activate(0);
        model.advance();
        assert_eq!(model.snapshot().phase, Phase::WaitingPeer);
    }
}

#[test]
fn client_discovery_connection_and_remote_events_are_distinct() {
    for network in [false, true] {
        let mut model = model::DisplayState::default();
        if network {
            model.activate(0);
        } else {
            model.switch_entry();
        }
        model.activate(1);
        model.activate(0);
        assert_eq!(model.snapshot().page, Page::Rooms);
        model.advance();
        model.activate(2);
        assert_eq!(model.snapshot().page, Page::Rooms);
        model.activate(0);
        let phases: &[Phase] = if network {
            &[
                Phase::Connecting,
                Phase::ApprovalPendingClient,
                Phase::NetworkConfirming,
            ]
        } else {
            &[
                Phase::Connecting,
                Phase::Checking,
                Phase::Notifying,
                Phase::WaitingStart,
                Phase::Starting,
            ]
        };
        for phase in phases {
            assert_eq!(model.snapshot().phase, *phase);
            model.confirm();
            assert_eq!(model.snapshot().phase, *phase);
            model.advance();
        }
        if network {
            model.confirm();
            assert_eq!(model.snapshot().outcome, Outcome::KeepNetwork);
            assert!(model.snapshot().connected);
        } else {
            assert_eq!(model.snapshot().outcome, Outcome::Multiplayer);
        }
        assert!(model.launcher.active());
    }
    for (scenario, phase) in [
        (Scenario::Reconnect, Phase::NetworkReconnecting),
        (Scenario::PeerClosed, Phase::Closed),
    ] {
        let mut model = model::DisplayState::default();
        set_scenario(&mut model, scenario);
        enter_host(&mut model, true);
        for _ in 0..3 {
            model.advance();
        }
        model.confirm();
        model.advance();
        model.advance();
        assert_eq!(model.snapshot().phase, phase);
        if scenario == Scenario::Reconnect {
            model.advance();
            assert!(model.snapshot().connected);
        } else {
            assert!(!model.snapshot().connected);
            model.confirm();
            model.advance();
            assert_eq!(model.snapshot().page, Page::Choice);
        }
    }
    let mut model = model::DisplayState::default();
    set_scenario(&mut model, Scenario::EmptyRooms);
    model.activate(0);
    model.activate(1);
    model.advance();
    model.activate(0);
    assert_eq!(model.snapshot().page, Page::Rooms);
    assert!(!model.rooms_visible());
    set_scenario(&mut model, Scenario::EmptyGames);
    model.activate(1);
    model.activate(0);
    assert_eq!(model.snapshot().page, Page::Games);
    assert!(model.snapshot().entries.is_empty());
    set_scenario(&mut model, Scenario::UnsupportedGame);
    model.switch_entry();
    assert_eq!(model.snapshot().page, Page::Unavailable);
    model.back_page();
    assert_eq!(model.snapshot().outcome, Outcome::SinglePlayer);
}

#[test]
fn all_pages_render_through_one_registered_model() {
    let mut app = super::app_builder(crate::surface::framebuf::FramebufSurface::headless(
        640, 480,
    ))
    .build();
    let root = app.spawn_root().id();
    let state = setup_app(&mut app, root);
    state.launcher().close();
    for index in 0..3 {
        app.set_theme(palette::theme(index)).unwrap();
    }
    app.prepare_text_layout().unwrap();
    app.render().unwrap();
    assert!(app.dirty_regions().unwrap().is_empty());
    for action in [1, 0, 0, 9, 9, 9, 9, 8, 8, 8, 0, 1, 0, 9, 9, 9, 8, 9] {
        if state.launcher().active() {
            state.launcher().close();
            state.restart();
        }
        match action {
            9 => state.advance(),
            8 => state.back_page(),
            index => state.activate(index),
        }
        app.prepare_text_layout().unwrap();
        app.render_dirty().unwrap();
        let pixels = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.render().unwrap();
        assert_eq!(
            pixels,
            app.backend.framebuffer().read_pixels().unwrap().bytes(),
            "{:?}",
            state.snapshot().page
        );
    }
    state.restart();
    state.activate(1);
    state.activate(2);
    assert_eq!(state.snapshot().page, Page::Unavailable);
    app.prepare_text_layout().unwrap();
    app.render().unwrap();
}
