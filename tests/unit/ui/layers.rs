use super::*;
use crate::app::App;
use crate::input::event::contract::Event;
use crate::input::event::gesture::Tap;
use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
use crate::types::{Color, Dimension, Fixed};
use crate::ui::builder::WidgetBuilder;
use crate::ui::layout::{AlignItems, FlexDirection, LayoutStyle, Position};
use crate::ui::{Hidden, HitTarget, Parent, WidgetRoot};

#[derive(Default)]
struct TapLog {
    hits: alloc::vec::Vec<Entity>,
}

#[crate::event]
fn record_tap(entity: entity!(), log: res!(mut TapLog)) {
    log.hits.push(entity);
}

fn attach_box(world: &mut World, parent: Entity, color: Color, layout: LayoutStyle) -> Entity {
    let child = WidgetBuilder::new(world)
        .bg_color(color)
        .layout(layout)
        .id();
    WidgetBuilder::from_entity(world, parent).child(child);
    child
}

#[test]
fn single_layer_spawns_no_stage_entity() {
    let mut app = App::headless(64, 64);
    let main = app.spawn_root().id();
    assert_eq!(app.layer(AppLayer::Main), Some(main));
    assert_eq!(app.layer(AppLayer::Top), None);
    assert_eq!(app.world.resource::<WidgetRoot>().map(|r| r.0), Some(main));
    let layers = app.world.resource::<AppLayers>().copied().unwrap();
    assert_eq!(layers.render_root(), Some(main));
    assert_eq!(layers.active_count(), 1);
    assert_eq!(layers.stage(), None);
    assert!(app.world.get::<Parent>(main).is_none());
}

#[test]
fn multi_layer_renders_in_bottom_to_top_z_order() {
    let mut app = App::headless(64, 64);
    let bottom = app
        .spawn_layer(AppLayer::Bottom)
        .bg_color(Color::rgb(0, 200, 0))
        .id();
    let main = app.spawn_root().transparent().id();
    let top = app.spawn_top_layer().id();
    let system = app.spawn_layer(AppLayer::System).id();

    let _main_box = attach_box(
        &mut app.world,
        main,
        Color::rgb(220, 0, 0),
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(8)),
            top: Dimension::Px(Fixed::from_int(8)),
            width: Dimension::Px(Fixed::from_int(48)),
            height: Dimension::Px(Fixed::from_int(48)),
            ..Default::default()
        },
    );

    let _top_box = attach_box(
        &mut app.world,
        top,
        Color::rgb(0, 0, 230),
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(16)),
            top: Dimension::Px(Fixed::from_int(16)),
            width: Dimension::Px(Fixed::from_int(32)),
            height: Dimension::Px(Fixed::from_int(32)),
            ..Default::default()
        },
    );

    let _sys_box = attach_box(
        &mut app.world,
        system,
        Color::rgb(240, 240, 0),
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(24)),
            top: Dimension::Px(Fixed::from_int(24)),
            width: Dimension::Px(Fixed::from_int(16)),
            height: Dimension::Px(Fixed::from_int(16)),
            ..Default::default()
        },
    );

    assert!(app.world.get::<Parent>(bottom).is_none());
    assert!(app.world.get::<Parent>(main).is_none());
    assert!(app.world.get::<Parent>(top).is_none());
    assert!(app.world.get::<Parent>(system).is_none());

    let tex = app.snapshot().expect("snapshot succeeds").expect("frame");
    let pixels = tex.read_pixels().expect("readable pixels");

    // (2, 2): Bottom only (green)
    assert_eq!(pixels.get_pixel(2, 2), Color::rgb(0, 200, 0));
    // (10, 10): Main over Bottom (red)
    assert_eq!(pixels.get_pixel(10, 10), Color::rgb(220, 0, 0));
    // (20, 20): Top over Main (blue)
    assert_eq!(pixels.get_pixel(20, 20), Color::rgb(0, 0, 230));
    // (30, 30): System over Top (yellow)
    assert_eq!(pixels.get_pixel(30, 30), Color::rgb(240, 240, 0));

    // Detaching System reveals Top (blue) at (30, 30); detaching Top reveals Main (red).
    assert_eq!(app.detach_layer(AppLayer::System), Some(system));
    let tex2 = app
        .snapshot()
        .expect("snapshot after detaching System")
        .expect("frame");
    assert_eq!(
        tex2.read_pixels().unwrap().get_pixel(30, 30),
        Color::rgb(0, 0, 230)
    );

    assert_eq!(app.detach_layer(AppLayer::Top), Some(top));
    let tex3 = app
        .snapshot()
        .expect("snapshot after detaching Top")
        .expect("frame");
    assert_eq!(
        tex3.read_pixels().unwrap().get_pixel(30, 30),
        Color::rgb(220, 0, 0)
    );
}

