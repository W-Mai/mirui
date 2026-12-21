extern crate std;
use super::*;
use crate::input::event::PointerCursor;
use crate::input::event::contract::Event;
use crate::input::event::gesture::GestureEvent;
use crate::input::event::gesture::Tap;
use crate::types::{Dimension, Fixed};
use crate::ui::layout::{LayoutStyle, Position};
use crate::ui::widgets::Text;
use crate::ui::{Children, HitTarget, InteractionFeedback, Parent, Style, Widget, WidgetRoot};

#[test]
fn dsl_gesture_handler_marks_widget_without_control_feedback() {
    let mut world = World::new();
    world.insert_resource(crate::ui::IdMap::new());
    let root = crate::ui::builder::WidgetBuilder::new(&mut world).id();

    {
        let mut cx = ::mirui::ui::UiScope::new(&mut world, root);
        crate::ui! {
            View (width: 32, height: 24) on Tap { }
        }
    };

    let target = world.get::<Children>(root).unwrap().0[0];
    assert!(crate::input::event::runtime::has_entity_listener::<Tap>(&world, target).unwrap());
    assert!(world.has::<HitTarget>(target));
    assert!(!world.has::<InteractionFeedback>(target));
}

#[test]
fn row_and_column_gesture_delegates_stay_visually_neutral() {
    let mut world = World::new();
    world.insert_resource(crate::ui::IdMap::new());
    let root = crate::ui::builder::WidgetBuilder::new(&mut world).id();

    {
        let mut cx = ::mirui::ui::UiScope::new(&mut world, root);
        crate::ui! {
            View () {
                Row (width: 32, height: 24) on Tap { }
                Column (width: 32, height: 24) on Tap { }
            }
        }
    };

    let shell = world.get::<Children>(root).unwrap().0[0];
    for &target in &world.get::<Children>(shell).unwrap().0 {
        assert!(crate::input::event::runtime::has_entity_listener::<Tap>(&world, target).unwrap());
        assert!(world.has::<HitTarget>(target));
        assert!(!world.has::<InteractionFeedback>(target));
    }
}

