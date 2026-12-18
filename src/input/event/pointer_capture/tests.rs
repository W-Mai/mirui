use super::super::contract::Event;
use super::super::*;
use crate::app::App;
use crate::input::event::gesture::{DragMove, Tap};
use crate::input::event::input::{
    Key, Magnify, PointerButton, PointerCancel, PointerDown, PointerKind, PointerMove, PointerUp,
    TextCommitted, Wheel,
};
use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
use crate::surface::framebuf::FramebufSurface;
use crate::types::{Dimension, Fixed, Transform, Transform3D};
use crate::ui::layout::{LayoutStyle, Position};
use crate::ui::state::InteractionState;
use crate::ui::view::{View, ViewRegistry};
use crate::ui::widgets::{WidgetTransform, WidgetTransform3D};
use crate::ui::{Children, HitTarget, InteractionFeedback, Parent};
use alloc::vec::Vec;

fn on_node<E>(
    world: &mut World,
    entity: Entity,
    key: contract::EventKey<E>,
    cb: callback::EventCallback<E, callback::NodeContext>,
) where
    E: contract::Event,
    E::Route: contract::EntityRoute + binding::EntityInstallRoute<E>,
    E::Source: contract::EntityEventSource,
{
    binding::install_entity_event(world, entity, key, cb);
}

fn headless_app(w: u16, h: u16) -> App<FramebufSurface<fn(&[u8], crate::types::PhysicalRect)>> {
    let mut app = App::headless(w, h);
    app.with_widget(scroll::view());
    app.with_default_systems();
    app
}

fn spawn_box(world: &mut World, parent: Entity, left: i32, top: i32, w: i32, h: i32) -> Entity {
    let e = crate::ui::builder::WidgetBuilder::new(world)
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(left)),
            top: Dimension::Px(Fixed::from_int(top)),
            width: Dimension::Px(Fixed::from_int(w)),
            height: Dimension::Px(Fixed::from_int(h)),
            ..LayoutStyle::default()
        })
        .id();
    world.insert(e, Parent(parent));
    if let Some(children) = world.get_mut::<Children>(parent) {
        children.0.push(e);
    } else {
        world.insert(parent, Children(alloc::vec![e]));
    }
    e
}

#[derive(Default)]
struct PrimaryLog {
    taps: u32,
    drags: Vec<(Fixed, Fixed)>,
}

#[crate::event]
fn log_tap(log: res!(mut PrimaryLog)) -> bool {
    log.taps += 1;
    true
}

#[crate::event]
fn log_drag(ev: event!(DragMove), log: res!(mut PrimaryLog)) -> bool {
    log.drags.push((ev.dx, ev.dy));
    true
}

