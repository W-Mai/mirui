use super::*;
use crate::app::App;
use crate::ecs::Entity;
use crate::input::feedback::{OverlayCursor, OverlayRotary};
use crate::ui::view::ViewRegistry;
use crate::ui::{Children, WidgetRoot};

type TestSurface = crate::surface::framebuf::FramebufSurface<crate::app::HeadlessFlush>;

fn make_app() -> App<TestSurface> {
    let mut app = crate::app::App::headless(64, 64);
    app.with_widget(crate::ui::widgets::text::view());
    app
}

fn child_with<C: 'static>(world: &World, root: Entity) -> Option<Entity> {
    let children = world.get::<Children>(root)?;
    children
        .0
        .iter()
        .copied()
        .find(|e| world.get::<C>(*e).is_some())
}

#[test]
fn build_inserts_resources_and_views() {
    let mut app = make_app();
    app.add_plugin(InputFeedbackPlugin::new());

    assert!(app.world.resource::<InputFeedback>().is_some());
    assert!(app.world.resource::<InputFeedbackInput>().is_some());
    let reg = app.world.resource::<ViewRegistry>().unwrap();
    let names: alloc::vec::Vec<&str> = reg.iter().map(|v| v.name()).collect();
    assert!(names.contains(&"input_feedback_cursor"));
    assert!(names.contains(&"input_feedback_rotary"));
}

#[test]
fn overlay_views_have_priority_above_builtin_widgets() {
    let mut app = make_app();
    app.add_plugin(InputFeedbackPlugin::new());
    let reg = app.world.resource::<ViewRegistry>().unwrap();
    // Built-in widgets cap at priority 80 (Text). Overlays must come last.
    let names: alloc::vec::Vec<&str> = reg.paint_iter().map(|v| v.name()).collect();
    let cursor_idx = names
        .iter()
        .position(|n| *n == "input_feedback_cursor")
        .unwrap();
    let rotary_idx = names
        .iter()
        .position(|n| *n == "input_feedback_rotary")
        .unwrap();
    let text_idx = names.iter().position(|n| *n == "Text").unwrap();
    assert!(cursor_idx > text_idx);
    assert!(rotary_idx > text_idx);
}

#[test]
fn pre_render_lazy_spawns_rotary_after_root_set() {
    let mut app = make_app();
    let root = app.world.spawn_empty();
    app.world.insert(root, crate::ui::Widget::default());
    app.world.insert(root, crate::ui::Style::default());
    app.world.insert_resource(WidgetRoot(root));
    app.add_plugin(InputFeedbackPlugin::new());
    // build() runs immediately on add_plugin, but plugin's pre_render hasn't
    // fired yet because no render frame happened.
    assert!(child_with::<OverlayRotary>(&app.world, root).is_none());

    let mut plugin = InputFeedbackPlugin::new();
    plugin.ensure_rotary_spawned(&mut app.world);

    assert!(child_with::<OverlayRotary>(&app.world, root).is_some());
}

#[test]
fn cursor_overlay_not_eagerly_spawned() {
    // Cursor entity must wait for first PointerCursor; otherwise the
    // ESP rotary-only path leaks an unused entity into every frame.
    let mut app = make_app();
    let root = app.world.spawn_empty();
    app.world.insert(root, crate::ui::Widget::default());
    app.world.insert(root, crate::ui::Style::default());
    app.world.insert_resource(WidgetRoot(root));
    app.add_plugin(InputFeedbackPlugin::new());
    let mut plugin = InputFeedbackPlugin::new();
    plugin.ensure_rotary_spawned(&mut app.world);

    assert!(child_with::<OverlayCursor>(&app.world, root).is_none());
}

