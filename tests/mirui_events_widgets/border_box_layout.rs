use mirui::core::reactive::Signal;
use mirui::input::event::input::{InputEvent, PointerKind};
use mirui::input::event::scroll::{ScrollBounds, ScrollOffset};
use mirui::prelude::*;
use mirui::surface::{FramebufferAccess, PointerButton};
use mirui::types::{Color, Dimension, Fixed, Rect};
use mirui::ui::layout::{AlignItems, FlexWrap, Position};
#[cfg(feature = "tui")]
use mirui::ui::widgets::TextEditing;
use mirui::ui::widgets::{FollowBounds, ProgressBar, Slider, TabBar};
use mirui::ui::{ComputedRect, Outline};

#[test]
fn border_width_acts_as_css_border_box_inset_for_flow_wrap_and_empty_auto_views() {
    let mut app = App::headless(160, 120);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (gap: 4, align: AlignItems::FlexStart) {
                // Fixed-size bordered container with padding + growing child
                View (
                    id: "fixed_parent",
                    width: 60,
                    height: 40,
                    padding: 4,
                    border: (ColorToken::Outline, 2)
                ) {
                    View (id: "grow_child", width: Dimension::FULL, height: Dimension::FULL)
                }
                // Auto-sized bordered container around 20x10 leaf
                Row (align: AlignItems::Center) {
                    View (
                        id: "auto_parent",
                        padding: 4,
                        border: (ColorToken::Outline, 2)
                    ) {
                        View (id: "auto_child", width: 20, height: 10)
                    }
                }
                // Empty Auto-sized bordered container must remain 0x0 (never 4x4)
                Row (align: AlignItems::Center) {
                    View (id: "empty_auto", border: (ColorToken::Outline, 2))
                }
                // Wrapping Row: 28 - 4 (border) = 24 inner width < 13 + 13 = 26 -> wraps
                Row (
                    id: "wrap_row",
                    width: 28,
                    wrap: FlexWrap::Wrap,
                    border: (ColorToken::Outline, 2)
                ) {
                    View (id: "w1", width: 13, height: 6)
                    View (id: "w2", width: 13, height: 6)
                }
            }
        }
    });
    app.render().unwrap();

    let fixed_p = app
        .world
        .get::<ComputedRect>(app.world.find_by_id("fixed_parent").unwrap())
        .unwrap()
        .0;
    let grow_c = app
        .world
        .get::<ComputedRect>(app.world.find_by_id("grow_child").unwrap())
        .unwrap()
        .0;
    assert_eq!(fixed_p.w, Fixed::from_int(60));
    assert_eq!(fixed_p.h, Fixed::from_int(40));
    assert_eq!(grow_c.x, fixed_p.x + Fixed::from_int(6));
    assert_eq!(grow_c.y, fixed_p.y + Fixed::from_int(6));
    assert_eq!(grow_c.w, Fixed::from_int(48));
    assert_eq!(grow_c.h, Fixed::from_int(28));

    let auto_p = app
        .world
        .get::<ComputedRect>(app.world.find_by_id("auto_parent").unwrap())
        .unwrap()
        .0;
    assert_eq!(auto_p.w, Fixed::from_int(32));
    assert_eq!(auto_p.h, Fixed::from_int(22));

    let empty = app
        .world
        .get::<ComputedRect>(app.world.find_by_id("empty_auto").unwrap())
        .unwrap()
        .0;
    assert_eq!(empty.w, Fixed::ZERO);
    assert_eq!(empty.h, Fixed::ZERO);

    let wrap_row = app
        .world
        .get::<ComputedRect>(app.world.find_by_id("wrap_row").unwrap())
        .unwrap()
        .0;
    let w1 = app
        .world
        .get::<ComputedRect>(app.world.find_by_id("w1").unwrap())
        .unwrap()
        .0;
    let w2 = app
        .world
        .get::<ComputedRect>(app.world.find_by_id("w2").unwrap())
        .unwrap()
        .0;
    assert_eq!(wrap_row.w, Fixed::from_int(28));
    assert_eq!(wrap_row.h, Fixed::from_int(16));
    assert_eq!(w1.y, wrap_row.y + Fixed::from_int(2));
    assert_eq!(w2.y, wrap_row.y + Fixed::from_int(8));
}

