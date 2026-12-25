use super::*;
use crate::app::App;
use crate::input::event::callback::NodeContext;
use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
use crate::input::event::runtime;
use crate::types::{Color, Dimension, Fixed};
use crate::ui::HitTarget;
use crate::ui::builder::WidgetBuilder;
use crate::ui::layout::{LayoutStyle, Position};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LogEntry {
    Enter(Entity, Entity, u32, u64, Fixed, Fixed),
    Over(Entity, Entity, Fixed, Fixed),
    Leave(Entity, Entity),
    Drop(Entity, Entity, u32, u64, Fixed, Fixed),
}

#[derive(Default)]
struct DropLog {
    entries: [Option<LogEntry>; 32],
    len: usize,
}

impl DropLog {
    fn push(&mut self, entry: LogEntry) {
        if self.len < self.entries.len() {
            self.entries[self.len] = Some(entry);
            self.len += 1;
        }
    }

    fn slice(&self) -> alloc::vec::Vec<LogEntry> {
        self.entries[..self.len].iter().flatten().copied().collect()
    }

    fn clear(&mut self) {
        self.len = 0;
    }
}

#[crate::event]
fn on_enter(event: event!(DragEnter), target: entity!(), log: res!(mut DropLog)) {
    log.push(LogEntry::Enter(
        target,
        event.source,
        event.group,
        event.payload,
        event.local_x,
        event.local_y,
    ));
}

#[crate::event]
fn on_over(event: event!(DragOver), target: entity!(), log: res!(mut DropLog)) {
    log.push(LogEntry::Over(
        target,
        event.source,
        event.local_x,
        event.local_y,
    ));
}

#[crate::event]
fn on_leave(event: event!(DragLeave), target: entity!(), log: res!(mut DropLog)) {
    log.push(LogEntry::Leave(target, event.source));
}

#[crate::event]
fn on_drop(event: event!(Dropped), target: entity!(), log: res!(mut DropLog)) {
    log.push(LogEntry::Drop(
        target,
        event.source,
        event.group,
        event.payload,
        event.local_x,
        event.local_y,
    ));
}

fn spawn_box(world: &mut World, parent: Entity, x: i32, y: i32, w: i32, h: i32) -> Entity {
    let entity = WidgetBuilder::new(world)
        .bg_color(Color::rgb(80, 80, 80))
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(x)),
            top: Dimension::Px(Fixed::from_int(y)),
            width: Dimension::Px(Fixed::from_int(w)),
            height: Dimension::Px(Fixed::from_int(h)),
            ..Default::default()
        })
        .id();
    WidgetBuilder::from_entity(world, parent).child(entity);
    entity
}

fn bind_drop_listeners(world: &mut World, target: Entity) {
    runtime::install_entity(
        world,
        target,
        DragEnter::EVENT,
        on_enter::callback::<NodeContext>(),
    )
    .unwrap();
    runtime::install_entity(
        world,
        target,
        DragOver::EVENT,
        on_over::callback::<NodeContext>(),
    )
    .unwrap();
    runtime::install_entity(
        world,
        target,
        DragLeave::EVENT,
        on_leave::callback::<NodeContext>(),
    )
    .unwrap();
    runtime::install_entity(
        world,
        target,
        Dropped::EVENT,
        on_drop::callback::<NodeContext>(),
    )
    .unwrap();
}

fn pointer_down(
    app: &mut App<crate::surface::framebuf::FramebufSurface<crate::app::HeadlessFlush>>,
    x: i32,
    y: i32,
) {
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(x),
        y: Fixed::from_int(y),
    });
}

fn pointer_move(
    app: &mut App<crate::surface::framebuf::FramebufSurface<crate::app::HeadlessFlush>>,
    x: i32,
    y: i32,
) {
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(x),
        y: Fixed::from_int(y),
    });
}

