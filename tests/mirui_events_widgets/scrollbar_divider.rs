use mirui::core::model::SharedValue;
use mirui::input::event::scroll::{ScrollAxis, ScrollBounds, ScrollConfig, ScrollOffset};
use mirui::prelude::backend::{FramebufferAccess, InputEvent};
use mirui::prelude::draw::{DrawCommand, PaintPhase};
use mirui::prelude::*;
use mirui::ui::widgets::{ScrollbarState, TextWrap};
use mirui::ui::{ComputedRect, OffscreenRender, property::prop};

fn pixel_at<B: FramebufferAccess + Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    x: u32,
    y: u32,
) -> Color {
    let fb = app.backend.framebuffer();
    let pixels = fb.read_pixels().unwrap();
    let stride = pixels.stride();
    let i = y as usize * stride + x as usize * 4;
    let buf = pixels.bytes();
    Color::rgba(buf[i], buf[i + 1], buf[i + 2], buf[i + 3])
}

#[component]
#[derive(Clone, Copy)]
struct AfterOverlayBar {
    color: Color,
}

#[view(component = AfterOverlayBar, priority = 70, phase = AfterChildren)]
fn after_overlay_bar_render(bar: component!(), paint: paint!()) {
    let rect = paint.rect();
    paint.draw(&DrawCommand::Fill {
        area: Rect::new(rect.x, rect.y, rect.w, Fixed::from_int(4)),
        transform: paint.transform(),
        quad: None,
        color: bar.color,
        radius: Fixed::ZERO,
        opa: 255,
    });
}

#[test]
fn paint_phase_after_children_paints_above_opaque_children_and_below_outline() {
    let red = Color::rgb(240, 20, 20);
    let green = Color::rgb(20, 220, 40);
    let blue = Color::rgb(20, 80, 240);
    let yellow = Color::rgb(245, 220, 20);

    let mut app = App::headless(40, 40);
    app.with_widget(after_overlay_bar_render::view());
    assert_eq!(
        after_overlay_bar_render::view().paint_phase(),
        Some(PaintPhase::AfterChildren)
    );

    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            View (
                id: "host",
                width: 40,
                height: 40,
                bg_color: red,
                outline_width: 2,
                outline_color: yellow
            ) [
                AfterOverlayBar { color: blue },
            ] {
                // Opaque child covering the entire host (triggers occluded_by_child for BeforeChildren!)
                View (width: 40, height: 40, bg_color: green)
            }
        }
    });
    app.render().unwrap();

    // (10, 0) is inside the 2px Outline -> Outline MUST stay outermost (yellow).
    assert_eq!(
        pixel_at(&mut app, 10, 0),
        yellow,
        "Outline must paint above AfterChildren"
    );
    // (10, 3) is inside the 4px AfterChildren bar, below 2px Outline -> blue paints OVER opaque green child!
    assert_eq!(
        pixel_at(&mut app, 10, 3),
        blue,
        "AfterChildren must paint over opaque child even when occluded_by_child is true"
    );
    // (10, 20) is below the 4px bar -> green child shows through.
    assert_eq!(pixel_at(&mut app, 10, 20), green);
}

#[test]
fn paint_phase_after_children_also_runs_inside_offscreen_render() {
    let green = Color::rgb(20, 220, 40);
    let blue = Color::rgb(20, 80, 240);

    let mut app = App::headless(40, 40);
    app.with_widget(after_overlay_bar_render::view());
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            View (width: 40, height: 40, bg_color: Color::rgb(10, 10, 10)) [
                OffscreenRender::new(),
                AfterOverlayBar { color: blue },
            ] {
                View (width: 40, height: 40, bg_color: green)
            }
        }
    });
    app.render().unwrap();

    assert_eq!(
        pixel_at(&mut app, 10, 2),
        blue,
        "AfterChildren must paint inside OffscreenRender subtrees too"
    );
    assert_eq!(pixel_at(&mut app, 10, 20), green);
}