fn make_world_with_button() -> (World, Entity) {
    let mut world = crate::app::App::headless(64, 64).world;
    let root = world.spawn_empty();
    world.insert(root, Widget::default());
    world.insert(
        root,
        Style {
            layout: LayoutStyle {
                width: Dimension::Px(Fixed::from_int(64)),
                height: Dimension::Px(Fixed::from_int(64)),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    world.insert_resource(WidgetRoot(root));
    crate::ui::render_system::try_update_layout(
        &mut world,
        root,
        &crate::types::Viewport::new(64, 64, Fixed::ONE),
    )
    .unwrap();
    (world, root)
}

fn make_world_with_text_child() -> (World, Entity, Entity) {
    let (mut world, root) = make_world_with_button();
    let child = world.spawn_empty();
    world.insert(child, Widget::default());
    world.insert(child, Parent(root));
    world.insert(child, Text::from("Tap me"));
    world.insert(
        child,
        Style {
            layout: LayoutStyle {
                position: Position::Absolute,
                left: Dimension::px(8),
                top: Dimension::px(8),
                width: Dimension::px(40),
                height: Dimension::px(24),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    world.insert(root, Children(alloc::vec![child]));
    crate::ui::render_system::try_update_layout(
        &mut world,
        root,
        &crate::types::Viewport::new(64, 64, Fixed::ONE),
    )
    .unwrap();
    (world, root, child)
}

fn refresh_hit_geometry(world: &mut World, root: Entity) {
    crate::ui::render_system::try_update_layout(
        world,
        root,
        &crate::types::Viewport::new(64, 64, Fixed::ONE),
    )
    .unwrap();
}

#[derive(Default)]
struct TapCounts {
    parent: u8,
    child: u8,
}

#[crate::event]
fn parent_tap(counts: res!(mut TapCounts)) -> bool {
    counts.parent += 1;
    true
}

#[crate::event]
fn child_tap(counts: res!(mut TapCounts)) -> bool {
    counts.child += 1;
    true
}

#[test]
fn tap_on_text_reaches_its_own_handler_or_bubbles_to_parent() {
    let (mut world, root, child) = make_world_with_text_child();
    world.insert_resource(TapCounts::default());
    crate::input::event::binding::install_entity_event(
        &mut world,
        root,
        Tap::EVENT,
        parent_tap::callback::<Tap, crate::input::event::callback::NodeContext>(),
    );
    world.insert(root, HitTarget);
    refresh_hit_geometry(&mut world, root);
    let probe = Fixed::from_int(16);
    let target = crate::input::event::hit_test::hit_test(&world, root, probe, probe, 64, 64)
        .expect("text target");
    assert_eq!(target, root);
    let tap = GestureEvent::Tap {
        x: probe,
        y: probe,
        target,
    };
    crate::ui::delivery::dispatch_gesture(&mut world, &tap, 0).unwrap();
    assert_eq!(world.resource::<TapCounts>().unwrap().parent, 1);

    crate::input::event::binding::install_entity_event(
        &mut world,
        child,
        Tap::EVENT,
        child_tap::callback::<Tap, crate::input::event::callback::NodeContext>(),
    );
    world.insert(child, HitTarget);
    refresh_hit_geometry(&mut world, root);
    let target = crate::input::event::hit_test::hit_test(&world, root, probe, probe, 64, 64)
        .expect("interactive text target");
    assert_eq!(target, child);
    crate::ui::delivery::dispatch_gesture(
        &mut world,
        &GestureEvent::Tap {
            x: probe,
            y: probe,
            target,
        },
        0,
    )
    .unwrap();
    let counts = world.resource::<TapCounts>().unwrap();
    assert_eq!(counts.child, 1);
    assert_eq!(counts.parent, 1);
}

#[test]
fn interaction_state_only_marks_feedback_targets_on_bubble_path() {
    let (mut world, root, child) = make_world_with_text_child();
    world.insert(child, HitTarget);
    world.insert(child, InteractionFeedback);
    refresh_hit_geometry(&mut world, root);
    let probe = Fixed::from_int(16);
    assert_eq!(
        crate::input::event::hit_test::hit_test(&world, root, probe, probe, 64, 64),
        Some(child)
    );
    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: probe,
        y: probe,
        down: false,
        event_seq: 1,
    });
    hover_system(&mut world).unwrap();
    assert_eq!(
        world.get::<InteractionState>(child),
        Some(&InteractionState::Hovered)
    );
    assert!(world.get::<InteractionState>(root).is_none());

    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: Fixed::from_int(56),
        y: Fixed::from_int(56),
        down: false,
        event_seq: 1,
    });
    hover_system(&mut world).unwrap();
    assert!(world.get::<InteractionState>(child).is_none());
    assert!(world.get::<InteractionState>(root).is_none());
}

#[test]
fn stationary_pointer_rechecks_after_geometry_changes() {
    let (mut world, root, child) = make_world_with_text_child();
    world.insert(child, HitTarget);
    world.insert(child, InteractionFeedback);
    refresh_hit_geometry(&mut world, root);
    let probe = Fixed::from_int(16);
    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: probe,
        y: probe,
        down: false,
        event_seq: 1,
    });

    hover_system(&mut world).unwrap();
    assert_eq!(
        world.get::<InteractionState>(child),
        Some(&InteractionState::Hovered)
    );

    crate::input::event::hit_test::invalidate_hit_test_geometry(&mut world);
    hover_system(&mut world).unwrap();
    assert!(world.get::<InteractionState>(child).is_none());

    refresh_hit_geometry(&mut world, root);
    hover_system(&mut world).unwrap();
    assert_eq!(
        world.get::<InteractionState>(child),
        Some(&InteractionState::Hovered)
    );
}

#[test]
fn layout_without_pointer_input_does_not_create_hover() {
    let (mut world, root) = make_world_with_button();
    world.insert(root, HitTarget);
    world.insert(root, InteractionFeedback);
    refresh_hit_geometry(&mut world, root);

    hover_system(&mut world).unwrap();
    assert!(world.get::<InteractionState>(root).is_none());
}

#[test]
fn ignored_parent_does_not_receive_child_interaction_state() {
    let (mut world, root, child) = make_world_with_text_child();
    world.insert(root, IgnoreHitTest);
    world.insert(root, HitTarget);
    world.insert(root, InteractionFeedback);
    world.insert(child, HitTarget);
    world.insert(child, InteractionFeedback);
    refresh_hit_geometry(&mut world, root);
    let probe = Fixed::from_int(16);
    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: probe,
        y: probe,
        down: false,
        event_seq: 1,
    });
    hover_system(&mut world).unwrap();
    assert_eq!(
        world.get::<InteractionState>(child),
        Some(&InteractionState::Hovered)
    );
    assert!(world.get::<InteractionState>(root).is_none());

    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: probe,
        y: probe,
        down: true,
        event_seq: 2,
    });
    press_system(&mut world).unwrap();
    assert_eq!(
        world.get::<InteractionState>(child),
        Some(&InteractionState::Pressed)
    );
    assert!(world.get::<InteractionState>(root).is_none());
}