fn pointer_up(
    app: &mut App<crate::surface::framebuf::FramebufSurface<crate::app::HeadlessFlush>>,
    x: i32,
    y: i32,
) {
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(x),
        y: Fixed::from_int(y),
    });
}

#[test]
fn drag_enter_over_leave_drop_and_group_filtering_without_manual_hit_target() {
    let mut app = App::headless(240, 120);
    app.world.insert_resource(DropLog::default());
    let root = app.spawn_root().id();

    // No manual HitTarget on `src` — Draggable participates in hit-testing automatically.
    let src = spawn_box(&mut app.world, root, 10, 10, 40, 40);
    app.world.insert(src, Draggable::new(1).with_payload(42));
    app.world.insert(src, DropTarget::new(1)); // Must never drop onto itself!
    bind_drop_listeners(&mut app.world, src);

    let slot_a = spawn_box(&mut app.world, root, 70, 10, 50, 50);
    app.world.insert(slot_a, DropTarget::new(1));
    bind_drop_listeners(&mut app.world, slot_a);

    let wrong_group = spawn_box(&mut app.world, root, 130, 10, 50, 50);
    app.world.insert(wrong_group, DropTarget::new(2));
    bind_drop_listeners(&mut app.world, wrong_group);

    let slot_b = spawn_box(&mut app.world, root, 190, 10, 40, 50);
    app.world.insert(slot_b, DropTarget::any());
    // Child HitTarget inside slot_b must not occlude parent DropTarget slot_b.
    let child_icon = spawn_box(&mut app.world, slot_b, 5, 5, 30, 30);
    app.world.insert(child_icon, HitTarget);
    bind_drop_listeners(&mut app.world, slot_b);

    app.step();

    // Press inside src and drag beyond threshold (still inside src: self ignored).
    pointer_down(&mut app, 20, 20);
    pointer_move(&mut app, 35, 20);
    let active = app
        .world
        .resource::<DragDropState>()
        .unwrap()
        .active()
        .expect("drag session active");
    assert_eq!(active.source, src);
    assert_eq!(active.group, 1);
    assert_eq!(active.payload, 42);
    assert_eq!(active.hovered_target, None);
    assert_eq!(
        app.world
            .resource::<DragDropSignal>()
            .unwrap()
            .get_untracked(),
        Some(active)
    );

    // Move onto slot_a at (90, 30) -> local (20, 20), DragEnter + DragOver.
    pointer_move(&mut app, 90, 30);
    assert_eq!(
        app.world
            .resource::<DragDropState>()
            .unwrap()
            .active()
            .unwrap()
            .hovered_target,
        Some(slot_a)
    );

    // Move onto wrong_group -> DragLeave(slot_a), no Enter on wrong_group.
    pointer_move(&mut app, 150, 30);
    assert_eq!(
        app.world
            .resource::<DragDropState>()
            .unwrap()
            .active()
            .unwrap()
            .hovered_target,
        None
    );

    // Move onto child_icon inside slot_b (DropTarget::any) at (205, 25) -> local (15, 15).
    pointer_move(&mut app, 205, 25);
    assert_eq!(
        app.world
            .resource::<DragDropState>()
            .unwrap()
            .active()
            .unwrap()
            .hovered_target,
        Some(slot_b)
    );

    // Release over slot_b -> Dropped(slot_b) and DragDropState + DragDropSignal cleared.
    pointer_up(&mut app, 205, 25);
    assert!(!app.world.resource::<DragDropState>().unwrap().is_dragging());
    assert_eq!(
        app.world
            .resource::<DragDropSignal>()
            .unwrap()
            .get_untracked(),
        None
    );

    assert_eq!(
        app.world.resource::<DropLog>().unwrap().slice(),
        alloc::vec![
            LogEntry::Enter(slot_a, src, 1, 42, Fixed::from_int(20), Fixed::from_int(20)),
            LogEntry::Over(slot_a, src, Fixed::from_int(20), Fixed::from_int(20)),
            LogEntry::Leave(slot_a, src),
            LogEntry::Enter(slot_b, src, 1, 42, Fixed::from_int(15), Fixed::from_int(15)),
            LogEntry::Over(slot_b, src, Fixed::from_int(15), Fixed::from_int(15)),
            LogEntry::Drop(slot_b, src, 1, 42, Fixed::from_int(15), Fixed::from_int(15)),
        ]
    );
}