#[test]
fn absolute_children_and_follow_bounds_use_padding_box_and_converge() {
    let mut app = App::headless(120, 80);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            View (
                id: "parent",
                position: Position::Absolute,
                left: 10,
                top: 10,
                width: 60,
                height: 40,
                padding: 4,
                border: (ColorToken::Outline, 3)
            ) {
                View (
                    id: "abs_full",
                    position: Position::Absolute,
                    left: 0,
                    top: 0,
                    width: Dimension::FULL,
                    height: Dimension::FULL
                )
                View (id: "target", width: 20, height: 12, bg_color: Color::rgb(40, 120, 220))
                View (
                    id: "follower",
                    outline: (Color::rgb(240, 200, 40), 2)
                ) [
                    FollowBounds::new(id("target")),
                ]
            }
        }
    });
    app.render().unwrap();

    let abs_rect = app
        .world
        .get::<ComputedRect>(app.world.find_by_id("abs_full").unwrap())
        .unwrap()
        .0;
    assert_eq!(abs_rect, Rect::new(13, 13, 54, 34));

    let target_rect = app
        .world
        .get::<ComputedRect>(app.world.find_by_id("target").unwrap())
        .unwrap()
        .0;
    let follower_rect = app
        .world
        .get::<ComputedRect>(app.world.find_by_id("follower").unwrap())
        .unwrap()
        .0;
    assert_eq!(target_rect, Rect::new(17, 17, 20, 12));
    assert_eq!(follower_rect, target_rect);

    // Dirty render after convergence must match full render bit-for-bit.
    app.render_dirty().unwrap();
    let dirty_bytes = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    app.render().unwrap();
    let full_bytes = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    assert_eq!(dirty_bytes, full_bytes);
}

#[test]
fn absolute_auto_container_hugs_children_within_parent_bounds() {
    let mut app = App::headless(160, 120);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            View (width: 120, height: 80, border: (ColorToken::Outline, 2)) {
                Column (
                    id: "popup",
                    position: Position::Absolute,
                    left: 8,
                    top: 6,
                    padding: 4,
                    border: (ColorToken::Outline, 2),
                    gap: 2
                ) {
                    View (width: 30, height: 10)
                    View (width: 40, height: 12)
                }
            }
        }
    });
    app.render().unwrap();

    let popup = app
        .world
        .get::<ComputedRect>(app.world.find_by_id("popup").unwrap())
        .unwrap()
        .0;
    // x = 2 (parent border) + 8 = 10, y = 2 + 6 = 8
    // w = 40 + 8 (padding) + 4 (border) = 52
    // h = 10 + 2 + 12 + 8 (padding) + 4 (border) = 36
    assert_eq!(popup, Rect::new(10, 8, 52, 36));
}

#[test]
fn dynamic_border_width_change_invalidates_layout_snapshot_fast_paths() {
    let mut app = App::headless(100, 80);
    let root = app.spawn_root().id();
    let bw = Signal::new(0_i32);
    let read_bw = bw.clone();
    app.compose(root, move |cx| {
        ui! {
            View (
                id: "box",
                width: 60,
                height: 40,
                border_color: ColorToken::Outline,
                border_width: ${ read_bw.get() }
            ) {
                View (id: "child", width: Dimension::FULL, height: Dimension::FULL)
            }
        }
    });
    app.render().unwrap();
    let child = app.world.find_by_id("child").unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(child).unwrap().0,
        Rect::new(0, 0, 60, 40)
    );

    bw.set(4);
    app.render_dirty().unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(child).unwrap().0,
        Rect::new(4, 4, 52, 32)
    );

    bw.set(1);
    app.render_dirty().unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(child).unwrap().0,
        Rect::new(1, 1, 58, 38)
    );
}