#[test]
fn top_layer_intercepts_pointers_passes_through_empty_space_and_isolates_bubbling() {
    let mut app = App::headless(100, 100);
    app.world.insert_resource(TapLog::default());

    let main = app.spawn_root().bg_color(Color::rgb(200, 0, 0)).id();
    let main_btn = attach_box(
        &mut app.world,
        main,
        Color::rgb(180, 20, 20),
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::ZERO),
            top: Dimension::Px(Fixed::ZERO),
            width: Dimension::Px(Fixed::from_int(100)),
            height: Dimension::Px(Fixed::from_int(100)),
            ..Default::default()
        },
    );
    app.world.insert(main_btn, HitTarget);

    let top = app.spawn_top_layer().id();
    let modal_btn = attach_box(
        &mut app.world,
        top,
        Color::rgb(20, 20, 200),
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(40)),
            top: Dimension::Px(Fixed::from_int(40)),
            width: Dimension::Px(Fixed::from_int(40)),
            height: Dimension::Px(Fixed::from_int(40)),
            ..Default::default()
        },
    );
    app.world.insert(modal_btn, HitTarget);

    crate::input::event::runtime::install_entity(
        &mut app.world,
        main_btn,
        Tap::EVENT,
        record_tap::callback::<Tap, crate::input::event::callback::NodeContext>(),
    )
    .unwrap();
    crate::input::event::runtime::install_entity(
        &mut app.world,
        modal_btn,
        Tap::EVENT,
        record_tap::callback::<Tap, crate::input::event::callback::NodeContext>(),
    )
    .unwrap();
    app.step();

    // Empty Top space passes through to Main.
    assert_eq!(
        app.hit_test(Fixed::from_int(10), Fixed::from_int(10)),
        Some(main_btn)
    );
    // Modal box on Top intercepts before Main.
    assert_eq!(
        app.hit_test(Fixed::from_int(55), Fixed::from_int(55)),
        Some(modal_btn)
    );

    // Tap on modal fires modal_btn only and does not leak to main_btn.
    let tap = |app: &mut App<_, _>, x: i32, y: i32| {
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: Fixed::from_int(x),
            y: Fixed::from_int(y),
        });
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: Fixed::from_int(x),
            y: Fixed::from_int(y),
        });
    };

    tap(&mut app, 55, 55);
    assert_eq!(
        app.world.resource::<TapLog>().unwrap().hits.as_slice(),
        &[modal_btn]
    );

    // Tap on uncovered area hits main_btn.
    tap(&mut app, 10, 10);
    assert_eq!(
        app.world.resource::<TapLog>().unwrap().hits.as_slice(),
        &[modal_btn, main_btn]
    );

    // Hiding the modal restores Main hit-testing at (55, 55).
    app.world.insert(modal_btn, Hidden);
    app.step();
    assert_eq!(
        app.hit_test(Fixed::from_int(55), Fixed::from_int(55)),
        Some(main_btn)
    );
}

#[cfg(feature = "std")]
#[test]
fn multi_layer_steady_state_step_has_zero_allocations() {
    let mut app = App::headless(64, 64);
    let main = app
        .spawn_root()
        .direction(FlexDirection::Column)
        .align(AlignItems::Stretch)
        .id();
    let _child = attach_box(
        &mut app.world,
        main,
        Color::rgb(40, 40, 40),
        LayoutStyle {
            width: Dimension::Px(Fixed::from_int(32)),
            height: Dimension::Px(Fixed::from_int(32)),
            ..Default::default()
        },
    );
    let top = app.spawn_top_layer().id();
    let _overlay = attach_box(
        &mut app.world,
        top,
        Color::rgb(200, 50, 50),
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(16)),
            top: Dimension::Px(Fixed::from_int(16)),
            width: Dimension::Px(Fixed::from_int(16)),
            height: Dimension::Px(Fixed::from_int(16)),
            ..Default::default()
        },
    );

    app.step();
    app.step();

    let allocs = crate::test_support::tracked_allocations(|| {
        app.step();
    });
    assert_eq!(allocs, 0, "multi-layer steady-state step must not allocate");
}