#[test]
fn drag_cancel_emits_leave_without_drop() {
    let mut app = App::headless(160, 80);
    app.world.insert_resource(DropLog::default());
    let root = app.spawn_root().id();

    let src = spawn_box(&mut app.world, root, 10, 10, 40, 40);
    app.world.insert(src, Draggable::new(3).with_payload(99));

    let slot = spawn_box(&mut app.world, root, 80, 10, 50, 50);
    app.world.insert(slot, DropTarget::new(3));
    bind_drop_listeners(&mut app.world, slot);
    app.step();

    pointer_down(&mut app, 20, 20);
    pointer_move(&mut app, 95, 25);
    app.send_input(InputEvent::PointerCancel {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(95),
        y: Fixed::from_int(25),
    });

    assert!(!app.world.resource::<DragDropState>().unwrap().is_dragging());
    assert_eq!(
        app.world
            .resource::<DragDropSignal>()
            .unwrap()
            .get_untracked(),
        None
    );
    assert_eq!(
        app.world.resource::<DropLog>().unwrap().slice(),
        alloc::vec![
            LogEntry::Enter(slot, src, 3, 99, Fixed::from_int(15), Fixed::from_int(15)),
            LogEntry::Over(slot, src, Fixed::from_int(15), Fixed::from_int(15)),
            LogEntry::Leave(slot, src),
        ]
    );
}

#[test]
fn top_layer_modal_scrim_occludes_only_when_interactive_and_enabled() {
    let mut app = App::headless(160, 80);
    app.world.insert_resource(DropLog::default());
    let main = app.spawn_root().id();

    let src = spawn_box(&mut app.world, main, 10, 10, 40, 40);
    app.world.insert(src, Draggable::new(1));

    let slot = spawn_box(&mut app.world, main, 80, 10, 50, 50);
    app.world.insert(slot, DropTarget::new(1));
    bind_drop_listeners(&mut app.world, slot);

    // Interactive modal scrim on Top layer covers `slot` at x=75..150, leaving `src` uncovered.
    let top = app.spawn_top_layer().id();
    let scrim = spawn_box(&mut app.world, top, 75, 0, 75, 80);
    app.world.insert(scrim, HitTarget);
    app.step();

    pointer_down(&mut app, 20, 20);
    pointer_move(&mut app, 95, 25);
    pointer_up(&mut app, 95, 25);
    assert!(
        app.world.resource::<DropLog>().unwrap().slice().is_empty(),
        "live interactive scrim must occlude DropTarget underneath"
    );

    // Ignoring hit-test on the scrim must stop it from occluding `slot`.
    app.world.insert(scrim, crate::ui::IgnoreHitTest);
    pointer_down(&mut app, 20, 20);
    pointer_move(&mut app, 95, 25);
    pointer_up(&mut app, 95, 25);
    assert!(
        app.world
            .resource::<DropLog>()
            .unwrap()
            .slice()
            .iter()
            .any(|entry| matches!(entry, LogEntry::Drop(target, ..) if *target == slot)),
        "IgnoreHitTest overlay must not occlude DropTarget"
    );

    // Disabling the scrim (even with HitTarget restored) must also not occlude `slot`.
    app.world.resource_mut::<DropLog>().unwrap().clear();
    app.world.remove::<crate::ui::IgnoreHitTest>(scrim);
    app.world.insert(scrim, crate::ui::UserState::Disabled);
    app.step();
    pointer_down(&mut app, 20, 20);
    pointer_move(&mut app, 95, 25);
    pointer_up(&mut app, 95, 25);
    assert!(
        app.world
            .resource::<DropLog>()
            .unwrap()
            .slice()
            .iter()
            .any(|entry| matches!(entry, LogEntry::Drop(target, ..) if *target == slot)),
        "Disabled overlay must not occlude DropTarget"
    );
}

