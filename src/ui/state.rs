use crate::ecs::{Entity, World};
use crate::input::event::hit_test::hit_test;
use crate::surface::DisplayInfo;
use crate::types::Fixed;
use crate::ui::dirty::Dirty;
use crate::ui::{IgnoreHitTest, InteractionFeedback, Parent, WidgetRoot};

/// Skip hover/press hit_test when PointerCursor hasn't moved since last
/// frame. Without this, idle frames pay a full hit_test walk twice per
/// frame for no result change.
#[derive(Clone, Copy, Default, PartialEq)]
struct PointerSnapshot {
    x: Fixed,
    y: Fixed,
    down: bool,
    raw_captured: bool,
    present: bool,
    hover_capable: bool,
    seq: u32,
    geometry_revision: u64,
}

#[derive(Default)]
struct HoverSnapshot(PointerSnapshot);
#[derive(Default)]
struct PressSnapshot {
    pointer: PointerSnapshot,
    target: Option<Entity>,
}

fn cursor_snapshot(world: &World) -> PointerSnapshot {
    let Some(cursor) = world.resource::<crate::input::event::PointerCursor>() else {
        return PointerSnapshot::default();
    };
    PointerSnapshot {
        x: cursor.x,
        y: cursor.y,
        down: cursor.down,
        raw_captured: crate::input::event::raw_pointer_capture_active(
            world,
            cursor.kind,
            cursor.id,
        ),
        present: cursor.present,
        hover_capable: cursor.hover_capable,
        seq: cursor.event_seq,
        geometry_revision: crate::input::event::hit_test::geometry_revision(world),
    }
}

/// User-set state. `Disabled` propagates to descendants; `Errored` is self-only.
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserState {
    Disabled,
    Errored,
}

impl crate::ecs::Component for UserState {}

/// Driven by `hover_system` / `press_system`; user shouldn't write directly.
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InteractionState {
    Hovered,
    Pressed,
}

impl crate::ecs::Component for InteractionState {}

pub(crate) fn hover_system(world: &mut World) -> Result<(), crate::ecs::CommandError> {
    let snap = cursor_snapshot(world);
    let last = world
        .resource::<HoverSnapshot>()
        .map(|s| s.0)
        .unwrap_or_default();
    if snap == last {
        return Ok(());
    }
    world.insert_resource(HoverSnapshot(snap));
    let new_hover = if snap.down || snap.raw_captured || !snap.present || !snap.hover_capable {
        None
    } else {
        compute_pointer_target(world, snap.x, snap.y)
    };
    swap_markers(
        world,
        new_hover,
        |s| matches!(s, InteractionState::Hovered),
        InteractionState::Hovered,
    );
    Ok(())
}

crate::ecs::system::framework_system!(pub hover_system, InteractionState);

pub(crate) fn press_system(world: &mut World) -> Result<(), crate::ecs::CommandError> {
    let snap = cursor_snapshot(world);
    let last = world
        .resource::<PressSnapshot>()
        .map(|s| s.pointer)
        .unwrap_or_default();
    if snap == last {
        return Ok(());
    }

    // Mid-drag: skip the ~1.4 ms hit_test while the pointer stays
    // inside the deepest Pressed entity's rect.
    if snap.present
        && snap.down
        && !snap.raw_captured
        && last.down
        && !last.raw_captured
        && snap.geometry_revision == last.geometry_revision
    {
        let prev_pressed: Option<Entity> = world
            .resource::<PressSnapshot>()
            .and_then(|snapshot| snapshot.target);
        if let Some(p) = prev_pressed
            && let Some(rect) = world.get::<crate::ui::ComputedRect>(p).map(|r| r.0)
            && snap.x >= rect.x
            && snap.x < rect.x + rect.w
            && snap.y >= rect.y
            && snap.y < rect.y + rect.h
        {
            world.insert_resource(PressSnapshot {
                pointer: snap,
                target: prev_pressed,
            });
            return Ok(());
        }
    }

    let new_pressed = if snap.present && snap.down && !snap.raw_captured {
        compute_pointer_target(world, snap.x, snap.y)
    } else {
        None
    };
    world.insert_resource(PressSnapshot {
        pointer: snap,
        target: new_pressed,
    });
    swap_markers(
        world,
        new_pressed,
        |s| matches!(s, InteractionState::Pressed),
        InteractionState::Pressed,
    );
    Ok(())
}

crate::ecs::system::framework_system!(pub press_system, InteractionState);

pub(crate) fn clear_hidden_interaction_states(world: &mut World) {
    loop {
        let stale = world
            .query::<InteractionState>()
            .iter()
            .find_map(|(entity, _)| {
                crate::ui::branch::is_hidden_in_tree(world, entity).then_some(entity)
            });
        let Some(entity) = stale else {
            break;
        };
        world.remove::<InteractionState>(entity);
    }
}

pub(crate) fn clear_active_interaction_states(world: &mut World) {
    loop {
        let target = world
            .query::<InteractionState>()
            .iter()
            .next()
            .map(|(entity, _)| entity);
        let Some(target) = target else {
            break;
        };
        world.remove::<InteractionState>(target);
        world.insert(target, Dirty);
    }
}