#[test]
fn scroll_bounds_clip_and_ancestor_outline_self_blit_stay_exact() {
    let mut app = App::headless(100, 80);
    let root = app.spawn_root().id();
    let border_col = Color::rgb(220, 40, 40);
    let outline_col = Color::rgb(40, 220, 220);
    let child_col = Color::rgb(30, 60, 180);

    app.compose(root, move |cx| {
        ui! {
            View (
                id: "outer_outlined",
                width: 48,
                height: 32,
                outline: (outline_col, 2)
            ) {
                Scroll (
                    id: "scroller",
                    width: 40,
                    height: 24,
                    border: (border_col, 2)
                ) {
                    View (width: 50, height: 40, bg_color: child_col)
                }
            }
        }
    });
    app.render().unwrap();

    let scroller = app.world.find_by_id("scroller").unwrap();
    let bounds = app.world.get::<ScrollBounds>(scroller).unwrap();
    assert_eq!(bounds.viewport_width, Fixed::from_int(36));
    assert_eq!(bounds.viewport_height, Fixed::from_int(20));
    assert_eq!(bounds.max_y, Fixed::from_int(20));

    // Parent outline & scroller border are never overwritten by clipped child pixels.
    {
        let fb = app.backend.framebuffer();
        let pixels = fb.read_pixels().unwrap();
        let b = pixels.bytes();
        let px = |x: usize, y: usize| {
            let o = (y * 100 + x) * 4;
            Color::rgba(b[o], b[o + 1], b[o + 2], b[o + 3])
        };
        assert_eq!(px(0, 0), outline_col);
        assert_eq!(px(3, 3), child_col);
    }

    // Scrolling under an outlined ancestor must match full render bit-for-bit (no smeared outline).
    let outer = app.world.find_by_id("outer_outlined").unwrap();
    assert!(app.world.has::<Outline>(outer));
    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(6);
    app.world.invalidate_visual(scroller);
    app.render_dirty().unwrap();
    let partial = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    app.render().unwrap();
    let full = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    assert_eq!(partial, full);
}

#[test]
fn bordered_controls_hit_test_inside_padding_rect() {
    let mut app = App::headless(160, 120);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (gap: 4, align: AlignItems::FlexStart) {
                Slider (
                    id: "slider",
                    width: 110,
                    height: 20,
                    border: (ColorToken::Outline, 5),
                    min: Fixed::ZERO,
                    max: Fixed::ONE,
                    value: Fixed::ZERO
                )
                ProgressBar (
                    id: "progress",
                    width: 110,
                    height: 20,
                    border: (ColorToken::Outline, 5),
                    value: Fixed::ZERO
                )
                TabBar (
                    id: "tabs",
                    width: 120,
                    height: 20,
                    border: (ColorToken::Outline, 10),
                    count: 2,
                    selected: 0
                )
            }
        }
    });
    app.render().unwrap();

    let tap = |app: &mut App<_>, x: i32, y: i32| {
        app.send_input(InputEvent::PointerDown {
            button: PointerButton::Primary,
            kind: PointerKind::Mouse,
            id: 1,
            x: Fixed::from_int(x),
            y: Fixed::from_int(y),
        });
        app.send_input(InputEvent::PointerUp {
            button: PointerButton::Primary,
            kind: PointerKind::Mouse,
            id: 1,
            x: Fixed::from_int(x),
            y: Fixed::from_int(y),
        });
    };

    let slider_e = app.world.find_by_id("slider").unwrap();
    let sr = app.world.get::<ComputedRect>(slider_e).unwrap().0;
    // padding_rect is x = 5..105 (w = 100); x = 55 -> ratio 0.5.
    tap(&mut app, 55, sr.y.to_int() + 10);
    assert_eq!(
        app.world.get::<Slider>(slider_e).unwrap().value,
        Fixed::HALF
    );

    let prog_e = app.world.find_by_id("progress").unwrap();
    let pr = app.world.get::<ComputedRect>(prog_e).unwrap().0;
    // padding_rect is x = 5..105 (w = 100); x = 30 -> value 0.25.
    tap(&mut app, 30, pr.y.to_int() + 10);
    assert_eq!(
        app.world.get::<ProgressBar>(prog_e).unwrap().value,
        Fixed::from_f32(0.25)
    );

    let tabs_e = app.world.find_by_id("tabs").unwrap();
    let tr = app.world.get::<ComputedRect>(tabs_e).unwrap().0;
    // padding_rect is x = 10..110 (w = 100); midpoint is 60; x = 62 -> tab 1.
    tap(&mut app, 62, tr.y.to_int() + 10);
    assert_eq!(app.world.get::<TabBar>(tabs_e).unwrap().selected, 1);
}