#[cfg(feature = "std")]
#[test]
fn steady_state_layer_toggle_has_zero_allocations() {
    use crate::app::plugins::InputFeedbackPlugin;

    let mut app = App::headless(64, 64);
    app.add_plugin(InputFeedbackPlugin::new());
    let main = app.spawn_root().id();
    let _child = attach_box(
        &mut app.world,
        main,
        Color::rgb(40, 40, 40),
        LayoutStyle {
            width: Dimension::Px(Fixed::from_int(32)),
            height: Dimension::Px(Fixed::from_int(32)),
            ..Default::default()
        },
    );
    let top = app.spawn_top_layer().id();
    let _modal = attach_box(
        &mut app.world,
        top,
        Color::rgb(200, 50, 50),
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(8)),
            top: Dimension::Px(Fixed::from_int(8)),
            width: Dimension::Px(Fixed::from_int(24)),
            height: Dimension::Px(Fixed::from_int(24)),
            ..Default::default()
        },
    );

    // Warm up cursor + rotary overlays, stage entity, Children capacity,
    // dirty storage, WidgetRoot box, and SimRootFallback.
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(16),
        y: Fixed::from_int(16),
    });
    app.step();
    assert_eq!(app.detach_layer(AppLayer::Top), Some(top));
    app.step();
    app.set_layer(AppLayer::Top, top);
    app.step();
    assert_eq!(app.detach_layer(AppLayer::Top), Some(top));
    assert_eq!(app.detach_root(), Some(main));
    app.set_root(main);
    app.set_layer(AppLayer::Top, top);
    app.step();

    let top_toggle_allocs = crate::test_support::tracked_allocations(|| {
        for _ in 0..4 {
            assert_eq!(app.detach_layer(AppLayer::Top), Some(top));
            app.set_layer(AppLayer::Top, top);
        }
    });
    assert_eq!(
        top_toggle_allocs, 0,
        "steady-state Top set_layer/detach_layer toggles with InputFeedbackPlugin must allocate 0 bytes"
    );

    // Detaching Top leaves Main as sole root; toggling Main detach_root/set_root
    // must also recycle WidgetRoot + SimRootFallback with 0 allocations.
    assert_eq!(app.detach_layer(AppLayer::Top), Some(top));
    let main_toggle_allocs = crate::test_support::tracked_allocations(|| {
        for _ in 0..4 {
            assert_eq!(app.detach_root(), Some(main));
            app.set_root(main);
        }
    });
    assert_eq!(
        main_toggle_allocs, 0,
        "steady-state Main detach_root/set_root toggles must allocate 0 bytes"
    );

    // Stepping after a Top toggle with InputFeedbackPlugin attached must stay 0-alloc.
    app.set_layer(AppLayer::Top, top);
    app.step();
    let step_allocs = crate::test_support::tracked_allocations(|| {
        app.step();
    });
    assert_eq!(
        step_allocs, 0,
        "steady-state multi-layer step with InputFeedbackPlugin must allocate 0 bytes"
    );
}

#[test]
fn dead_layer_root_is_pruned_immediately_and_on_render() {
    let mut app = App::headless(64, 64);
    let main = app.spawn_root().bg_color(Color::rgb(20, 40, 60)).id();
    let main_btn = attach_box(
        &mut app.world,
        main,
        Color::rgb(20, 40, 60),
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::ZERO),
            top: Dimension::Px(Fixed::ZERO),
            width: Dimension::Px(Fixed::from_int(64)),
            height: Dimension::Px(Fixed::from_int(64)),
            ..Default::default()
        },
    );
    app.world.insert(main_btn, HitTarget);

    let top = app.spawn_top_layer().id();
    let modal = attach_box(
        &mut app.world,
        top,
        Color::rgb(220, 0, 0),
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::ZERO),
            top: Dimension::Px(Fixed::ZERO),
            width: Dimension::Px(Fixed::from_int(64)),
            height: Dimension::Px(Fixed::from_int(64)),
            ..Default::default()
        },
    );
    app.world.insert(modal, HitTarget);
    app.step();

    // Force-despawn the Top root directly without detach_layer:
    // getters and render_root_in immediately reflect live state before any render/step.
    assert!(app.world.despawn(top));
    assert_eq!(app.layer(AppLayer::Top), None);
    assert_eq!(app.root(), Some(main));
    assert_eq!(AppLayers::render_root_in(&app.world), Some(main));

    let tex = app
        .snapshot()
        .expect("snapshot prunes dead Top root cleanly")
        .expect("main layer still renders");
    assert_eq!(
        tex.read_pixels().unwrap().get_pixel(10, 10),
        Color::rgb(20, 40, 60)
    );
    assert_eq!(
        app.hit_test(Fixed::from_int(10), Fixed::from_int(10)),
        Some(main_btn)
    );

    // Force-despawning Main as well immediately reports None for root/layer/hit_test.
    assert!(app.world.despawn(main));
    assert_eq!(app.root(), None);
    assert_eq!(app.layer(AppLayer::Main), None);
    assert_eq!(AppLayers::render_root_in(&app.world), None);
    assert_eq!(app.hit_test(Fixed::from_int(10), Fixed::from_int(10)), None);
}