#[test]
fn pointer_button_chording_isolates_primary_interactions() {
    let mut app = headless_app(200, 200);
    let root = app.spawn_root().id();
    app.world.insert_resource(PrimaryLog::default());

    let button = spawn_box(&mut app.world, root, 0, 0, 100, 100);
    app.world.insert(button, HitTarget);
    app.world.insert(button, InteractionFeedback);
    on_node(&mut app.world, button, Tap::EVENT, log_tap::callback());
    on_node(
        &mut app.world,
        button,
        DragMove::EVENT,
        log_drag::callback(),
    );

    let scroller = spawn_box(&mut app.world, root, 100, 0, 100, 100);
    app.world.insert(scroller, HitTarget);
    app.world.insert(scroller, ScrollOffset::default());
    app.world.insert(
        scroller,
        ScrollConfig {
            direction: ScrollAxis::Vertical,
            content_height: Fixed::from_int(400),
            ..ScrollConfig::default()
        },
    );
    let _tall = spawn_box(&mut app.world, scroller, 0, 0, 100, 400);

    app.render().unwrap();

    for non_primary in [PointerButton::Secondary, PointerButton::Middle] {
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button: non_primary,
            x: Fixed::from_int(50),
            y: Fixed::from_int(50),
        });
        app.update_tick();
        assert!(
            !app.world.resource::<PointerCursor>().unwrap().down,
            "non-primary down must not set PointerCursor.down"
        );
        assert_ne!(
            app.world.get::<InteractionState>(button).copied(),
            Some(InteractionState::Pressed)
        );
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            button: non_primary,
            x: Fixed::from_int(50),
            y: Fixed::from_int(50),
        });
        app.update_tick();
    }
    assert_eq!(app.world.resource::<PrimaryLog>().unwrap().taps, 0);

    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(20),
        y: Fixed::from_int(20),
    });
    app.update_tick();
    assert!(app.world.resource::<PointerCursor>().unwrap().down);
    assert_eq!(
        app.world.get::<InteractionState>(button).copied(),
        Some(InteractionState::Pressed)
    );

    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(40),
        y: Fixed::from_int(20),
    });
    let drags_before_chord = app.world.resource::<PrimaryLog>().unwrap().drags.len();
    assert!(drags_before_chord > 0);

    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Secondary,
        x: Fixed::from_int(40),
        y: Fixed::from_int(20),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Secondary,
        x: Fixed::from_int(40),
        y: Fixed::from_int(20),
    });
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Middle,
        x: Fixed::from_int(40),
        y: Fixed::from_int(20),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Middle,
        x: Fixed::from_int(40),
        y: Fixed::from_int(20),
    });
    app.update_tick();
    assert!(
        app.world.resource::<PointerCursor>().unwrap().down,
        "chorded non-primary click must not clear active primary cursor down"
    );

    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(60),
        y: Fixed::from_int(20),
    });
    assert!(
        app.world.resource::<PrimaryLog>().unwrap().drags.len() > drags_before_chord,
        "active primary drag must continue after chorded non-primary click"
    );

    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(60),
        y: Fixed::from_int(20),
    });
    app.update_tick();
    assert!(!app.world.resource::<PointerCursor>().unwrap().down);

    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Secondary,
        x: Fixed::from_int(150),
        y: Fixed::from_int(80),
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(150),
        y: Fixed::from_int(30),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Secondary,
        x: Fixed::from_int(150),
        y: Fixed::from_int(30),
    });
    assert_eq!(
        app.world.get::<ScrollOffset>(scroller).unwrap().y,
        Fixed::ZERO,
        "non-primary drag must not scroll"
    );

    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(150),
        y: Fixed::from_int(80),
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(150),
        y: Fixed::from_int(50),
    });
    let scrolled_after_start = app.world.get::<ScrollOffset>(scroller).unwrap().y;
    assert!(scrolled_after_start > Fixed::ZERO);
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Secondary,
        x: Fixed::from_int(150),
        y: Fixed::from_int(50),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Secondary,
        x: Fixed::from_int(150),
        y: Fixed::from_int(50),
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(150),
        y: Fixed::from_int(20),
    });
    assert!(
        app.world.get::<ScrollOffset>(scroller).unwrap().y > scrolled_after_start,
        "chorded non-primary click must not interrupt active scroll drag"
    );
}

#[derive(Default)]
struct LocalCoordLog {
    entries: [Option<(u8, Fixed, Fixed, Fixed, Fixed)>; 8],
    len: usize,
}

impl LocalCoordLog {
    fn push(&mut self, tag: u8, x: Fixed, y: Fixed, lx: Fixed, ly: Fixed) {
        if self.len < self.entries.len() {
            self.entries[self.len] = Some((tag, x, y, lx, ly));
            self.len += 1;
        }
    }
    fn clear(&mut self) {
        self.len = 0;
    }
}

#[crate::event]
fn record_child_down(ev: event!(PointerDown), log: res!(mut LocalCoordLog)) -> BubbleControl {
    log.push(1, ev.x, ev.y, ev.local_x, ev.local_y);
    BubbleControl::Allow
}