#[cfg(feature = "tui")]
#[test]
fn tui_boxed_text_input_auto_sizes_to_three_rows_and_preserves_border() {
    use mirui::surface::MemoryTuiSurface;

    let surface = MemoryTuiSurface::new(20, 6);
    let mut app = App::new(surface);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (align: AlignItems::FlexStart) {
                TextInput (id: "ed", width: 12, border: (ColorToken::Outline, 1))
            }
        }
    });
    let ed = app.world.find_by_id("ed").unwrap();
    app.world
        .get_mut::<TextEditing>(ed)
        .unwrap()
        .set_text("hello")
        .unwrap();
    app.render().unwrap();

    let rect = app.world.get::<ComputedRect>(ed).unwrap().0;
    assert_eq!(rect.h, Fixed::from_int(3));

    let plain = app.backend.to_plain_text();
    let lines: Vec<&str> = plain.lines().collect();
    assert!(lines[0].starts_with("┌──────────┐"), "row 0:\n{plain}");
    assert!(lines[1].starts_with("│hello     │"), "row 1:\n{plain}");
    assert!(lines[2].starts_with("└──────────┘"), "row 2:\n{plain}");
}

#[test]
fn controls_compute_line_height_default_intrinsics_in_gui_and_honor_overrides() {
    let mut app = App::headless(240, 220);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (gap: 4, align: AlignItems::FlexStart) {
                // Default 8x8 bitmap font (lh = 8, aspect = 1.0)
                Checkbox (id: "cb8")
                Switch (id: "sw8")
                // Standard 16px GUI font (lh = 16, aspect = 1.0)
                Column (gap: 4, align: AlignItems::FlexStart, font_size: 16) {
                    Checkbox (id: "cb")
                    Switch (id: "sw")
                    Slider (id: "sl")
                    ProgressBar (id: "pb")
                    Switch (id: "sw_bordered", border: (ColorToken::Outline, 2))
                    Switch (id: "sw_explicit", width: 56, height: 24)
                }
            }
        }
    });
    app.render().unwrap();

    let size_of = |name: &str| {
        let r = app
            .world
            .get::<ComputedRect>(app.world.find_by_id(name).unwrap())
            .unwrap()
            .0;
        (r.w, r.h)
    };
    assert_eq!(size_of("cb8"), (Fixed::from_int(8), Fixed::from_int(8)));
    assert_eq!(size_of("sw8"), (Fixed::from_int(20), Fixed::from_int(10)));
    assert_eq!(size_of("cb"), (Fixed::from_int(16), Fixed::from_int(16)));
    assert_eq!(size_of("sw"), (Fixed::from_int(40), Fixed::from_int(20)));
    assert_eq!(size_of("sl"), (Fixed::from_int(128), Fixed::from_int(16)));
    assert_eq!(size_of("pb"), (Fixed::from_int(128), Fixed::from_int(8)));
    assert_eq!(
        size_of("sw_bordered"),
        (Fixed::from_int(44), Fixed::from_int(24))
    );
    assert_eq!(
        size_of("sw_explicit"),
        (Fixed::from_int(56), Fixed::from_int(24))
    );
}