#[test]
fn set_layer_rejects_dead_or_stage_entities_and_retires_replaced_root() {
    use crate::input::event::focus::{FocusState, Focusable, focus_entity};
    use crate::ui::state::InteractionState;

    let mut app = App::headless(64, 64);
    let main = app.spawn_root().id();
    let old_top = app.spawn_top_layer().id();
    let old_btn = attach_box(
        &mut app.world,
        old_top,
        Color::rgb(100, 100, 200),
        LayoutStyle {
            width: Dimension::Px(Fixed::from_int(32)),
            height: Dimension::Px(Fixed::from_int(32)),
            ..Default::default()
        },
    );
    app.world.insert(old_btn, Focusable);
    app.world.insert(old_btn, InteractionState::Hovered);
    app.step();
    assert!(focus_entity(&mut app.world, old_btn));
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(old_btn)
    );

    let stage = app
        .world
        .resource::<AppLayers>()
        .and_then(AppLayers::stage)
        .expect("multi-layer stage");
    let dead = app.world.spawn_empty();
    assert!(app.world.despawn(dead));

    // Passing a dead entity or the synthetic stage entity must be ignored without wiping slots.
    app.set_layer(AppLayer::Top, dead);
    app.set_layer(AppLayer::Top, stage);
    assert_eq!(app.layer(AppLayer::Top), Some(old_top));
    assert_eq!(app.root(), Some(main));

    // Replacing Top with a new live root retires focus/interaction state on the replaced root.
    let new_top = app.spawn_top_layer().id();
    assert_eq!(app.layer(AppLayer::Top), Some(new_top));
    assert_eq!(app.world.resource::<FocusState>().unwrap().focused, None);
    assert!(app.world.get::<InteractionState>(old_btn).is_none());
}

#[test]
fn detach_and_despawn_root_and_layer_lifecycle() {
    let mut app = App::headless(64, 64);
    let main = app.spawn_root().id();
    let main_child = attach_box(
        &mut app.world,
        main,
        Color::rgb(40, 80, 120),
        LayoutStyle {
            width: Dimension::Px(Fixed::from_int(16)),
            height: Dimension::Px(Fixed::from_int(16)),
            ..Default::default()
        },
    );
    let top = app.spawn_top_layer().id();
    let modal_child = attach_box(
        &mut app.world,
        top,
        Color::rgb(200, 100, 50),
        LayoutStyle {
            width: Dimension::Px(Fixed::from_int(16)),
            height: Dimension::Px(Fixed::from_int(16)),
            ..Default::default()
        },
    );
    app.world
        .insert(modal_child, crate::ui::NamedId::new("modal_child"));
    app.world
        .resource_mut::<crate::ui::IdMap>()
        .unwrap()
        .insert("modal_child", modal_child);

    // detach_layer returns removed entity without despawning it.
    assert_eq!(app.detach_layer(AppLayer::Top), Some(top));
    assert_eq!(app.detach_layer(AppLayer::Top), None);
    assert!(app.world.is_alive(top));
    assert!(app.world.is_alive(modal_child));

    // Re-attach and despawn_layer recursively removes root + descendants + NamedIds.
    app.set_layer(AppLayer::Top, top);
    assert!(app.despawn_layer(AppLayer::Top));
    assert!(!app.despawn_layer(AppLayer::Top));
    assert!(!app.world.is_alive(top));
    assert!(!app.world.is_alive(modal_child));
    assert_eq!(app.find_by_id("modal_child"), None);
    assert_eq!(app.layer(AppLayer::Top), None);

    // detach_root detaches Main and removes WidgetRoot without despawning Main.
    assert_eq!(app.root(), Some(main));
    assert_eq!(app.detach_root(), Some(main));
    assert_eq!(app.root(), None);
    assert!(app.world.resource::<WidgetRoot>().is_none());
    assert!(app.world.is_alive(main));
    assert_eq!(app.detach_root(), None);

    // Re-attach and despawn_root recursively removes Main + descendants.
    app.set_root(main);
    assert!(app.despawn_root());
    assert!(!app.despawn_root());
    assert!(!app.world.is_alive(main));
    assert!(!app.world.is_alive(main_child));
    assert_eq!(app.root(), None);
}