#[test]
fn hidden_disabled_or_despawned_source_cancels_drag_without_drop_or_leak() {
    #[derive(Clone, Copy)]
    enum Invalidate {
        Hide,
        Disable,
        Block,
        Despawn,
    }

    for mode in [
        Invalidate::Hide,
        Invalidate::Disable,
        Invalidate::Block,
        Invalidate::Despawn,
    ] {
        for trigger_move_first in [false, true] {
            let mut app = App::headless(160, 80);
            app.world.insert_resource(DropLog::default());
            let root = app.spawn_root().id();

            let src = spawn_box(&mut app.world, root, 10, 10, 40, 40);
            app.world.insert(src, Draggable::new(5).with_payload(77));

            let slot = spawn_box(&mut app.world, root, 80, 10, 50, 50);
            app.world.insert(slot, DropTarget::new(5));
            bind_drop_listeners(&mut app.world, slot);
            app.step();

            pointer_down(&mut app, 20, 20);
            pointer_move(&mut app, 95, 25);
            assert!(app.world.resource::<DragDropState>().unwrap().is_dragging());
            assert!(
                app.world
                    .resource::<DragDropSignal>()
                    .unwrap()
                    .get_untracked()
                    .is_some()
            );

            match mode {
                Invalidate::Hide => {
                    app.world.insert(src, crate::ui::Hidden);
                }
                Invalidate::Disable => {
                    app.world.insert(src, crate::ui::UserState::Disabled);
                }
                Invalidate::Block => {
                    app.world.insert(src, super::super::InputBlocked);
                }
                Invalidate::Despawn => {
                    crate::ui::despawn_subtree(&mut app.world, src);
                }
            }

            if trigger_move_first {
                pointer_move(&mut app, 100, 25);
            }
            pointer_up(&mut app, 100, 25);

            assert!(
                !app.world.resource::<DragDropState>().unwrap().is_dragging(),
                "DragDropState must not leak when source is invalidated"
            );
            assert_eq!(
                app.world
                    .resource::<DragDropSignal>()
                    .unwrap()
                    .get_untracked(),
                None,
                "DragDropSignal must clear when source is invalidated"
            );
            let entries = app.world.resource::<DropLog>().unwrap().slice();
            assert!(
                entries
                    .iter()
                    .any(|entry| matches!(entry, LogEntry::Leave(t, s) if *t == slot && *s == src)),
                "hovered DropTarget must receive DragLeave"
            );
            assert!(
                !entries
                    .iter()
                    .any(|entry| matches!(entry, LogEntry::Drop(..))),
                "Dropped must never fire after source becomes hidden/disabled/blocked/despawned"
            );
        }
    }
}

#[test]
fn drop_target_only_tree_builds_hit_test_geometry() {
    let mut app = App::headless(160, 80);
    let root = app.spawn_root().id();
    let slot = spawn_box(&mut app.world, root, 40, 20, 50, 30);
    app.world.insert(slot, DropTarget::new(9));
    app.step();

    let dummy_source = app.world.spawn_empty();
    assert_eq!(
        hit_test::hit_test_drop_target(
            &app.world,
            Fixed::from_int(55),
            Fixed::from_int(30),
            9,
            dummy_source,
        ),
        Some(slot)
    );
}