#[crate::event]
fn record_parent_down(ev: event!(PointerDown), log: res!(mut LocalCoordLog)) -> BubbleControl {
    log.push(2, ev.x, ev.y, ev.local_x, ev.local_y);
    BubbleControl::Allow
}

#[crate::event]
fn record_app_down(ev: event!(PointerDown), log: res!(mut LocalCoordLog)) {
    log.push(3, ev.x, ev.y, ev.local_x, ev.local_y);
}

#[test]
fn per_entity_local_coords_bubble_with_scroll_and_transforms_zero_alloc() {
    let mut app = headless_app(300, 300);
    let root = app.spawn_root().id();
    app.world.insert_resource(LocalCoordLog::default());

    let parent = spawn_box(&mut app.world, root, 20, 30, 120, 120);
    app.world.insert(
        parent,
        ScrollOffset {
            x: Fixed::from_int(5),
            y: Fixed::from_int(10),
        },
    );
    let child = spawn_box(&mut app.world, parent, 10, 15, 60, 60);

    on_node(
        &mut app.world,
        child,
        PointerDown::EVENT,
        record_child_down::callback(),
    );
    on_node(
        &mut app.world,
        parent,
        PointerDown::EVENT,
        record_parent_down::callback(),
    );
    runtime::install_app(
        &mut app.world,
        PointerDown::EVENT,
        record_app_down::callback(),
    )
    .unwrap();

    let scaled = spawn_box(&mut app.world, root, 160, 20, 40, 40);
    app.world.insert(
        scaled,
        WidgetTransform(Transform::scale(Fixed::from_int(2), Fixed::from_int(2))),
    );
    on_node(
        &mut app.world,
        scaled,
        PointerDown::EVENT,
        record_child_down::callback(),
    );

    let projected = spawn_box(&mut app.world, root, 160, 140, 40, 40);
    app.world.insert(
        projected,
        WidgetTransform3D(Transform3D::translate(
            Fixed::from_int(10),
            Fixed::from_int(-6),
        )),
    );
    on_node(
        &mut app.world,
        projected,
        PointerDown::EVENT,
        record_child_down::callback(),
    );

    app.render().unwrap();

    let down = InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(45),
        y: Fixed::from_int(60),
    };
    deliver_input(&mut app.world, Some(root), &down, 0, 300, 300);
    {
        let log = app.world.resource::<LocalCoordLog>().unwrap();
        assert_eq!(log.len, 3);
        assert_eq!(
            log.entries[0],
            Some((
                1,
                Fixed::from_int(45),
                Fixed::from_int(60),
                Fixed::from_int(20),
                Fixed::from_int(25),
            )),
            "child local origin is (20+10-5, 30+15-10) = (25, 35)"
        );
        assert_eq!(
            log.entries[1],
            Some((
                2,
                Fixed::from_int(45),
                Fixed::from_int(60),
                Fixed::from_int(25),
                Fixed::from_int(30),
            )),
            "parent local origin is (20, 30)"
        );
        assert_eq!(
            log.entries[2],
            Some((
                3,
                Fixed::from_int(45),
                Fixed::from_int(60),
                Fixed::from_int(45),
                Fixed::from_int(60),
            )),
            "App fallback preserves surface coordinates in local_x/local_y"
        );
    }

    let up = InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(45),
        y: Fixed::from_int(60),
    };
    deliver_input(&mut app.world, Some(root), &up, 1, 300, 300);

    app.world.resource_mut::<LocalCoordLog>().unwrap().clear();
    let allocs = crate::test_support::tracked_allocations(|| {
        deliver_input(&mut app.world, Some(root), &down, 2, 300, 300);
        deliver_input(&mut app.world, Some(root), &up, 3, 300, 300);
    });
    assert_eq!(
        allocs, 0,
        "spatial bubbling must perform zero heap allocations"
    );

    app.world.resource_mut::<LocalCoordLog>().unwrap().clear();
    let hit_scaled = InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(190),
        y: Fixed::from_int(50),
    };
    deliver_input(&mut app.world, Some(root), &hit_scaled, 4, 300, 300);
    {
        let log = app.world.resource::<LocalCoordLog>().unwrap();
        let (_, _, _, lx, ly) = log.entries[0].expect("scaled entity hit");
        assert_eq!(
            (lx, ly),
            (Fixed::from_int(25), Fixed::from_int(25)),
            "2x scale around center (180, 40) maps (190, 50) -> local (25, 25)"
        );
    }

    app.world.resource_mut::<LocalCoordLog>().unwrap().clear();
    let hit_3d = InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(180),
        y: Fixed::from_int(144),
    };
    deliver_input(&mut app.world, Some(root), &hit_3d, 5, 300, 300);
    {
        let log = app.world.resource::<LocalCoordLog>().unwrap();
        let (_, _, _, lx, ly) = log.entries[0].expect("3D transformed entity hit");
        assert_eq!(
            (lx, ly),
            (Fixed::from_int(10), Fixed::from_int(10)),
            "3D translation (+10, -6) maps (180, 144) -> local (10, 10)"
        );
    }
}