#[test]
fn hit_test_hits_top_layer_even_when_main_is_detached() {
    let mut app = App::headless(64, 64);
    let _main = app.spawn_root().id();
    let top = app.spawn_top_layer().id();
    let top_btn = attach_box(
        &mut app.world,
        top,
        Color::rgb(10, 120, 220),
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(10)),
            top: Dimension::Px(Fixed::from_int(10)),
            width: Dimension::Px(Fixed::from_int(30)),
            height: Dimension::Px(Fixed::from_int(30)),
            ..Default::default()
        },
    );
    app.world.insert(top_btn, HitTarget);
    app.detach_root();
    app.step();

    assert_eq!(
        app.hit_test(Fixed::from_int(20), Fixed::from_int(20)),
        Some(top_btn)
    );
}

#[test]
fn detached_layer_focusables_cannot_receive_focus() {
    use crate::input::event::focus::{
        FocusDirection, Focusable, focus_entity, focus_next, move_focus,
    };

    let mut app = App::headless(100, 100);
    let main = app.spawn_root().id();
    let main_btn = attach_box(
        &mut app.world,
        main,
        Color::rgb(60, 60, 60),
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(10)),
            top: Dimension::Px(Fixed::from_int(10)),
            width: Dimension::Px(Fixed::from_int(30)),
            height: Dimension::Px(Fixed::from_int(30)),
            ..Default::default()
        },
    );
    app.world.insert(main_btn, Focusable);

    let top = app.spawn_top_layer().id();
    let detached_btn = attach_box(
        &mut app.world,
        top,
        Color::rgb(180, 60, 60),
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(50)),
            top: Dimension::Px(Fixed::from_int(10)),
            width: Dimension::Px(Fixed::from_int(30)),
            height: Dimension::Px(Fixed::from_int(30)),
            ..Default::default()
        },
    );
    app.world.insert(detached_btn, Focusable);
    app.step();

    // Detach Top without despawning; its Focusable retains ComputedRect in World
    // but must never be focusable via focus_entity, focus_next, or move_focus.
    assert_eq!(app.detach_layer(AppLayer::Top), Some(top));
    assert!(!focus_entity(&mut app.world, detached_btn));
    assert_eq!(focus_next(&mut app.world), Some(main_btn));
    assert_eq!(focus_next(&mut app.world), Some(main_btn));
    assert_eq!(
        move_focus(&mut app.world, FocusDirection::Right),
        None,
        "spatial navigation must not jump to a detached layer widget"
    );
}

#[derive(Default)]
struct DragLeaveLog {
    leaves: u32,
}

#[crate::event]
fn on_drag_leave(log: res!(mut DragLeaveLog)) {
    log.leaves += 1;
}