#[test]
fn pre_render_without_input_feedback_resource_spawns_nothing() {
    let mut app = make_app();
    let root = app.spawn_root().id();
    let before = app.world.live_entity_count();

    let mut plugin = InputFeedbackPlugin::new();
    for _ in 0..3 {
        plugin.ensure_rotary_spawned(&mut app.world);
    }

    assert_eq!(app.world.live_entity_count(), before);
    assert!(child_with::<OverlayRotary>(&app.world, root).is_none());
}

#[test]
fn overlay_cursor_hits_paints_above_top_preserves_order_and_survives_root_despawn() {
    use crate::app::AppLayer;
    use crate::input::event::input::{InputEvent, PointerKind};
    use crate::input::feedback::CursorFeedbackMode;
    use crate::types::{Color, Dimension, Fixed};
    use crate::ui::builder::WidgetBuilder;
    use crate::ui::layout::{LayoutStyle, Position};
    use crate::ui::{HitTarget, Parent};

    let mut app = make_app();
    app.add_plugin(InputFeedbackPlugin::new());
    app.world
        .resource_mut::<InputFeedback>()
        .unwrap()
        .cursor
        .mode = CursorFeedbackMode::Dot;

    let main = app.spawn_root().bg_color(Color::rgb(20, 20, 20)).id();
    // Start in 1-layer mode and establish both rotary + cursor overlays.
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(32),
        y: Fixed::from_int(32),
    });
    app.step();

    let initial_fb = app.world.resource::<InputFeedback>().copied().unwrap();
    let rotary_id = initial_fb.rotary.entity.expect("rotary spawned");
    let cursor_id = initial_fb.cursor.entity.expect("cursor spawned");

    let assert_tail_order = |world: &World, parent: Entity| {
        assert_eq!(world.get::<Parent>(rotary_id).map(|p| p.0), Some(parent));
        assert_eq!(world.get::<Parent>(cursor_id).map(|p| p.0), Some(parent));
        let children = &world.get::<Children>(parent).unwrap().0;
        let n = children.len();
        assert!(n >= 2);
        assert_eq!(&children[n - 2..], &[rotary_id, cursor_id]);
    };
    assert_tail_order(&app.world, main);

    // 1 -> 2 layers: overlays atomically migrate to stage in [rotary, cursor] order.
    let top = app.spawn_top_layer().id();
    let modal = WidgetBuilder::new(&mut app.world)
        .bg_color(Color::rgb(200, 30, 30))
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::ZERO),
            top: Dimension::Px(Fixed::ZERO),
            width: Dimension::Px(Fixed::from_int(64)),
            height: Dimension::Px(Fixed::from_int(64)),
            ..Default::default()
        })
        .id();
    app.world.insert(modal, HitTarget);
    WidgetBuilder::from_entity(&mut app.world, top).child(modal);

    let stage = AppLayers::render_root_in(&app.world).expect("multi-layer stage");
    assert_tail_order(&app.world, stage);

    // 2 -> 3 layers: System added while overlays stay strictly at [rotary, cursor] tail.
    let _sys = app.spawn_layer(AppLayer::System).id();
    assert_tail_order(&app.world, stage);

    // Step 1 lays out the new Top/System layers and rebuilds HitTestGeometry;
    // Step 2 updates cursor visual against the new geometry without moving the pointer.
    app.step();
    app.step();
    let fb = app.world.resource::<InputFeedback>().copied().unwrap();
    assert_eq!(fb.cursor.current.target, Some(modal));

    // Cursor dot (PRIMARY blue blended at opa=220) must paint OVER the opaque red Top modal.
    let snap = app.snapshot().unwrap().unwrap();
    let px = snap.read_pixels().unwrap();
    let bg_pixel = px.get_pixel(4, 4);
    let cursor_pixel = px.get_pixel(32, 32);
    assert_eq!(bg_pixel, Color::rgb(200, 30, 30));
    assert!(
        cursor_pixel.b > 180 && cursor_pixel != bg_pixel,
        "cursor must be visible above opaque Top modal, got {cursor_pixel:?}"
    );

    // 3 -> 1 layer: detaching System & Top migrates overlays atomically back to Main.
    app.despawn_layer(AppLayer::System);
    app.despawn_layer(AppLayer::Top);
    assert_tail_order(&app.world, main);

    // Despawning Main + spawning replacement preserves the exact same live overlay
    // entities and renders cursor immediately on snapshot() without extra steps.
    assert!(app.despawn_root());
    assert!(app.world.is_alive(rotary_id));
    assert!(app.world.is_alive(cursor_id));
    assert!(app.world.get::<Parent>(rotary_id).is_none());
    assert!(app.world.get::<Parent>(cursor_id).is_none());

    let replacement = app.spawn_root().bg_color(Color::rgb(20, 20, 20)).id();
    assert_tail_order(&app.world, replacement);
    let snap2 = app.snapshot().unwrap().unwrap();
    let cursor_after = snap2.read_pixels().unwrap().get_pixel(32, 32);
    assert!(
        cursor_after.b > 180,
        "cursor must remain visible immediately after despawn_root + spawn_root, got {cursor_after:?}"
    );
    let fb_final = app.world.resource::<InputFeedback>().copied().unwrap();
    assert_eq!(fb_final.rotary.entity, Some(rotary_id));
    assert_eq!(fb_final.cursor.entity, Some(cursor_id));
}