#[derive(Default)]
struct CaptureLog {
    canvas_down: Vec<(PointerButton, Fixed, Fixed)>,
    canvas_move: Vec<(Fixed, Fixed)>,
    canvas_up: Vec<(PointerButton, Fixed, Fixed)>,
    canvas_cancel: u32,
    sibling_moves: u32,
    sibling_ups: u32,
}

#[crate::event]
fn canvas_down(ev: event!(PointerDown), log: res!(mut CaptureLog)) -> BubbleControl {
    log.canvas_down.push((ev.button, ev.local_x, ev.local_y));
    BubbleControl::Prevent
}

#[crate::event]
fn canvas_move(ev: event!(PointerMove), log: res!(mut CaptureLog)) -> BubbleControl {
    log.canvas_move.push((ev.local_x, ev.local_y));
    BubbleControl::Prevent
}

#[crate::event]
fn canvas_up(ev: event!(PointerUp), log: res!(mut CaptureLog)) -> BubbleControl {
    log.canvas_up.push((ev.button, ev.local_x, ev.local_y));
    BubbleControl::Prevent
}

#[crate::event]
fn canvas_cancel(_ev: event!(PointerCancel), log: res!(mut CaptureLog)) -> BubbleControl {
    log.canvas_cancel += 1;
    BubbleControl::Prevent
}

#[crate::event]
fn sibling_move(_ev: event!(PointerMove), log: res!(mut CaptureLog)) -> BubbleControl {
    log.sibling_moves += 1;
    BubbleControl::Prevent
}

#[crate::event]
fn sibling_up(_ev: event!(PointerUp), log: res!(mut CaptureLog)) -> BubbleControl {
    log.sibling_ups += 1;
    BubbleControl::Prevent
}