#[test]
fn detach_layer_cancels_active_drag_and_coasting_scroll_motion() {
    use crate::input::event::drag_drop::{ActiveDrag, DragDropState, DragLeave, DropTarget};
    use crate::input::event::scroll::{ScrollMotion, ScrollOffset};

    let mut app = App::headless(100, 100);
    app.add_resource(DragLeaveLog::default());
    let main = app.spawn_root().id();
    let drop_zone = attach_box(
        &mut app.world,
        main,
        Color::rgb(40, 120, 40),
        LayoutStyle {
            width: Dimension::Px(Fixed::from_int(40)),
            height: Dimension::Px(Fixed::from_int(40)),
            ..Default::default()
        },
    );
    app.world.insert(drop_zone, DropTarget::new(1));
    crate::input::event::runtime::install_entity(
        &mut app.world,
        drop_zone,
        DragLeave::EVENT,
        on_drag_leave::callback::<DragLeave, crate::input::event::callback::NodeContext>(),
    )
    .unwrap();

    let top = app.spawn_top_layer().id();
    let dragged = attach_box(
        &mut app.world,
        top,
        Color::rgb(200, 80, 80),
        LayoutStyle {
            width: Dimension::Px(Fixed::from_int(20)),
            height: Dimension::Px(Fixed::from_int(20)),
            ..Default::default()
        },
    );
    let scroller = attach_box(
        &mut app.world,
        top,
        Color::rgb(80, 80, 200),
        LayoutStyle {
            width: Dimension::Px(Fixed::from_int(40)),
            height: Dimension::Px(Fixed::from_int(40)),
            ..Default::default()
        },
    );
    app.world.insert(scroller, ScrollOffset::default());
    app.step();

    // Seed an active drag sourced on Top hovering a DropTarget on Main, plus coasting ScrollMotion on Top.
    let active = ActiveDrag {
        source: dragged,
        group: 1,
        payload: 99,
        x: Fixed::from_int(10),
        y: Fixed::from_int(10),
        hovered_target: Some(drop_zone),
    };
    app.world.insert_resource(DragDropState {
        active: Some(active),
    });
    app.world
        .resource::<crate::input::event::drag_drop::DragDropSignal>()
        .unwrap()
        .publish(Some(active));
    let mut motion = ScrollMotion::default();
    motion.target_entity = Some(scroller);
    app.world.insert_resource(motion);

    assert_eq!(app.detach_layer(AppLayer::Top), Some(top));
    crate::ui::delivery::flush(&mut app.world).unwrap();

    assert_eq!(
        app.world.resource::<DragDropState>().unwrap().active,
        None,
        "detaching Top must clear DragDropState sourced on Top"
    );
    assert_eq!(
        app.world
            .resource::<crate::input::event::drag_drop::DragDropSignal>()
            .unwrap()
            .get_untracked(),
        None,
        "detaching Top must clear DragDropSignal sourced on Top"
    );
    assert_eq!(
        app.world.resource::<DragLeaveLog>().unwrap().leaves,
        1,
        "detaching Top must emit DragLeave to hovered DropTarget on Main"
    );
    assert_eq!(
        app.world.resource::<ScrollMotion>().unwrap().target_entity,
        None,
        "detaching Top must cancel coasting ScrollMotion targeting Top"
    );
}

#[derive(Default)]
struct ScrollLog {
    started: u32,
    changed: u32,
    ended: u32,
}

#[crate::event]
fn on_top_scroll_started(log: res!(mut ScrollLog)) {
    log.started += 1;
}

#[crate::event]
fn on_top_scroll_changed(log: res!(mut ScrollLog)) {
    log.changed += 1;
}

#[crate::event]
fn on_top_scroll_ended(log: res!(mut ScrollLog)) {
    log.ended += 1;
}

#[test]
fn scroll_notifications_deliver_on_top_layer() {
    use crate::input::event::scroll::{ScrollChanged, ScrollEnded, ScrollOffset, ScrollStarted};

    let mut app = App::headless(100, 100);
    app.add_resource(ScrollLog::default());
    let _main = app.spawn_root().id();
    let top = app.spawn_top_layer().id();
    let scroller = attach_box(
        &mut app.world,
        top,
        Color::rgb(30, 30, 40),
        LayoutStyle {
            width: Dimension::Px(Fixed::from_int(80)),
            height: Dimension::Px(Fixed::from_int(80)),
            ..Default::default()
        },
    );
    app.world.insert(scroller, ScrollOffset::default());

    crate::input::event::runtime::install_entity(
        &mut app.world,
        scroller,
        ScrollStarted::EVENT,
        on_top_scroll_started::callback::<ScrollStarted, crate::input::event::callback::NodeContext>(
        ),
    )
    .unwrap();
    crate::input::event::runtime::install_entity(
        &mut app.world,
        scroller,
        ScrollChanged::EVENT,
        on_top_scroll_changed::callback::<ScrollChanged, crate::input::event::callback::NodeContext>(
        ),
    )
    .unwrap();
    crate::input::event::runtime::install_entity(
        &mut app.world,
        scroller,
        ScrollEnded::EVENT,
        on_top_scroll_ended::callback::<ScrollEnded, crate::input::event::callback::NodeContext>(),
    )
    .unwrap();
    app.step();

    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(24);
    app.world.callback_completed();
    crate::ui::delivery::flush(&mut app.world).unwrap();

    let log = app.world.resource::<ScrollLog>().unwrap();
    assert_eq!(log.started, 1);
    assert_eq!(log.changed, 1);
    assert_eq!(log.ended, 1);
}