#[test]
fn position_absolute_auto_container_hugs_children_and_wraps_text() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            View (width: 120, height: 100) {
                // Badge with Auto width/height hugs its padding + children.
                Row (
                    id: "badge",
                    position: Position::Absolute,
                    left: 8,
                    top: 4,
                    padding: (6, 3),
                    gap: 4
                ) {
                    View (width: 10, height: 12)
                    View (width: 14, height: 12)
                }

                // Tooltip with Auto width containing a long wrapping text paragraph.
                Column (
                    id: "tooltip",
                    position: Position::Absolute,
                    left: 20,
                    top: 30,
                    padding: 4
                ) {
                    Text (
                        "This is a deliberately long tooltip message that must wrap cleanly inside the remaining viewport width",
                        text_wrap: TextWrap::Word
                    )
                }
            }
        }
    });
    app.render().unwrap();

    let badge_id = app.world.find_by_id("badge").unwrap();
    let badge = app.world.get::<ComputedRect>(badge_id).unwrap().0;
    // width = 6 + 10 + 4 + 14 + 6 = 40; height = 3 + 12 + 3 = 18.
    assert_eq!(badge, Rect::new(8, 4, 40, 18));

    let tip_id = app.world.find_by_id("tooltip").unwrap();
    let tip = app.world.get::<ComputedRect>(tip_id).unwrap().0;
    // Starting at left=20 inside 120px parent -> available width = 100px; text must wrap into multiple lines.
    assert!(
        tip.w > Fixed::ZERO && tip.w <= Fixed::from_int(100),
        "Auto absolute tooltip width should clamp to remaining 100px, got {:?}",
        tip
    );
    assert!(
        tip.h > Fixed::from_int(20),
        "Wrapped tooltip should grow vertically past single line, got {:?}",
        tip
    );
}

#[test]
fn scrollbar_reserve_gutter_shrinks_content_and_toggles_dynamically() {
    let mut app = App::headless(100, 60);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Scroll (id: "scroll", width: 100, height: 60) [
                Scrollbar::vertical().with_thickness(8),
            ] {
                View (id: "row", width: Dimension::FULL, height: 120)
            }
        }
    });
    app.render().unwrap();

    let scroll = app.world.find_by_id("scroll").unwrap();
    let row = app.world.find_by_id("row").unwrap();
    let row_rect = app.world.get::<ComputedRect>(row).unwrap().0;
    assert_eq!(
        row_rect.w,
        Fixed::from_int(92),
        "Reserve vertical scrollbar (8px) must shrink child width from 100 to 92"
    );
    let bounds = app.world.get::<ScrollBounds>(scroll).unwrap();
    assert_eq!(bounds.viewport_width, Fixed::from_int(92));
    assert_eq!(bounds.max_y, Fixed::from_int(60));

    // Toggle to Hidden via reactive property -> gutter reclaims full 100px width.
    app.world
        .widget_mut(scroll)
        .unwrap()
        .set::<prop::ScrollbarVisibility>(ScrollbarVisibility::Hidden);
    app.render().unwrap();
    let row_rect_hidden = app.world.get::<ComputedRect>(row).unwrap().0;
    assert_eq!(
        row_rect_hidden.w,
        Fixed::from_int(100),
        "ScrollbarVisibility::Hidden must reclaim gutter width"
    );

    // Dynamically remove and re-insert Scrollbar component without tree rebuild.
    app.world.remove::<Scrollbar>(scroll);
    app.render().unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(row).unwrap().0.w,
        Fixed::from_int(100)
    );

    app.world
        .insert(scroll, Scrollbar::vertical().with_thickness(6));
    app.render().unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(row).unwrap().0.w,
        Fixed::from_int(94),
        "Dynamic re-insertion of Scrollbar must reserve gutter on next render"
    );
}

