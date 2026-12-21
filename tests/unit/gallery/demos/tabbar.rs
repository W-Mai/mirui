use super::*;
use crate::core::reactive::flush_signal_dirty;
use crate::input::event::gesture::GestureEvent;
use crate::ui::ComputedRect;
use crate::ui::UiScope;
use crate::ui::{Children, IdMap};

#[test]
fn compositions_register_ids_without_replacing_the_application_map() {
    type Composition = fn(&mut UiScope<'_>);
    let demos: [(Composition, &str); 3] = [
        (
            |cx| crate::gallery::demos::widgets::build_widgets()(cx),
            "widgets_list",
        ),
        (
            |cx| crate::gallery::demos::widgets_compact::build_widgets()(cx),
            "compact_widgets_list",
        ),
        (|cx| build_widgets()(cx), "tabbar_demo_tabs"),
    ];
    for (compose, id) in demos {
        let mut app = App::headless(480, 320);
        let root = app.spawn_root().id();
        let sentinel = app.world.spawn_empty();
        app.world
            .resource_mut::<IdMap>()
            .unwrap()
            .insert("existing_composition_id", sentinel);
        app.compose(root, compose);
        assert_eq!(
            app.world.find_by_id("existing_composition_id"),
            Some(sentinel)
        );
        assert!(
            app.world
                .find_by_id(id)
                .is_some_and(|entity| app.world.is_alive(entity))
        );
        assert!(
            app.world
                .get::<Children>(root)
                .is_some_and(|children| !children.0.is_empty())
        );
    }
}

#[test]
fn build_widgets_smoke() {
    let mut app = App::headless(480, 320);
    let parent = app.spawn_root().layout(LayoutStyle::default()).id();
    app.compose(parent, build_widgets());
    let world = &mut app.world;
    assert!(
        world
            .get::<Children>(parent)
            .is_some_and(|c| !c.0.is_empty()),
    );
    let tabs = world.find_by_id("tabbar_demo_tabs").unwrap();
    assert!(
        crate::input::event::runtime::has_entity_listener::<
            crate::ui::widgets::tabbar::SelectionChanged,
        >(world, tabs)
        .unwrap()
    );
    world.insert(
        tabs,
        ComputedRect(Rect {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            w: Fixed::from_int(300),
            h: Fixed::from_int(40),
        }),
    );
    {
        crate::__macro_support::dispatch_entity_gesture(
            world,
            &GestureEvent::Tap {
                x: Fixed::from_int(150),
                y: Fixed::ZERO,
                target: tabs,
            },
            100,
        )
        .unwrap();
        crate::__macro_support::flush_entity_events(world).unwrap();
    };
    flush_signal_dirty(world);
    let status = world.find_by_id("tabbar_selection_status").unwrap();
    let status_text = world.get::<Text>(status).unwrap().resolve(world.resource());
    assert!(
        status_text.contains("Tab 2 · from 1 · 1 change"),
        "{status_text}"
    );
}