#[test]
fn offscreen_render_on_top_layer_is_retained_until_detached() {
    use crate::app::AppConfig;
    use crate::surface::framebuf::FramebufSurface;
    use crate::ui::{OffscreenRender, Outputs, WidgetTexture};

    let mut app = App::builder(FramebufSurface::headless(64, 64))
        .config(AppConfig::default().offscreen_pool_budget(32 * 1024))
        .without_clock()
        .build();
    let _main = app.spawn_root().id();
    let top = app.spawn_top_layer().id();
    let card = attach_box(
        &mut app.world,
        top,
        Color::rgb(220, 80, 40),
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(8)),
            top: Dimension::Px(Fixed::from_int(8)),
            width: Dimension::Px(Fixed::from_int(24)),
            height: Dimension::Px(Fixed::from_int(24)),
            ..Default::default()
        },
    );
    app.world.insert(card, OffscreenRender::default());

    app.render().unwrap();
    assert!(
        app.world
            .resource::<Outputs<WidgetTexture>>()
            .unwrap()
            .get(card)
            .is_some(),
        "OffscreenRender on AppLayer::Top must produce and keep its output texture"
    );

    // Reconciliation must retain the Top-layer output across subsequent frames.
    crate::ui::offscreen::reconcile_texture_outputs(&app.world);
    assert!(
        app.world
            .resource::<Outputs<WidgetTexture>>()
            .unwrap()
            .get(card)
            .is_some()
    );

    // Detaching Top layer evicts the detached offscreen output on reconcile.
    app.detach_layer(AppLayer::Top);
    crate::ui::offscreen::reconcile_texture_outputs(&app.world);
    assert!(
        app.world
            .resource::<Outputs<WidgetTexture>>()
            .unwrap()
            .get(card)
            .is_none()
    );
}

#[test]
fn hidden_main_with_transparent_top_and_rounded_bottom_clears_to_surface() {
    let mut app = App::headless(64, 64);
    let main = app.spawn_root().id();
    let top = app.spawn_top_layer().id();
    let banner = attach_box(
        &mut app.world,
        top,
        Color::rgb(200, 40, 40),
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(40)),
            top: Dimension::Px(Fixed::from_int(40)),
            width: Dimension::Px(Fixed::from_int(16)),
            height: Dimension::Px(Fixed::from_int(16)),
            ..Default::default()
        },
    );

    let surface_color = app.theme().resolve(crate::ui::theme::ColorToken::Surface);
    app.render().unwrap();

    // Hide Main while transparent Top banner stays active.
    app.world.insert(main, Hidden);
    app.world.invalidate(main);

    // Dirty render path must clear uncovered backdrop to ColorToken::Surface (not transparent black).
    app.render_dirty().unwrap();
    {
        use crate::surface::FramebufferAccess;
        let fb = app.backend.framebuffer();
        let px = fb.read_pixels().unwrap();
        assert_eq!(px.get_pixel(5, 5), surface_color);
        assert_eq!(px.get_pixel(45, 45), Color::rgb(200, 40, 40));
    }

    // Full render / snapshot path must produce identical Surface backdrop + Top banner.
    let snap = app.snapshot().unwrap().unwrap();
    let px = snap.read_pixels().unwrap();
    assert_eq!(px.get_pixel(5, 5), surface_color);
    assert_eq!(px.get_pixel(45, 45), Color::rgb(200, 40, 40));

    // Partial dirty redraw on Top banner must also preserve Surface backdrop.
    app.world.invalidate(banner);
    app.render_dirty().unwrap();
    {
        use crate::surface::FramebufferAccess;
        let fb = app.backend.framebuffer();
        let px = fb.read_pixels().unwrap();
        assert_eq!(px.get_pixel(5, 5), surface_color);
        assert_eq!(px.get_pixel(45, 45), Color::rgb(200, 40, 40));
    }

    // A rounded Bottom layer leaves corners uncovered: corners must still clear
    // to ColorToken::Surface instead of transparent black while center shows Bottom.
    let bottom = app
        .spawn_layer(AppLayer::Bottom)
        .bg_color(Color::rgb(0, 180, 90))
        .id();
    app.world
        .get_mut::<crate::ui::Style>(bottom)
        .unwrap()
        .border_radius = Fixed::from_int(16);
    app.world.invalidate(bottom);
    let snap2 = app.snapshot().unwrap().unwrap();
    let px2 = snap2.read_pixels().unwrap();
    assert_eq!(px2.get_pixel(0, 0), surface_color);
    assert_eq!(px2.get_pixel(24, 24), Color::rgb(0, 180, 90));
    assert_eq!(px2.get_pixel(45, 45), Color::rgb(200, 40, 40));
}