#[test]
fn scrollbar_thumb_drag_scrolls_and_blocks_touch_drag_scroll() {
    let mut app = App::headless(100, 100);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Scroll (id: "scroll", width: 100, height: 100) [
                Scrollbar::vertical().with_thickness(10).with_min_thumb(20),
            ] {
                View (width: Dimension::FULL, height: 300)
            }
        }
    });
    app.render().unwrap();

    let scroll = app.world.find_by_id("scroll").unwrap();
    // Viewport height = 100, content = 300 -> max_y = 200.
    // Track is x=90..100, y=0..100; visible_fraction = 1/3 -> thumb_h ~ 33.33, travel ~ 66.67.
    // Press on thumb at (95, 10) and drag down by 33px -> offset.y should move DOWN (~+100),
    // NOT upward as touch-drag scrolling would!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(95),
        y: Fixed::from_int(10),
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(95),
        y: Fixed::from_int(43),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(95),
        y: Fixed::from_int(43),
    });
    app.render().unwrap();

    let offset = app.world.get::<ScrollOffset>(scroll).unwrap();
    assert!(
        offset.y > Fixed::from_int(80) && offset.y < Fixed::from_int(120),
        "Dragging scrollbar thumb down must advance scroll offset positively (~100), got {:?}",
        offset
    );
}

#[test]
fn overlay_scrollbar_beats_clickable_child_row_on_hit_test() {
    #[model]
    struct TapCounter {
        pub taps: u32,
    }
    #[model]
    impl TapCounter {
        #[observe]
        fn count(&self) -> u32 {
            self.taps
        }
        fn bump(&mut self) {
            self.taps += 1;
        }
    }

    let mut app = App::headless(100, 100);
    let counter = app.add_model(TapCounter { taps: 0 }).finish();
    let counter_ui = counter.share();
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            Scroll (id: "scroll", width: 100, height: 100) [
                Scrollbar::vertical().with_placement(ScrollbarPlacement::Overlay).with_thickness(10),
            ] {
                Column (width: Dimension::FULL) {
                    Button ("Row 1", id: "btn", width: Dimension::FULL, height: 100) on Tap { counter_ui.bump(); }
                    View (width: Dimension::FULL, height: 200)
                }
            }
        }
    });
    app.render().unwrap();

    // Button covers full width 0..100 (Overlay mode doesn't reserve gutter).
    let btn = app.world.find_by_id("btn").unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(btn).unwrap().0.w,
        Fixed::from_int(100)
    );

    // Clicking inside the Overlay track at (95, 60) must hit the Scrollbar (scrolling down)
    // and NOT fire the Button's Tap handler underneath!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(95),
        y: Fixed::from_int(60),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(95),
        y: Fixed::from_int(60),
    });
    app.render().unwrap();

    assert_eq!(
        counter.count(),
        0,
        "Clicking floating Overlay scrollbar must NOT trigger child Button underneath"
    );
    let scroll = app.world.find_by_id("scroll").unwrap();
    assert!(
        app.world.get::<ScrollOffset>(scroll).unwrap().y > Fixed::ZERO,
        "Clicking Overlay scrollbar track must jump scroll offset"
    );
}

#[component]
#[derive(Clone, Copy)]
struct CustomMinimapBar {
    thumb_color: Color,
}

#[view(component = CustomMinimapBar, priority = 65, phase = AfterChildren)]
fn custom_minimap_render(
    mini: component!(),
    node: entity!(),
    data: query!(Scrollbar, ScrollBounds, ScrollOffset, optional ScrollbarState),
    paint: paint!(),
) {
    let Some((bar, bounds, offset, state)) = data.get(node) else {
        return;
    };
    let interaction = state
        .copied()
        .unwrap_or_default()
        .interaction_for(ScrollbarAxis::Vertical);
    let Some(geom) = bar.geometry(
        ScrollbarAxis::Vertical,
        paint.padding_rect(),
        *bounds,
        *offset,
        Fixed::from_int(16),
        Fixed::ONE,
        interaction,
    ) else {
        return;
    };
    paint.draw(&DrawCommand::Fill {
        area: geom.thumb,
        transform: paint.transform(),
        quad: None,
        color: mini.thumb_color,
        radius: Fixed::ZERO,
        opa: 255,
    });
}