pub(crate) fn clear_subtree_interaction_states(world: &mut World, root: Entity) {
    loop {
        let entity = world
            .query::<InteractionState>()
            .iter()
            .find_map(|(entity, _)| {
                crate::ui::branch::is_in_subtree(world, root, entity).then_some(entity)
            });
        let Some(entity) = entity else {
            break;
        };
        world.remove::<InteractionState>(entity);
        world.insert(entity, Dirty);
    }
    if world
        .resource::<PressSnapshot>()
        .and_then(|snapshot| snapshot.target)
        .is_some_and(|entity| crate::ui::branch::is_in_subtree(world, root, entity))
    {
        world.resource_mut::<PressSnapshot>().unwrap().target = None;
    }
}

fn compute_pointer_target(
    world: &World,
    x: crate::types::Fixed,
    y: crate::types::Fixed,
) -> Option<Entity> {
    let root = world.resource::<WidgetRoot>().copied()?.0;
    let info = world.resource::<DisplayInfo>()?;
    hit_test(world, root, x, y, info.width, info.height)
}

fn on_hit_path(world: &World, target: Option<Entity>, candidate: Entity) -> bool {
    let mut current = target;
    while let Some(entity) = current {
        if entity == candidate {
            return true;
        }
        current = world.get::<Parent>(entity).map(|parent| parent.0);
    }
    false
}

fn swap_markers(
    world: &mut World,
    new_target: Option<Entity>,
    is_state: impl Fn(&InteractionState) -> bool,
    state: InteractionState,
) {
    loop {
        let stale = world
            .query::<InteractionState>()
            .iter()
            .find_map(|(entity, current)| {
                (is_state(current)
                    && (!on_hit_path(world, new_target, entity)
                        || world.get::<InteractionFeedback>(entity).is_none()
                        || world.get::<IgnoreHitTest>(entity).is_some()))
                .then_some(entity)
            });
        let Some(entity) = stale else {
            break;
        };
        world.remove::<InteractionState>(entity);
        world.insert(entity, Dirty);
    }

    let mut current = new_target;
    while let Some(entity) = current {
        let parent = world.get::<Parent>(entity).map(|parent| parent.0);
        if world.get::<InteractionFeedback>(entity).is_some()
            && world.get::<IgnoreHitTest>(entity).is_none()
            && !world.get::<InteractionState>(entity).is_some_and(&is_state)
        {
            world.insert(entity, state);
            world.insert(entity, Dirty);
        }
        current = parent;
    }
}

crate::types::wire_mirror!(UserState = mirui_schema::state::UserState { Disabled, Errored });
crate::types::wire_mirror!(
    InteractionState = mirui_schema::state::InteractionState { Hovered, Pressed }
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swap_marker_inserts_when_target_arrives() {
        let mut world = World::new();
        let e = world.spawn_empty();
        world.insert(e, InteractionFeedback);
        swap_markers(
            &mut world,
            Some(e),
            |s| matches!(s, InteractionState::Hovered),
            InteractionState::Hovered,
        );
        assert!(matches!(
            world.get::<InteractionState>(e),
            Some(InteractionState::Hovered)
        ));
    }

    #[test]
    fn swap_marker_removes_when_target_leaves() {
        let mut world = World::new();
        let e = world.spawn_empty();
        world.insert(e, InteractionState::Hovered);
        swap_markers(
            &mut world,
            None,
            |s| matches!(s, InteractionState::Hovered),
            InteractionState::Hovered,
        );
        assert!(world.get::<InteractionState>(e).is_none());
    }

    #[test]
    fn swap_marker_moves_when_target_changes() {
        let mut world = World::new();
        let a = world.spawn_empty();
        let b = world.spawn_empty();
        world.insert(b, InteractionFeedback);
        world.insert(a, InteractionState::Hovered);
        swap_markers(
            &mut world,
            Some(b),
            |s| matches!(s, InteractionState::Hovered),
            InteractionState::Hovered,
        );
        assert!(world.get::<InteractionState>(a).is_none());
        assert!(matches!(
            world.get::<InteractionState>(b),
            Some(InteractionState::Hovered)
        ));
    }

    #[test]
    fn swap_marker_noop_when_target_unchanged() {
        let mut world = World::new();
        let e = world.spawn_empty();
        world.insert(e, InteractionFeedback);
        world.insert(e, InteractionState::Hovered);
        assert!(world.get::<crate::ui::dirty::Dirty>(e).is_none());
        swap_markers(
            &mut world,
            Some(e),
            |s| matches!(s, InteractionState::Hovered),
            InteractionState::Hovered,
        );
        assert!(world.get::<crate::ui::dirty::Dirty>(e).is_none());
    }
}

#[cfg(all(test, feature = "std"))]
mod hover_press_e2e {
    extern crate std;
    use super::*;
    use crate::input::event::PointerCursor;
    use crate::input::event::contract::Event;
    use crate::input::event::gesture::GestureEvent;
    use crate::input::event::gesture::Tap;
    use crate::types::{Dimension, Fixed};
    use crate::ui::layout::{LayoutStyle, Position};
    use crate::ui::widgets::Text;
    use crate::ui::{Children, HitTarget, InteractionFeedback, Parent, Style, Widget};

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
            assert!(
                crate::input::event::runtime::has_entity_listener::<Tap>(&world, target).unwrap()
            );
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
}