#[test]
fn multi_layer_cached_render_skips_redundant_clear_when_main_covers_opaquely() {
    use crate::render::PreparedDraw;
    use crate::render::canvas::{Canvas, Paint};
    use crate::render::command::CompositeMode;
    use crate::render::font::Font;
    use crate::render::path::Path;
    use crate::render::raster::{FillRule, LineCap, LineJoin};
    use crate::render::renderer::{DrawRequest, RenderError, RenderRoute, Renderer};
    use crate::render::texture::Texture;
    use crate::types::{PhysicalRect, Point, Rect, Viewport};
    use crate::ui::render_system::{
        LayoutSnapshot, PaintWalkScratch, prepare_paint_requests, render_regions_cached,
    };

    struct ClearCountingRenderer {
        clears: usize,
    }

    impl Canvas for ClearCountingRenderer {
        fn fill_path(&mut self, _: &Path, _: &Rect, _: &Paint, _: u8, _: FillRule) {}
        fn stroke_path(
            &mut self,
            _: &Path,
            _: &Rect,
            _: Fixed,
            _: &Paint,
            _: u8,
            _: LineCap,
            _: LineJoin,
            _: Fixed,
            _: &[Fixed],
        ) {
        }
        fn blit(
            &mut self,
            _: &Texture,
            _: &Rect,
            _: Point,
            _: Point,
            _: &Rect,
            _: u8,
            _: Fixed,
            _: CompositeMode,
        ) {
        }
        fn clear(&mut self, _rect: &PhysicalRect, _color: &Color) {
            self.clears += 1;
        }
        fn draw_glyph_run(
            &mut self,
            _: &Point,
            _: &[textflow::shaping::PositionedGlyph],
            _: &Font,
            _: &Rect,
            _: &Color,
            _: u8,
        ) {
        }
        fn draw_posed_glyph_run(
            &mut self,
            _: &Point,
            _: crate::render::PosedGlyphs<'_>,
            _: &Font,
            _: &Rect,
            _: &Color,
            _: u8,
        ) {
        }
        fn flush(&mut self) -> Result<(), RenderError> {
            Ok(())
        }
    }

    impl Renderer for ClearCountingRenderer {
        type TargetState = ();
        fn route(&self, _: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
            Ok(RenderRoute::Native)
        }
        fn submit(&mut self, _: &PreparedDraw<'_>) -> Result<(), RenderError> {
            Ok(())
        }
        fn flush(&mut self) -> Result<(), RenderError> {
            Ok(())
        }
    }

    let mut app = App::headless(64, 64);
    let main = app.spawn_root().id();
    let top = app.spawn_top_layer().id();
    let _toast = attach_box(
        &mut app.world,
        top,
        Color::rgb(200, 40, 40),
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(4)),
            top: Dimension::Px(Fixed::from_int(4)),
            width: Dimension::Px(Fixed::from_int(20)),
            height: Dimension::Px(Fixed::from_int(12)),
            ..Default::default()
        },
    );
    app.render().unwrap();

    let viewport = Viewport::new(64, 64, Fixed::ONE);
    let snapshot = app.world.resource::<LayoutSnapshot>().expect("snapshot");
    let requests = prepare_paint_requests(&app.world).unwrap();
    let mut spy = ClearCountingRenderer { clears: 0 };
    let mut paint_scratch = PaintWalkScratch::new();
    render_regions_cached(
        &app.world,
        snapshot,
        &[PhysicalRect::new(4, 4, 20, 12).unwrap()],
        &viewport,
        &mut spy,
        &requests,
        Color::rgba(0, 0, 0, 0),
        &mut paint_scratch,
    )
    .unwrap();
    assert_eq!(
        spy.clears, 0,
        "opaque Main beneath Top toast must skip redundant renderer.clear"
    );

    // Once Main is hidden, the stage no longer has an opaque full-rect cover -> must clear.
    app.world.insert(main, Hidden);
    app.world.invalidate(main);
    app.render().unwrap();
    let snapshot = app.world.resource::<LayoutSnapshot>().expect("snapshot");
    let requests = prepare_paint_requests(&app.world).unwrap();
    let mut spy2 = ClearCountingRenderer { clears: 0 };
    render_regions_cached(
        &app.world,
        snapshot,
        &[PhysicalRect::new(4, 4, 20, 12).unwrap()],
        &viewport,
        &mut spy2,
        &requests,
        app.theme().resolve(crate::ui::theme::ColorToken::Surface),
        &mut paint_scratch,
    )
    .unwrap();
    assert_eq!(
        spy2.clears, 1,
        "hidden Main without opaque Bottom must clear dirty region to Surface"
    );
}
