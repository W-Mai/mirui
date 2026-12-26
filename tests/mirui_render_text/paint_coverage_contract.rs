use mirui::prelude::*;
use mirui::surface::FramebufferAccess;

use mirui_test_support::alloc_track as tracking_allocator;

#[model]
struct Frame {
    #[observe]
    x: Fixed,
    #[observe]
    y: Fixed,
    #[observe]
    stroke: Fixed,
}

#[model]
impl Frame {
    fn change(&mut self, x: Fixed, y: Fixed, stroke: Fixed) {
        self.x = x;
        self.y = y;
        self.stroke = stroke;
    }
}

#[compose]
fn panel(frame: model!(Frame), radius: Fixed) {
    ui! {
        View (grow: 1.0) {
            View (
                position: Position::Absolute,
                left: ${ frame.x() },
                top: ${ frame.y() },
                width: 120,
                height: 70,
                border_color: Color::rgb(40, 200, 110),
                border_width: ${ frame.stroke() },
                border_radius: radius
            )
        }
    };
}

#[test]
fn single_border_retains_precise_coverage_across_queries_and_style_changes() {
    for scale in [0.5, 1.0, 1.5, 2.0] {
        for radius in [0.0, 8.0] {
            render_border_sequence(radius, scale, false);
            render_border_sequence(radius, scale, true);
        }
    }
}

#[compose]
fn following_panel(frame: model!(Frame), radius: Fixed) {
    ui! {
        View (grow: 1.0) {
            View (
                id: "source",
                position: Position::Absolute,
                left: ${ frame.x() },
                top: ${ frame.y() },
                width: 120,
                height: 70
            )
            View (
                border_color: Color::rgba(40, 200, 110, 150),
                border_width: ${ frame.stroke() },
                border_radius: radius
            ) [
                mirui::ui::widgets::FollowBounds::new(id("source")),
            ]
        }
    };
}

fn render_border_sequence(radius: f32, scale: f32, follow: bool) {
    let surface = mirui::surface::framebuf::FramebufSurface::builder(
        (160.0 * scale) as u16,
        (120.0 * scale) as u16,
        |_, _| {},
    )
    .scale(scale.into())
    .build();
    let mut app = App::new(surface);
    let root = app.spawn_root().id();
    let frame = app
        .add_model(Frame {
            x: 10.into(),
            y: 10.into(),
            stroke: 2.into(),
        })
        .finish();
    if follow {
        app.compose(root, following_panel(frame.clone(), radius.into()));
    } else {
        app.compose(root, panel(frame.clone(), radius.into()));
    }
    app.render().unwrap();
    for (x, y, stroke) in [
        (11.0, 10.0, 2.0),
        (11.0, 11.0, 2.0),
        (11.5, 11.25, 3.5),
        (12.25, 12.5, 2.25),
        (11.0, 10.0, 0.0),
        (10.0, 10.0, 2.0),
    ] {
        frame.change(x.into(), y.into(), stroke.into());
        let plan = app.dirty_regions().unwrap();
        if x == 11.0 && radius == 0.0 && stroke == 2.0 && scale == 1.0 {
            assert!(plan.rects.len() <= 4, "{:?}", plan.rects);
            let area: i32 = plan.rects.iter().map(|r| r.w.to_int() * r.h.to_int()).sum();
            assert!(area < 1520, "{area}: {:?}", plan.rects);
        }
        for (index, rect) in plan.rects.iter().enumerate() {
            assert!(
                plan.rects[index + 1..]
                    .iter()
                    .all(|other| rect.intersect(other).is_none())
            );
        }
        app.dirty_regions().unwrap();
        app.render_dirty().unwrap();
        let partial = app
            .backend
            .framebuffer()
            .read_pixels()
            .expect("read pixels")
            .bytes()
            .to_vec();
        app.render().unwrap();
        assert!(
            partial
                == app
                    .backend
                    .framebuffer()
                    .read_pixels()
                    .expect("read pixels")
                    .bytes(),
            "x={x} y={y} stroke={stroke} radius={radius} scale={scale} follow={follow}"
        );
    }
    frame.change(30.into(), 20.into(), 8.into());
    app.dirty_regions().unwrap();
    frame.change(10.into(), 10.into(), 0.into());
    app.render_dirty().unwrap();
    let partial = app
        .backend
        .framebuffer()
        .read_pixels()
        .expect("read pixels")
        .bytes()
        .to_vec();
    app.render().unwrap();
    assert!(
        partial
            == app
                .backend
                .framebuffer()
                .read_pixels()
                .expect("read pixels")
                .bytes()
    );
}