#[test]
fn disabled_child_handle_does_not_start_or_flash_drag_events() {
    let mut app = App::headless(160, 80);
    app.world.insert_resource(DropLog::default());
    let root = app.spawn_root().id();

    let src = spawn_box(&mut app.world, root, 10, 10, 40, 40);
    app.world.insert(src, Draggable::new(4).with_payload(11));
    let handle = spawn_box(&mut app.world, src, 0, 0, 40, 40);
    app.world.insert(handle, HitTarget);
    app.world.insert(handle, crate::ui::UserState::Disabled);

    let slot = spawn_box(&mut app.world, root, 10, 10, 80, 60);
    app.world.insert(slot, DropTarget::new(4));
    bind_drop_listeners(&mut app.world, slot);
    app.step();

    // Even if DragStart is dispatched directly for the disabled child handle,
    // DragDrop must refuse to start or flash DragEnter/DragOver/DragLeave.
    observe_gesture(
        &mut app.world,
        &GestureEvent::DragStart {
            x: Fixed::from_int(20),
            y: Fixed::from_int(20),
            target: handle,
        },
    );
    crate::ui::delivery::flush(&mut app.world).unwrap();

    assert!(!app.world.resource::<DragDropState>().unwrap().is_dragging());
    assert_eq!(
        app.world
            .resource::<DragDropSignal>()
            .unwrap()
            .get_untracked(),
        None
    );
    assert!(
        app.world.resource::<DropLog>().unwrap().slice().is_empty(),
        "disabled child drag handle must not emit DragEnter/DragOver/DragLeave"
    );
}

#[test]
fn drag_drop_signal_session_queries_skip_same_target_pointer_moves() {
    use alloc::rc::Rc;
    use core::cell::Cell;

    let mut app = App::headless(200, 100);
    let root = app.spawn_root().id();
    let src = spawn_box(&mut app.world, root, 10, 10, 40, 40);
    crate::ui::view::insert_component(&mut app.world, src, Draggable::new(1).with_payload(7));
    let slot = spawn_box(&mut app.world, root, 80, 10, 80, 60);
    crate::ui::view::insert_component(&mut app.world, slot, DropTarget::new(1));
    app.step();

    let signal = app.world.resource::<DragDropSignal>().unwrap().clone();
    let session_evals = Rc::new(Cell::new(0u32));
    let pos_evals = Rc::new(Cell::new(0u32));

    let session_effect = {
        let signal = signal.clone();
        let evals = session_evals.clone();
        let _owner = crate::core::reactive::OwnerGuard::enter(&mut app.world);
        crate::core::reactive::Effect::new(move || {
            let _ = signal.is_dragging();
            let _ = signal.is_hovering(slot);
            let _ = signal.hovered_target();
            evals.set(evals.get() + 1);
        })
    };
    let pos_effect = {
        let signal = signal.clone();
        let evals = pos_evals.clone();
        let _owner = crate::core::reactive::OwnerGuard::enter(&mut app.world);
        crate::core::reactive::Effect::new(move || {
            let _ = signal.get();
            evals.set(evals.get() + 1);
        })
    };

    // Start drag and enter `slot`.
    pointer_down(&mut app, 20, 20);
    pointer_move(&mut app, 90, 25);
    assert_eq!(signal.hovered_target(), Some(slot));
    assert!(signal.is_hovering(slot));
    let before_session = session_evals.get();
    let before_pos = pos_evals.get();

    // Pointer moves within `slot` must re-run `get()` (position) with 0 heap allocs
    // and run session/hover subscribers ZERO extra times.
    #[cfg(feature = "std")]
    let allocs = crate::test_support::tracked_allocations(|| {
        pointer_move(&mut app, 100, 30);
        pointer_move(&mut app, 115, 35);
        pointer_move(&mut app, 130, 40);
    });
    #[cfg(not(feature = "std"))]
    {
        pointer_move(&mut app, 100, 30);
        pointer_move(&mut app, 115, 35);
        pointer_move(&mut app, 130, 40);
    }

    #[cfg(feature = "std")]
    assert_eq!(allocs, 0);
    assert_eq!(
        session_evals.get(),
        before_session,
        "is_dragging/is_hovering/hovered_target must not re-evaluate on moves within the same target"
    );
    assert_eq!(
        pos_evals.get(),
        before_pos + 3,
        "get() must track every pointer move"
    );

    // Dropping ends the session and triggers one session update.
    pointer_up(&mut app, 130, 40);
    assert_eq!(session_evals.get(), before_session + 1);
    assert!(!signal.is_dragging());
    assert_eq!(signal.hovered_target(), None);
    drop((session_effect, pos_effect));
}