#[test]
fn implicit_pointer_capture_routes_across_overlay_handles_chords_and_cleans_up() {
    let mut app = headless_app(200, 200);
    let root = app.spawn_root().id();
    app.world.insert_resource(CaptureLog::default());

    let canvas = spawn_box(&mut app.world, root, 10, 20, 80, 80);
    on_node(
        &mut app.world,
        canvas,
        PointerDown::EVENT,
        canvas_down::callback(),
    );
    on_node(
        &mut app.world,
        canvas,
        PointerMove::EVENT,
        canvas_move::callback(),
    );
    on_node(
        &mut app.world,
        canvas,
        PointerUp::EVENT,
        canvas_up::callback(),
    );
    on_node(
        &mut app.world,
        canvas,
        PointerCancel::EVENT,
        canvas_cancel::callback(),
    );

    let sibling = spawn_box(&mut app.world, root, 100, 0, 100, 200);
    app.world.insert(sibling, InteractionFeedback);
    on_node(
        &mut app.world,
        sibling,
        PointerMove::EVENT,
        sibling_move::callback(),
    );
    on_node(
        &mut app.world,
        sibling,
        PointerUp::EVENT,
        sibling_up::callback(),
    );

    app.render().unwrap();
    assert!(!app.wants_pointer());

    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(30),
        y: Fixed::from_int(40),
    });
    assert!(
        app.wants_pointer(),
        "App::wants_pointer must reflect active raw pointer capture"
    );

    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(150),
        y: Fixed::from_int(60),
    });
    app.update_tick();
    {
        let log = app.world.resource::<CaptureLog>().unwrap();
        assert_eq!(
            log.sibling_moves, 0,
            "sibling must not receive captured move"
        );
        assert_eq!(
            log.canvas_move,
            alloc::vec![(Fixed::from_int(140), Fixed::from_int(40))]
        );
    }
    assert_eq!(
        app.world.get::<InteractionState>(sibling).copied(),
        None,
        "sibling must not enter Pressed/Hovered while raw capture is active"
    );

    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Secondary,
        x: Fixed::from_int(150),
        y: Fixed::from_int(60),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(150),
        y: Fixed::from_int(60),
    });
    assert!(
        app.wants_pointer(),
        "capture must stay active while chorded Secondary button is still held"
    );
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(170),
        y: Fixed::from_int(80),
    });
    assert_eq!(app.world.resource::<CaptureLog>().unwrap().sibling_moves, 0);
    assert_eq!(
        app.world
            .resource::<CaptureLog>()
            .unwrap()
            .canvas_move
            .len(),
        2
    );

    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Secondary,
        x: Fixed::from_int(170),
        y: Fixed::from_int(80),
    });
    assert!(!app.wants_pointer());
    {
        let log = app.world.resource::<CaptureLog>().unwrap();
        assert_eq!(log.sibling_ups, 0);
        assert_eq!(log.canvas_down.len(), 2);
        assert_eq!(log.canvas_up.len(), 2);
    }

    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Secondary,
        x: Fixed::from_int(30),
        y: Fixed::from_int(40),
    });
    assert!(
        app.wants_pointer(),
        "non-primary raw capture must also report wants_pointer() == true"
    );
    app.send_input(InputEvent::PointerCancel {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(30),
        y: Fixed::from_int(40),
    });
    assert!(!app.wants_pointer());
    assert_eq!(app.world.resource::<CaptureLog>().unwrap().canvas_cancel, 1);

    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(30),
        y: Fixed::from_int(40),
    });
    assert!(app.wants_pointer());
    retire_subtree_interaction(&mut app.world, canvas);
    assert!(
        !app.wants_pointer(),
        "retire_subtree_interaction must release raw capture"
    );
}

#[derive(Default)]
struct WedgeLog {
    raw_ups: u32,
    taps: u32,
}

#[crate::event]
fn allow_down(_ev: event!(PointerDown)) -> BubbleControl {
    BubbleControl::Allow
}

#[crate::event]
fn prevent_up(_ev: event!(PointerUp), log: res!(mut WedgeLog)) -> BubbleControl {
    log.raw_ups += 1;
    BubbleControl::Prevent
}

#[crate::event]
fn count_wedge_tap(log: res!(mut WedgeLog)) -> bool {
    log.taps += 1;
    true
}