#[test]
fn unchanged_structure_reuses_coverage_and_region_storage() {
    let mut app = App::headless(160, 120);
    let root = app.spawn_root().id();
    let frame = app
        .add_model(Frame {
            x: 10.into(),
            y: 10.into(),
            stroke: 2.into(),
        })
        .finish();
    app.compose(root, panel(frame.clone(), Fixed::ZERO));
    app.render().unwrap();
    frame.change(11.into(), 10.into(), 2.into());
    app.render_dirty().unwrap();
    let allocations = tracking_allocator::tracked_allocations(|| {
        for index in 0..16 {
            frame.change((10 + index % 2).into(), 10.into(), 2.into());
            app.dirty_regions().unwrap();
            app.render_dirty().unwrap();
        }
    });
    assert_eq!(allocations, 0);
}

#[test]
fn outline_and_focus_ring_paint_over_leaf_occluded_container_3d_and_offscreen() {
    use mirui::input::event::focus::{FocusState, Focusable};
    use mirui::types::Transform3D;
    use mirui::ui::widgets::WidgetTransform3D;
    use mirui::ui::{OffscreenRender, Outline, Theme};

    let mut app = App::headless(120, 80);
    app.world.insert_resource(Theme::dark());
    let focus_color = app
        .world
        .resource::<Theme>()
        .unwrap()
        .resolve(ColorToken::Primary);
    let outline_color = Color::rgb(240, 40, 200);
    let child_fill = Color::rgb(20, 180, 60);
    let root = app.spawn_root().id();

    app.compose(root, move |cx| {
        ui! {
            View (grow: 1.0, bg_color: Color::rgb(0, 0, 0)) {
                // 1. Container with opaque full-bleed child (`occluded_by_child == true`) + Outline + Focusable
                View (
                    id: "parent",
                    position: Position::Absolute,
                    left: 4,
                    top: 4,
                    width: 24,
                    height: 20,
                    outline: (outline_color, 2)
                ) [
                    Focusable,
                ] {
                    View (width: 24, height: 20, bg_color: child_fill)
                }
                // 2. Leaf widget with bg_color + Outline
                View (
                    id: "leaf",
                    position: Position::Absolute,
                    left: 36,
                    top: 4,
                    width: 20,
                    height: 20,
                    bg_color: child_fill,
                    outline: (outline_color, 2)
                )
                // 3. OffscreenRender container with opaque child + Outline
                View (
                    id: "offscreen",
                    position: Position::Absolute,
                    left: 64,
                    top: 4,
                    width: 20,
                    height: 20,
                    outline: (outline_color, 2)
                ) [
                    OffscreenRender::new(),
                ] {
                    View (width: 20, height: 20, bg_color: child_fill)
                }
                // 4. 3D projective widget with Outline
                View (
                    id: "proj",
                    position: Position::Absolute,
                    left: 92,
                    top: 4,
                    width: 20,
                    height: 20,
                    bg_color: child_fill,
                    outline: (outline_color, 2)
                ) [
                    WidgetTransform3D(Transform3D::translate(Fixed::ZERO, Fixed::from_int(2))),
                ]
            }
        }
    });

    let px_at = |bytes: &[u8], x: usize, y: usize| -> Color {
        let off = (y * 120 + x) * 4;
        Color::rgba(bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3])
    };

    app.render().unwrap();
    {
        let fb = app.backend.framebuffer();
        let pixels = fb.read_pixels().expect("read pixels");
        let b = pixels.bytes();
        // Parent outline paints OVER opaque child at edge (4, 4), interior (12, 12) stays child_fill.
        assert_eq!(px_at(b, 4, 4), outline_color);
        assert_eq!(px_at(b, 12, 12), child_fill);
        // Leaf outline paints OVER leaf bg at edge (36, 4), interior (46, 12) stays child_fill.
        assert_eq!(px_at(b, 36, 4), outline_color);
        assert_eq!(px_at(b, 46, 12), child_fill);
        // Offscreen subtree captures post-children outline over opaque child at (64, 4).
        assert_eq!(px_at(b, 64, 4), outline_color);
        assert_eq!(px_at(b, 74, 12), child_fill);
        // 3D projective widget renders outline cleanly without validation failure.
        assert_eq!(px_at(b, 92, 6), outline_color);
    }

    // Focus parent: focused_ring overrides Outline; blur restores Outline.
    let parent = app.world.find_by_id("parent").unwrap();
    app.world.insert_resource(FocusState {
        focused: Some(parent),
        ..FocusState::default()
    });
    app.world.invalidate_visual(parent);
    app.render().unwrap();
    {
        let fb = app.backend.framebuffer();
        let pixels = fb.read_pixels().expect("read pixels");
        let b = pixels.bytes();
        assert_eq!(px_at(b, 4, 4), focus_color);
        assert_eq!(px_at(b, 12, 12), child_fill);
    }

    app.world.insert_resource(FocusState::default());
    app.world.invalidate_visual(parent);
    app.render().unwrap();
    {
        let fb = app.backend.framebuffer();
        let pixels = fb.read_pixels().expect("read pixels");
        let b = pixels.bytes();
        assert_eq!(px_at(b, 4, 4), outline_color);
    }
    assert!(app.world.get::<Outline>(parent).is_some());
}