#[test]
fn marked_ancestor_shares_child_pressed_state() {
    let (mut world, root, child) = make_world_with_text_child();
    world.insert(root, HitTarget);
    world.insert(root, InteractionFeedback);
    world.insert(child, HitTarget);
    world.insert(child, InteractionFeedback);
    refresh_hit_geometry(&mut world, root);
    let probe = Fixed::from_int(16);
    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: probe,
        y: probe,
        down: true,
        event_seq: 1,
    });
    press_system(&mut world).unwrap();
    assert_eq!(
        world.get::<InteractionState>(child),
        Some(&InteractionState::Pressed)
    );
    assert_eq!(
        world.get::<InteractionState>(root),
        Some(&InteractionState::Pressed)
    );

    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: probe,
        y: probe,
        down: false,
        event_seq: 2,
    });
    press_system(&mut world).unwrap();
    assert!(world.get::<InteractionState>(child).is_none());
    assert!(world.get::<InteractionState>(root).is_none());
}

#[test]
fn hover_system_marks_pointer_target_when_not_down() {
    let (mut world, root) = make_world_with_button();
    world.insert(root, HitTarget);
    world.insert(root, InteractionFeedback);
    refresh_hit_geometry(&mut world, root);
    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: Fixed::from_int(32),
        y: Fixed::from_int(32),
        down: false,
        event_seq: 1,
    });
    hover_system(&mut world).unwrap();
    assert!(matches!(
        world.get::<InteractionState>(root),
        Some(InteractionState::Hovered)
    ));
}

#[test]
fn boundary_and_touch_input_do_not_leave_a_stale_hover_marker() {
    use crate::surface::{InputEvent, PointerKind};
    let (mut world, root) = make_world_with_button();
    world.insert(root, HitTarget);
    world.insert(root, InteractionFeedback);
    refresh_hit_geometry(&mut world, root);
    let mouse = PointerKind::Mouse;
    for (event, hovered) in [
        (
            InputEvent::PointerMove {
                kind: mouse,
                id: 0,
                x: 32.into(),
                y: 32.into(),
            },
            true,
        ),
        (InputEvent::PointerLeave { kind: mouse, id: 0 }, false),
        (InputEvent::PointerEnter { kind: mouse, id: 0 }, false),
        (
            InputEvent::PointerMove {
                kind: mouse,
                id: 0,
                x: 32.into(),
                y: 32.into(),
            },
            true,
        ),
        (
            InputEvent::PointerDown {
                kind: PointerKind::Touch,
                id: 1,
                button: crate::surface::PointerButton::Primary,
                x: 32.into(),
                y: 32.into(),
            },
            false,
        ),
        (
            InputEvent::PointerUp {
                kind: PointerKind::Touch,
                id: 1,
                button: crate::surface::PointerButton::Primary,
                x: 32.into(),
                y: 32.into(),
            },
            false,
        ),
    ] {
        crate::input::event::dispatch_input(&mut world, Some(root), &event, 0, 64, 64);
        hover_system(&mut world).unwrap();
        assert_eq!(
            world.get::<InteractionState>(root) == Some(&InteractionState::Hovered),
            hovered
        );
    }
}

#[test]
fn hover_system_clears_when_down() {
    let (mut world, root) = make_world_with_button();
    world.insert(root, HitTarget);
    world.insert(root, InteractionFeedback);
    refresh_hit_geometry(&mut world, root);
    world.insert(root, InteractionState::Hovered);
    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: Fixed::from_int(32),
        y: Fixed::from_int(32),
        down: true,
        event_seq: 1,
    });
    hover_system(&mut world).unwrap();
    assert!(world.get::<InteractionState>(root).is_none());
}

#[test]
fn press_system_marks_when_down() {
    let (mut world, root) = make_world_with_button();
    world.insert(root, HitTarget);
    world.insert(root, InteractionFeedback);
    refresh_hit_geometry(&mut world, root);
    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: Fixed::from_int(32),
        y: Fixed::from_int(32),
        down: true,
        event_seq: 1,
    });
    press_system(&mut world).unwrap();
    assert!(matches!(
        world.get::<InteractionState>(root),
        Some(InteractionState::Pressed)
    ));
}