#[test]
fn prevented_pointer_up_cancels_recognizers_without_wedging() {
    let mut app = headless_app(100, 100);
    let root = app.spawn_root().id();
    app.world.insert_resource(WedgeLog::default());

    let node = spawn_box(&mut app.world, root, 0, 0, 100, 100);
    app.world.insert(node, InteractionFeedback);
    on_node(
        &mut app.world,
        node,
        PointerDown::EVENT,
        allow_down::callback(),
    );
    on_node(
        &mut app.world,
        node,
        PointerUp::EVENT,
        prevent_up::callback(),
    );
    on_node(
        &mut app.world,
        node,
        Tap::EVENT,
        count_wedge_tap::callback(),
    );

    app.render().unwrap();

    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(50),
        y: Fixed::from_int(50),
    });
    app.update_tick();
    assert!(app.world.resource::<PointerCursor>().unwrap().down);
    assert!(
        app.world
            .resource::<GestureSystem>()
            .unwrap()
            .recognizer
            .has_active_pointer((PointerKind::Mouse, 0))
    );

    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(50),
        y: Fixed::from_int(50),
    });
    app.update_tick();

    let log = app.world.resource::<WedgeLog>().unwrap();
    assert_eq!(log.raw_ups, 1);
    assert_eq!(log.taps, 0, "prevented PointerUp must not fire Tap");
    assert!(
        !app.world.resource::<PointerCursor>().unwrap().down,
        "cursor must not wedge down"
    );
    assert!(
        !app.world
            .resource::<GestureSystem>()
            .unwrap()
            .recognizer
            .has_active_pointer((PointerKind::Mouse, 0)),
        "gesture recognizer must not wedge active"
    );
    assert_ne!(
        app.world.get::<InteractionState>(node).copied(),
        Some(InteractionState::Pressed),
        "interaction state must not wedge Pressed"
    );
}

#[derive(Default)]
struct WheelMagnifyLog {
    consume_child: bool,
    child_wheels: Vec<(Fixed, Fixed, Fixed, Fixed)>,
    app_wheels: Vec<(Fixed, Fixed, Fixed, Fixed)>,
    child_magnifies: Vec<(Fixed, Fixed, Fixed)>,
    parent_magnifies: Vec<(Fixed, Fixed, Fixed)>,
    app_magnifies: Vec<(Fixed, Fixed, Fixed)>,
}

#[crate::event]
fn on_child_wheel(ev: event!(Wheel), log: res!(mut WheelMagnifyLog)) -> BubbleControl {
    log.child_wheels
        .push((ev.dx, ev.dy, ev.local_x, ev.local_y));
    if log.consume_child {
        BubbleControl::Prevent
    } else {
        BubbleControl::Allow
    }
}

#[crate::event]
fn on_app_wheel(ev: event!(Wheel), log: res!(mut WheelMagnifyLog)) {
    log.app_wheels.push((ev.dx, ev.dy, ev.local_x, ev.local_y));
}

#[crate::event]
fn on_child_magnify(ev: event!(Magnify), log: res!(mut WheelMagnifyLog)) -> BubbleControl {
    log.child_magnifies.push((ev.delta, ev.local_x, ev.local_y));
    if log.consume_child {
        BubbleControl::Prevent
    } else {
        BubbleControl::Allow
    }
}

#[crate::event]
fn on_parent_magnify(ev: event!(Magnify), log: res!(mut WheelMagnifyLog)) -> BubbleControl {
    log.parent_magnifies
        .push((ev.delta, ev.local_x, ev.local_y));
    BubbleControl::Allow
}

#[crate::event]
fn on_app_magnify(ev: event!(Magnify), log: res!(mut WheelMagnifyLog)) {
    log.app_magnifies.push((ev.delta, ev.local_x, ev.local_y));
}