/// Separate module intentionally WITHOUT `use crate::prelude::*` and WITHOUT
/// importing `DropSelectors`, proving `ui! { ... on Dropped(...) }` compiles
/// cleanly out of the box alongside reactive `DragDropSignal` bindings.
mod ui_macro_without_prelude {
    use crate::app::App;
    use crate::input::event::drag_drop::{DragDropSignal, Draggable, DropTarget, Dropped};
    use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
    use crate::types::{Color, Dimension, Fixed};
    use crate::ui::Style;
    use crate::ui::layout::Position;

    #[derive(Default)]
    struct RecordedDrop {
        count: u32,
        group: u32,
        payload: u64,
        local_x: Fixed,
        local_y: Fixed,
    }

    #[crate::event]
    fn handle_dropped(event: event!(Dropped), out: res!(mut RecordedDrop)) {
        out.count += 1;
        out.group = event.group;
        out.payload = event.payload;
        out.local_x = event.local_x;
        out.local_y = event.local_y;
    }

    #[crate::compose]
    fn drag_drop_board() {
        let drag = res!(DragDropSignal).with(|signal| signal.clone());
        let ghost_x = drag.clone();
        let ghost_y = drag.clone();
        let slot_bg = drag.clone();
        crate::ui! {
            View (width: 200, height: 100) {
                View (position: Position::Absolute, left: 10, top: 10, width: 40, height: 40)
                    [Draggable::new(1).with_payload(42)]
                View (
                    id: "drop_zone",
                    position: Position::Absolute,
                    left: 80,
                    top: 20,
                    width: 60,
                    height: 50,
                    bg_color: ${
                        if slot_bg.is_dragging_group(1) {
                            Color::rgb(0, 200, 120)
                        } else {
                            Color::rgb(60, 60, 60)
                        }
                    },
                )
                    [DropTarget::new(1)]
                    on Dropped(handle_dropped::callback())
                View (
                    id: "ghost",
                    position: Position::Absolute,
                    left: ${ Dimension::Px(ghost_x.get().map_or(Fixed::ZERO, |active| active.x)) },
                    top: ${ Dimension::Px(ghost_y.get().map_or(Fixed::ZERO, |active| active.y)) },
                    width: 24,
                    height: 24,
                ) [crate::ui::IgnoreHitTest]
            }
        };
    }