#[test]
fn magnetic_cursor_updates_target_when_top_modal_opens_without_pointer_move() {
    use crate::input::event::input::{InputEvent, PointerKind};
    use crate::input::feedback::CursorFeedbackMode;
    use crate::types::{Color, Dimension, Fixed, Rect};
    use crate::ui::HitTarget;
    use crate::ui::builder::WidgetBuilder;
    use crate::ui::layout::{LayoutStyle, Position};

    let mut app = make_app();
    app.add_plugin(InputFeedbackPlugin::new());
    app.world
        .resource_mut::<InputFeedback>()
        .unwrap()
        .cursor
        .mode = CursorFeedbackMode::MagneticRect;

    let main = app.spawn_root().id();
    let bg_btn = WidgetBuilder::new(&mut app.world)
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(0)),
            top: Dimension::Px(Fixed::from_int(0)),
            width: Dimension::Px(Fixed::from_int(64)),
            height: Dimension::Px(Fixed::from_int(64)),
            ..Default::default()
        })
        .id();
    app.world.insert(bg_btn, HitTarget);
    WidgetBuilder::from_entity(&mut app.world, main).child(bg_btn);

    // Park pointer at (30, 30) over bg_btn and settle.
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(30),
        y: Fixed::from_int(30),
    });
    app.step();
    assert_eq!(
        app.world
            .resource::<InputFeedback>()
            .unwrap()
            .cursor
            .current
            .target,
        Some(bg_btn)
    );

    // Open a Top modal covering (20..50, 20..50) WITHOUT moving the pointer.
    let top = app.spawn_top_layer().id();
    let modal_btn = WidgetBuilder::new(&mut app.world)
        .bg_color(Color::rgb(120, 40, 180))
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(20)),
            top: Dimension::Px(Fixed::from_int(20)),
            width: Dimension::Px(Fixed::from_int(30)),
            height: Dimension::Px(Fixed::from_int(30)),
            ..Default::default()
        })
        .id();
    app.world.insert(modal_btn, HitTarget);
    WidgetBuilder::from_entity(&mut app.world, top).child(modal_btn);

    // Step renders the new Top layer (rebuilding HitTestGeometry and bumping its
    // revision); the next step's cursor_feedback_system picks up modal_btn with
    // zero pointer movement.
    app.step();
    app.step();
    let current = app
        .world
        .resource::<InputFeedback>()
        .unwrap()
        .cursor
        .current;
    assert_eq!(current.target, Some(modal_btn));
    assert_eq!(current.target_rect, Some(Rect::new(20, 20, 30, 30)));
}