#[test]
fn wheel_and_magnify_routing_follow_entity_scroll_app_order() {
    let mut app = headless_app(200, 200);
    let root = app.spawn_root().id();
    app.world.insert_resource(WheelMagnifyLog {
        consume_child: true,
        ..WheelMagnifyLog::default()
    });

    let scroller = spawn_box(&mut app.world, root, 10, 20, 100, 100);
    app.world.insert(scroller, ScrollOffset::default());
    app.world.insert(
        scroller,
        ScrollConfig {
            direction: ScrollAxis::Vertical,
            content_height: Fixed::from_int(400),
            ..ScrollConfig::default()
        },
    );
    on_node(
        &mut app.world,
        scroller,
        Magnify::EVENT,
        on_parent_magnify::callback(),
    );

    let child = spawn_box(&mut app.world, scroller, 10, 10, 80, 300);
    on_node(
        &mut app.world,
        child,
        Wheel::EVENT,
        on_child_wheel::callback(),
    );
    on_node(
        &mut app.world,
        child,
        Magnify::EVENT,
        on_child_magnify::callback(),
    );
    runtime::install_app(&mut app.world, Wheel::EVENT, on_app_wheel::callback()).unwrap();
    runtime::install_app(&mut app.world, Magnify::EVENT, on_app_magnify::callback()).unwrap();

    // Send Magnify BEFORE first app.render() to verify deliver_input prepares geometry.
    app.send_input(InputEvent::Magnify {
        delta: Fixed::from_ratio(1, 4),
        x: Fixed::from_int(50),
        y: Fixed::from_int(60),
    });
    {
        let log = app.world.resource::<WheelMagnifyLog>().unwrap();
        assert_eq!(
            log.child_magnifies,
            alloc::vec![(
                Fixed::from_ratio(1, 4),
                Fixed::from_int(30),
                Fixed::from_int(30)
            )]
        );
        assert!(log.parent_magnifies.is_empty());
        assert!(log.app_magnifies.is_empty());
    }

    // Wheel consumed by entity prevents scroll and App fallback.
    app.send_input(InputEvent::Wheel {
        dx: Fixed::ZERO,
        dy: Fixed::from_int(-20),
        x: Fixed::from_int(50),
        y: Fixed::from_int(60),
    });
    assert_eq!(
        app.world.get::<ScrollOffset>(scroller).unwrap().y,
        Fixed::ZERO
    );
    assert!(
        app.world
            .resource::<WheelMagnifyLog>()
            .unwrap()
            .app_wheels
            .is_empty()
    );

    // Allow on child -> Wheel falls through to ScrollOffset (blocks App fallback).
    app.world
        .resource_mut::<WheelMagnifyLog>()
        .unwrap()
        .consume_child = false;
    app.send_input(InputEvent::Wheel {
        dx: Fixed::ZERO,
        dy: Fixed::from_int(-20),
        x: Fixed::from_int(50),
        y: Fixed::from_int(60),
    });
    assert!(
        app.world.get::<ScrollOffset>(scroller).unwrap().y > Fixed::ZERO,
        "unconsumed entity Wheel must fall through to ScrollOffset"
    );
    assert!(
        app.world
            .resource::<WheelMagnifyLog>()
            .unwrap()
            .app_wheels
            .is_empty(),
        "consumed ScrollOffset Wheel must not fall through to App"
    );

    // Wheel outside scroller falls through to App fallback with surface coords.
    app.send_input(InputEvent::Wheel {
        dx: Fixed::from_int(5),
        dy: Fixed::from_int(-10),
        x: Fixed::from_int(175),
        y: Fixed::from_int(180),
    });
    assert_eq!(
        app.world.resource::<WheelMagnifyLog>().unwrap().app_wheels,
        alloc::vec![(
            Fixed::from_int(5),
            Fixed::from_int(-10),
            Fixed::from_int(175),
            Fixed::from_int(180),
        )]
    );

    // Allow on child Magnify bubbles through parent to App with per-entity local coords.
    app.send_input(InputEvent::Magnify {
        delta: Fixed::from_ratio(1, 2),
        x: Fixed::from_int(50),
        y: Fixed::from_int(60),
    });
    let scroll_y = app.world.get::<ScrollOffset>(scroller).unwrap().y;
    let log = app.world.resource::<WheelMagnifyLog>().unwrap();
    assert_eq!(log.child_magnifies.len(), 2);
    assert_eq!(
        log.child_magnifies[1],
        (
            Fixed::from_ratio(1, 2),
            Fixed::from_int(30),
            Fixed::from_int(30) + scroll_y,
        )
    );
    assert_eq!(
        log.parent_magnifies,
        alloc::vec![(
            Fixed::from_ratio(1, 2),
            Fixed::from_int(40),
            Fixed::from_int(40),
        )]
    );
    assert_eq!(
        log.app_magnifies,
        alloc::vec![(
            Fixed::from_ratio(1, 2),
            Fixed::from_int(50),
            Fixed::from_int(60),
        )]
    );
}