    #[test]
    fn ui_macro_dropped_local_coords_reactive_ghost_and_zero_alloc_move() {
        let mut app = App::headless(200, 100);
        #[cfg(not(feature = "std"))]
        super::install(&mut app.world);
        app.add_resource(RecordedDrop::default());
        let root = app.spawn_root().id();
        app.compose(root, drag_drop_board());
        let drop_zone = app.find_by_id("drop_zone").unwrap();
        let ghost = app.find_by_id("ghost").unwrap();

        app.step();
        app.step();

        let idle_bg = app.world.get::<Style>(drop_zone).unwrap().bg_color;
        assert_eq!(idle_bg, Some(Color::rgb(60, 60, 60).into()));

        // Start drag on source (10..50, 10..50) and move over drop_zone (80..140, 20..70).
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: Fixed::from_int(20),
            y: Fixed::from_int(20),
        });
        app.send_input(InputEvent::PointerMove {
            kind: PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(95),
            y: Fixed::from_int(35),
        });

        // Reactive DragDropSignal highlighted drop_zone and moved ghost to (95, 35).
        assert_eq!(
            app.world.get::<Style>(drop_zone).unwrap().bg_color,
            Some(Color::rgb(0, 200, 120).into())
        );
        let ghost_layout = app.world.get::<Style>(ghost).unwrap().layout;
        assert_eq!(ghost_layout.left, Dimension::Px(Fixed::from_int(95)));
        assert_eq!(ghost_layout.top, Dimension::Px(Fixed::from_int(35)));

        // Steady-state drag move + reactive signal + ghost update must allocate 0 bytes.
        #[cfg(feature = "std")]
        {
            let allocs = crate::test_support::tracked_allocations(|| {
                app.send_input(InputEvent::PointerMove {
                    kind: PointerKind::Mouse,
                    id: 0,
                    x: Fixed::from_int(105),
                    y: Fixed::from_int(42),
                });
                app.send_input(InputEvent::PointerMove {
                    kind: PointerKind::Mouse,
                    id: 0,
                    x: Fixed::from_int(112),
                    y: Fixed::from_int(48),
                });
            });
            assert_eq!(
                allocs, 0,
                "steady-state drag move with reactive DragDropSignal ghost must not allocate"
            );
        }

        // Release at (112, 48) inside drop_zone (origin 80, 20) -> local (32, 28).
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: Fixed::from_int(112),
            y: Fixed::from_int(48),
        });

        let recorded = app.world.resource::<RecordedDrop>().unwrap();
        assert_eq!(recorded.count, 1);
        assert_eq!(recorded.group, 1);
        assert_eq!(recorded.payload, 42);
        assert_eq!(recorded.local_x, Fixed::from_int(32));
        assert_eq!(recorded.local_y, Fixed::from_int(28));

        // After drop ends, highlight reverts and ghost returns to (0, 0).
        assert_eq!(
            app.world.get::<Style>(drop_zone).unwrap().bg_color,
            Some(Color::rgb(60, 60, 60).into())
        );
        assert_eq!(
            app.world.get::<Style>(ghost).unwrap().layout.left,
            Dimension::Px(Fixed::ZERO)
        );
    }
}

#[test]
fn drag_drop_runtime_installs_on_demand_and_preserves_existing_signal() {
    let mut world = World::new();
    let node = world.spawn_empty();

    // Without DragDropRuntime, dispatch entry points are clean no-ops.
    dispatch_gesture(
        &mut world,
        &GestureEvent::DragStart {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            target: node,
        },
    );
    dispatch_cancel(&mut world, node);
    dispatch_retire_subtree(&mut world, node);
    assert!(world.resource::<DragDropRuntime>().is_none());

    // Demanding an unrelated component does not install DragDropRuntime.
    crate::ui::view::ViewRegistry::demand::<HitTarget>(&mut world);
    assert!(world.resource::<DragDropRuntime>().is_none());

    // Pre-existing DragDropSignal and DragDropState are preserved when Draggable installs runtime.
    let existing_signal = DragDropSignal::default();
    world.insert_resource(existing_signal.clone());
    crate::ui::view::ViewRegistry::demand::<Draggable>(&mut world);
    assert!(world.resource::<DragDropRuntime>().is_some());
    assert!(world.resource::<DragDropState>().is_some());
    let sample = ActiveDrag {
        source: node,
        group: 1,
        payload: 7,
        x: Fixed::from_int(3),
        y: Fixed::from_int(4),
        hovered_target: None,
    };
    world
        .resource::<DragDropSignal>()
        .unwrap()
        .publish(Some(sample));
    assert_eq!(existing_signal.get_untracked(), Some(sample));

    // Demanding DropTarget or installing drop listeners also installs DragDropRuntime.
    let mut drop_world = World::new();
    crate::ui::view::ViewRegistry::demand::<DropTarget>(&mut drop_world);
    assert!(drop_world.resource::<DragDropRuntime>().is_some());

    let mut listener_world = World::new();
    let target = listener_world.spawn_empty();
    runtime::install_entity(
        &mut listener_world,
        target,
        Dropped::EVENT,
        on_drop::callback::<NodeContext>(),
    )
    .unwrap();
    assert!(listener_world.resource::<DragDropRuntime>().is_some());
}
