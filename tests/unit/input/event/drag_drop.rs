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
    Enter(Entity, Entity, u16, u64),
    Over(Entity, Entity),
    Leave(Entity, Entity),
    Drop(Entity, Entity, u16, u64),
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
    ));
}

#[crate::event]
fn on_over(event: event!(DragOver), target: entity!(), log: res!(mut DropLog)) {
    log.push(LogEntry::Over(target, event.source));
}

#[crate::event]
fn on_leave(event: event!(DragLeave), target: entity!(), log: res!(mut DropLog)) {
    log.push(LogEntry::Leave(target, event.source));
}

#[crate::event]
fn on_drop(event: event!(DragDrop), target: entity!(), log: res!(mut DropLog)) {
    log.push(LogEntry::Drop(
        target,
        event.source,
        event.group,
        event.payload,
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
        DragDrop::EVENT,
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
fn drag_enter_over_leave_drop_and_group_filtering() {
    let mut app = App::headless(240, 120);
    app.world.insert_resource(DropLog::default());
    let root = app.spawn_root().id();

    let src = spawn_box(&mut app.world, root, 10, 10, 40, 40);
    app.world.insert(src, HitTarget);
    app.world.insert(src, Draggable::with_payload(1, 42));
    app.world.insert(src, DropTarget::new(1)); // Must never drop onto itself!
    bind_drop_listeners(&mut app.world, src);

    let slot_a = spawn_box(&mut app.world, root, 70, 10, 50, 50);
    app.world.insert(slot_a, DropTarget::new(1));
    bind_drop_listeners(&mut app.world, slot_a);

    let wrong_group = spawn_box(&mut app.world, root, 130, 10, 50, 50);
    app.world.insert(wrong_group, DropTarget::new(2));
    bind_drop_listeners(&mut app.world, wrong_group);

    let slot_b = spawn_box(&mut app.world, root, 190, 10, 40, 50);
    app.world.insert(slot_b, DropTarget::new(1));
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

    // Move onto slot_a -> DragEnter + DragOver.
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

    // Move onto child_icon inside slot_b -> DragEnter(slot_b) + DragOver(slot_b).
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

    // Release over slot_b -> DragDrop(slot_b) and DragDropState cleared.
    pointer_up(&mut app, 205, 25);
    assert!(!app.world.resource::<DragDropState>().unwrap().is_dragging());

    assert_eq!(
        app.world.resource::<DropLog>().unwrap().slice(),
        alloc::vec![
            LogEntry::Enter(slot_a, src, 1, 42),
            LogEntry::Over(slot_a, src),
            LogEntry::Leave(slot_a, src),
            LogEntry::Enter(slot_b, src, 1, 42),
            LogEntry::Over(slot_b, src),
            LogEntry::Drop(slot_b, src, 1, 42),
        ]
    );
}

#[test]
fn drag_cancel_emits_leave_without_drop() {
    let mut app = App::headless(160, 80);
    app.world.insert_resource(DropLog::default());
    let root = app.spawn_root().id();

    let src = spawn_box(&mut app.world, root, 10, 10, 40, 40);
    app.world.insert(src, HitTarget);
    app.world.insert(src, Draggable::with_payload(3, 99));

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
        app.world.resource::<DropLog>().unwrap().slice(),
        alloc::vec![
            LogEntry::Enter(slot, src, 3, 99),
            LogEntry::Over(slot, src),
            LogEntry::Leave(slot, src),
        ]
    );
}

#[test]
fn top_layer_modal_scrim_occludes_covered_drop_targets() {
    let mut app = App::headless(160, 80);
    app.world.insert_resource(DropLog::default());
    let main = app.spawn_root().id();

    let src = spawn_box(&mut app.world, main, 10, 10, 40, 40);
    app.world.insert(src, HitTarget);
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
        "covered DropTarget under a Top-layer interactive scrim must not receive drag-drop events"
    );
}

#[cfg(feature = "std")]
#[test]
fn steady_state_drag_over_drop_target_has_zero_allocations() {
    let mut app = App::headless(160, 80);
    app.world.insert_resource(DropLog::default());
    let root = app.spawn_root().id();

    let src = spawn_box(&mut app.world, root, 10, 10, 40, 40);
    app.world.insert(src, HitTarget);
    app.world.insert(src, Draggable::new(7));

    let slot = spawn_box(&mut app.world, root, 80, 10, 60, 50);
    app.world.insert(slot, DropTarget::new(7));
    bind_drop_listeners(&mut app.world, slot);

    app.step();
    app.step();

    pointer_down(&mut app, 20, 20);
    pointer_move(&mut app, 90, 25);
    app.world.resource_mut::<DropLog>().unwrap().clear();

    let allocs = crate::test_support::tracked_allocations(|| {
        pointer_move(&mut app, 100, 25);
        pointer_move(&mut app, 110, 25);
    });
    assert_eq!(
        allocs, 0,
        "steady-state drag over DropTarget must not allocate"
    );
    pointer_up(&mut app, 110, 25);
}
