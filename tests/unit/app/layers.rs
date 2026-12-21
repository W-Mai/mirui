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
    assert!(!layers.has_extra_layers());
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

    // Clearing System reveals Top (blue) at (30, 30); clearing Top reveals Main (red).
    app.clear_layer(AppLayer::System);
    let tex2 = app
        .snapshot()
        .expect("snapshot after clearing System")
        .expect("frame");
    assert_eq!(
        tex2.read_pixels().unwrap().get_pixel(30, 30),
        Color::rgb(0, 0, 230)
    );

    app.clear_layer(AppLayer::Top);
    let tex3 = app
        .snapshot()
        .expect("snapshot after clearing Top")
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