#[cfg(feature = "tui")]
#[test]
fn controls_compute_line_height_default_intrinsics_in_tui_native_and_virtual_px() {
    use mirui::surface::{CellMetrics, MemoryTuiSurface, TuiSurfaceBuilder};

    // Native 1x1 (lh = 1, aspect = 0.5)
    let mut native = App::new(MemoryTuiSurface::new(32, 12));
    let root = native.spawn_root().id();
    native.compose(root, |cx| {
        ui! {
            Column (align: AlignItems::FlexStart) {
                Checkbox (id: "cb")
                Switch (id: "sw")
                Slider (id: "sl")
                ProgressBar (id: "pb")
            }
        }
    });
    native.render().unwrap();
    let native_size = |name: &str| {
        let r = native
            .world
            .get::<ComputedRect>(native.world.find_by_id(name).unwrap())
            .unwrap()
            .0;
        (r.w, r.h)
    };
    assert_eq!(native_size("cb"), (Fixed::from_int(2), Fixed::from_int(1)));
    assert_eq!(native_size("sw"), (Fixed::from_int(4), Fixed::from_int(1)));
    assert_eq!(native_size("sl"), (Fixed::from_int(16), Fixed::from_int(1)));
    assert_eq!(native_size("pb"), (Fixed::from_int(16), Fixed::from_int(1)));

    // VirtualPx 8x16 (lh = 16, aspect = 1.0)
    let surface = MemoryTuiSurface::builder(32, 12)
        .metrics(CellMetrics::VIRTUAL_8X16)
        .build();
    let mut scaled = App::new(surface);
    let root = scaled.spawn_root().id();
    scaled.compose(root, |cx| {
        ui! {
            Column (align: AlignItems::FlexStart) {
                Checkbox (id: "cb")
                Switch (id: "sw")
                Slider (id: "sl")
                ProgressBar (id: "pb")
            }
        }
    });
    scaled.render().unwrap();
    let scaled_size = |name: &str| {
        let r = scaled
            .world
            .get::<ComputedRect>(scaled.world.find_by_id(name).unwrap())
            .unwrap()
            .0;
        (r.w, r.h)
    };
    assert_eq!(
        scaled_size("cb"),
        (Fixed::from_int(16), Fixed::from_int(16))
    );
    assert_eq!(
        scaled_size("sw"),
        (Fixed::from_int(40), Fixed::from_int(20))
    );
    assert_eq!(
        scaled_size("sl"),
        (Fixed::from_int(128), Fixed::from_int(16))
    );
    assert_eq!(
        scaled_size("pb"),
        (Fixed::from_int(128), Fixed::from_int(8))
    );
}

#[test]
fn ancestor_font_size_change_updates_controls_in_textless_world() {
    let mut app = App::headless(320, 200);
    let root = app.spawn_root().id();
    let font_size = Signal::new(16_u16);
    let read_fs = font_size.clone();
    app.compose(root, move |cx| {
        ui! {
            Column (align: AlignItems::FlexStart, font_size: ${ read_fs.get() }) {
                Checkbox (id: "cb")
                Switch (id: "sw")
                Slider (id: "sl")
                ProgressBar (id: "pb")
            }
        }
    });
    app.render().unwrap();

    let size_of = |app: &App<_>, name: &str| {
        let r = app
            .world
            .get::<ComputedRect>(app.world.find_by_id(name).unwrap())
            .unwrap()
            .0;
        (r.w, r.h)
    };
    assert_eq!(
        size_of(&app, "cb"),
        (Fixed::from_int(16), Fixed::from_int(16))
    );
    assert_eq!(
        size_of(&app, "sw"),
        (Fixed::from_int(40), Fixed::from_int(20))
    );

    // Mutate ancestor font_size dynamically in a world containing zero Text entities.
    font_size.set(32);
    app.render_dirty().unwrap();
    assert_eq!(
        size_of(&app, "cb"),
        (Fixed::from_int(32), Fixed::from_int(32))
    );
    assert_eq!(
        size_of(&app, "sw"),
        (Fixed::from_int(80), Fixed::from_int(40))
    );
    assert_eq!(
        size_of(&app, "sl"),
        (Fixed::from_int(256), Fixed::from_int(32))
    );
    assert_eq!(
        size_of(&app, "pb"),
        (Fixed::from_int(256), Fixed::from_int(16))
    );
}
