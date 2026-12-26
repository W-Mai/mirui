use super::*;
use crate::app::App;
use crate::prelude::*;
use crate::ui::widgets::WidgetTransform;

type TestApp = App<crate::surface::framebuf::FramebufSurface<fn(&[u8], PhysicalRect)>>;

fn pixel_at(app: &mut TestApp, x: i32, y: i32) -> [u8; 4] {
    let snap = app.snapshot().unwrap().unwrap();
    let view = snap.pixels().unwrap().unwrap();
    let offset = y as usize * view.stride() + x as usize * 4;
    let bytes = view.bytes();
    [
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ]
}

#[test]
fn canvas_draws_primitives_clips_to_bounds_and_reuses_capacity() {
    let mut app = App::headless(80, 60);
    let root = app.spawn_root().bg_color(Color::rgb(10, 10, 10)).id();
    app.compose(root, |cx| {
        ui! {
            Column (padding: 10, width: Dimension::FULL, height: Dimension::FULL) {
                Canvas (id: "c", width: 40, height: 30)
            }
        };
    });

    let entity = app.world.find_by_id("c").expect("canvas entity");
    {
        let canvas = app.world.get_mut::<Canvas>(entity).expect("Canvas");
        canvas.fill_rect(0, 0, 40, 30, Color::rgb(20, 40, 60));
        canvas.fill_rounded_rect(4, 4, 12, 10, 3, Color::rgb(220, 80, 60));
        canvas.stroke_rect(2, 2, 36, 26, 2, 1, Color::rgb(200, 200, 200));
        // Intentionally extends beyond the 40x30 Canvas right/bottom edges to verify clipping.
        canvas.fill_circle(38, 28, 14, Color::rgb(40, 220, 90));
        canvas.stroke_circle(16, 18, 6, 1, Color::rgb(240, 220, 60));
        canvas.line(0, 0, 39, 29, 1, Color::rgb(255, 255, 255));
        canvas.arc(20, 15, 8, 0, 180, 2, Color::rgb(90, 160, 255));
    }

    let cap_before = app.world.get::<Canvas>(entity).unwrap().ops.capacity();
    assert_eq!(app.world.get::<Canvas>(entity).unwrap().ops.len(), 7);
    app.step();

    // Inside canvas (10..50, 10..40): top-left rect fill is visible; near bottom-right green circle is visible.
    let inside_green = pixel_at(&mut app, 48, 38);
    assert!(
        inside_green[1] > 180,
        "expected green inside canvas, got {inside_green:?}"
    );

    // Outside canvas bounds (x = 54, y = 38): must remain root background (10, 10, 10), not green bleed!
    let outside = pixel_at(&mut app, 54, 38);
    assert_eq!(
        outside,
        [10, 10, 10, 255],
        "canvas primitive must clip cleanly to widget bounds"
    );

    // Clear + repopulate reuses Vec capacity with zero reallocation.
    {
        let canvas = app.world.get_mut::<Canvas>(entity).unwrap();
        canvas.clear();
        assert_eq!(canvas.ops.capacity(), cap_before);
        canvas.fill_rect(0, 0, 40, 30, Color::rgb(20, 40, 60));
        assert_eq!(canvas.ops.capacity(), cap_before);
    }
}

#[test]
fn canvas_respects_widget_transform() {
    let mut app = App::headless(80, 60);
    let root = app.spawn_root().bg_color(Color::rgb(0, 0, 0)).id();
    app.compose(root, |cx| {
        ui! {
            Canvas (id: "moved", width: 20, height: 20) [
                WidgetTransform(crate::types::Transform::translate(
                    Fixed::from_int(30),
                    Fixed::from_int(15),
                )),
            ]
        };
    });

    let entity = app.world.find_by_id("moved").unwrap();
    app.world
        .get_mut::<Canvas>(entity)
        .unwrap()
        .fill_rect(0, 0, 20, 20, Color::rgb(250, 40, 40));
    app.step();

    // Untransformed origin (5, 5) stays black; translated interior (40, 25) is red.
    assert_eq!(pixel_at(&mut app, 5, 5), [0, 0, 0, 255]);
    assert_eq!(pixel_at(&mut app, 40, 25), [250, 40, 40, 255]);
}

#[test]
fn canvas_view_box_scales_centers_and_strokes_isotropically_on_gui() {
    let mut app = App::headless(120, 60);
    let root = app.spawn_root().bg_color(Color::rgb(0, 0, 0)).id();
    app.compose(root, |cx| {
        ui! {
            Canvas (id: "vb", width: 120, height: 50, view_box: (240, 100))
        };
    });

    let entity = app.world.find_by_id("vb").unwrap();
    {
        let canvas = app.world.get_mut::<Canvas>(entity).unwrap();
        // Scale is 0.5x -> circle center (60, 25), radius 20 px; stroke width 10 -> 5 px.
        canvas.fill_circle(120, 50, 40, Color::rgb(40, 120, 240));
        canvas.stroke_circle(120, 50, 40, 10, Color::rgb(255, 220, 60));
    }
    app.step();

    // Center (60, 25) must be solid blue fill (NOT overwritten by an unscaled 10px stroke).
    let center = pixel_at(&mut app, 60, 25);
    assert!(
        center[2] > 200 && center[0] < 80,
        "center must be blue fill, got {center:?}"
    );
    // Outer ring at top (60, 7) and right (78, 25) must be yellow stroke; outside (60, 2) black.
    let top_ring = pixel_at(&mut app, 60, 7);
    let right_ring = pixel_at(&mut app, 78, 25);
    assert!(
        top_ring[0] > 200 && top_ring[1] > 180,
        "top stroke ring must be yellow, got {top_ring:?}"
    );
    assert!(
        right_ring[0] > 200 && right_ring[1] > 180,
        "right stroke ring must be yellow, got {right_ring:?}"
    );
    assert_eq!(pixel_at(&mut app, 60, 2), [0, 0, 0, 255]);
    assert_eq!(pixel_at(&mut app, 83, 25), [0, 0, 0, 255]);
}