#[test]
fn scrollbar_custom_paint_uses_geometry_seam_and_keeps_drag() {
    let magenta = Color::rgb(255, 0, 220);
    let bg = Color::rgb(12, 12, 16);

    let mut app = App::headless(80, 80);
    app.with_widget(custom_minimap_render::view());
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            Scroll (id: "scroll", width: 80, height: 80, bg_color: bg) [
                Scrollbar::vertical().with_thickness(8).custom_paint(),
                CustomMinimapBar {
                    thumb_color: magenta,
                },
            ] {
                View (width: Dimension::FULL, height: 240, bg_color: bg)
            }
        }
    });
    app.render().unwrap();

    // Custom magenta thumb should appear at top-right (75, 4), while track below (75, 70) stays bg
    // because built-in track painting was suppressed by `.custom_paint()`.
    assert_eq!(pixel_at(&mut app, 75, 4), magenta);
    assert_eq!(pixel_at(&mut app, 75, 70), bg);

    // Built-in track click STILL works even with `.custom_paint()`!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(75),
        y: Fixed::from_int(65),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(75),
        y: Fixed::from_int(65),
    });
    app.render().unwrap();

    let scroll = app.world.find_by_id("scroll").unwrap();
    assert!(app.world.get::<ScrollOffset>(scroll).unwrap().y > Fixed::ZERO);
}

#[test]
fn divider_auto_sizing_and_gui_rendering() {
    let mut app = App::headless(100, 50);
    let line_color = Color::rgb(200, 100, 50);
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            Column (width: 100, height: 50, bg_color: Color::rgb(10, 10, 10)) {
                View (width: 100, height: 10)
                Divider (id: "hdiv", color: line_color, thickness: Fixed::from_int(2))
                Row (width: 100, height: 30) {
                    View (width: 20, height: 30)
                    Divider (
                        id: "vdiv",
                        orientation: DividerOrientation::Vertical,
                        color: line_color,
                        thickness: Fixed::from_int(2)
                    )
                }
            }
        }
    });
    app.render().unwrap();

    let hdiv = app.world.find_by_id("hdiv").unwrap();
    let vdiv = app.world.find_by_id("vdiv").unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(hdiv).unwrap().0,
        Rect::new(0, 10, 100, 2)
    );
    assert_eq!(
        app.world.get::<ComputedRect>(vdiv).unwrap().0,
        Rect::new(20, 12, 2, 30)
    );
    assert_eq!(pixel_at(&mut app, 50, 10), line_color);
    assert_eq!(pixel_at(&mut app, 20, 25), line_color);
}

#[test]
fn scrollbar_horizontal_and_both_axes_reserve_gutter_and_drag() {
    // 1. GUI Scrollbar::both() reserves both right & bottom gutters and drags horizontally.
    let mut app = App::headless(100, 80);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Scroll (id: "both", width: 100, height: 80) [
                ScrollConfig {
                    direction: ScrollAxis::Both,
                    ..Default::default()
                },
                Scrollbar::both().with_thickness(8),
            ] {
                View (id: "wide_child", width: 300, height: 240)
            }
        }
    });
    app.render().unwrap();

    let scroll = app.world.find_by_id("both").unwrap();
    let bounds = app.world.get::<ScrollBounds>(scroll).unwrap();
    assert_eq!(bounds.viewport_width, Fixed::from_int(92));
    assert_eq!(bounds.viewport_height, Fixed::from_int(72));
    assert!(bounds.max_x > Fixed::ZERO && bounds.max_y > Fixed::ZERO);

    // Drag horizontal thumb near bottom edge (y = 76) rightward -> ScrollOffset.x increases.
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(12),
        y: Fixed::from_int(76),
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: Fixed::from_int(56),
        y: Fixed::from_int(76),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(56),
        y: Fixed::from_int(76),
    });
    app.render().unwrap();
    let offset = app.world.get::<ScrollOffset>(scroll).unwrap();
    assert!(
        offset.x > Fixed::ZERO,
        "Dragging horizontal scrollbar thumb must scroll x, got {offset:?}"
    );
}