struct SpatialViewMarker;
impl crate::ecs::Component for SpatialViewMarker {}

#[crate::event]
fn view_pointer_down(_ev: event!(PointerDown)) -> BubbleControl {
    BubbleControl::Prevent
}

#[crate::event]
fn noop_key(_ev: event!(Key)) -> BubbleControl {
    BubbleControl::Allow
}

#[crate::event]
fn noop_text(_ev: event!(TextCommitted)) -> BubbleControl {
    BubbleControl::Allow
}

#[test]
fn auto_hit_target_applies_to_spatial_events_and_view_inputs_only() {
    let mut world = World::new();
    let spatial_entities: [Entity; 6] = core::array::from_fn(|_| world.spawn_empty());
    on_node(
        &mut world,
        spatial_entities[0],
        PointerDown::EVENT,
        allow_down::callback(),
    );
    on_node(
        &mut world,
        spatial_entities[1],
        PointerMove::EVENT,
        canvas_move::callback(),
    );
    on_node(
        &mut world,
        spatial_entities[2],
        PointerUp::EVENT,
        canvas_up::callback(),
    );
    on_node(
        &mut world,
        spatial_entities[3],
        PointerCancel::EVENT,
        canvas_cancel::callback(),
    );
    on_node(
        &mut world,
        spatial_entities[4],
        Wheel::EVENT,
        on_child_wheel::callback(),
    );
    on_node(
        &mut world,
        spatial_entities[5],
        Magnify::EVENT,
        on_child_magnify::callback(),
    );
    for entity in spatial_entities {
        assert!(world.has::<HitTarget>(entity));
    }

    let key_entity = world.spawn_empty();
    on_node(&mut world, key_entity, Key::EVENT, noop_key::callback());
    assert!(!world.has::<HitTarget>(key_entity));

    let text_entity = world.spawn_empty();
    on_node(
        &mut world,
        text_entity,
        TextCommitted::EVENT,
        noop_text::callback(),
    );
    assert!(!world.has::<HitTarget>(text_entity));

    fn dummy_render(_w: &World, _e: Entity, _paint: &mut crate::ui::view::PaintCtx<'_>) {}
    let mut reg = ViewRegistry::default();
    reg.insert(
        View::new("SpatialViewMarker", 60, dummy_render)
            .with_filter::<SpatialViewMarker>()
            .with_inputs(&mut world, view_pointer_down::callback()),
    );
    world.insert_resource(reg);
    let view_entity = world.spawn_empty();
    world.insert(view_entity, SpatialViewMarker);
    crate::ui::lifecycle::attach_handlers_for(&mut world, view_entity);
    assert!(
        world.has::<HitTarget>(view_entity),
        "View with spatial input hook must auto-insert HitTarget"
    );
    assert!(
        !world.has::<InteractionFeedback>(view_entity),
        "Raw spatial input View must not force InteractionFeedback"
    );

    // O(1) idle skip on PointerMove allocates 0 bytes when no PointerMove listener exists.
    let mut app = headless_app(100, 100);
    let root = app.spawn_root().id();
    app.render().unwrap();
    let mv = InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(42),
        y: Fixed::from_int(24),
    };
    deliver_input(&mut app.world, Some(root), &mv, 0, 100, 100);
    let allocs = crate::test_support::tracked_allocations(|| {
        for t in 1..5 {
            deliver_input(&mut app.world, Some(root), &mv, t, 100, 100);
        }
    });
    assert_eq!(allocs, 0);
}
