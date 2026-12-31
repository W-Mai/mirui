use super::viewport::AssetViewportLayers;
use super::*;
use mirui::app::{App, AppConfig};
use mirui::core::cache::Handle;
use mirui::ecs::time::MonoClock;
use mirui::input::event::input::{InputEvent, PointerButton, PointerKind};
use mirui::prelude::*;
use mirui::render::texture::{ColorFormat, IndexedFormat, Texture};
use mirui::surface::framebuf::FramebufSurface;
use mirui::ui::{ComputedRect, Hidden, HoverCursor, Style};

fn make_rgba_texture(w: u16, h: u16) -> Texture<'static> {
    let mut tex = Texture::owned(w, h, ColorFormat::RGBA8888).expect("rgba texture");
    {
        let mut px = tex.pixels_mut().expect("writable pixels");
        for y in 0..h {
            for x in 0..w {
                let c = Color::rgba(
                    ((u32::from(x) * 255) / u32::from(w.max(1))) as u8,
                    ((u32::from(y) * 255) / u32::from(h.max(1))) as u8,
                    ((x ^ y) & 0xFF) as u8,
                    if (x + y) % 5 == 0 { 128 } else { 255 },
                );
                px.set_pixel(i32::from(x), i32::from(y), &c);
            }
        }
    }
    tex
}

#[test]
fn projection_roundtrip_across_fit_1x_4x_and_16x() {
    let viewport = Rect::new(24, 40, 640, 320);
    let (w, h) = (24u16, 24u16);
    let sw = Fixed::from_int(i32::from(w));
    let sh = Fixed::from_int(i32::from(h));

    for (zoom, expected_scale) in [
        (AssetZoom::Fit, Fixed::from_int(11)),
        (AssetZoom::ACTUAL, Fixed::from_int(1)),
        (AssetZoom::Scale(Fixed::from_int(4)), Fixed::from_int(4)),
        (AssetZoom::Scale(Fixed::from_int(16)), Fixed::from_int(16)),
    ] {
        let proj = ViewportProjection::compute(viewport, sw, sh, zoom, Fixed::ZERO, Fixed::ZERO);
        assert_eq!(proj.scale, expected_scale, "scale mismatch for {zoom:?}");
        assert_eq!(proj.asset_rect.w, proj.asset_rect.h);

        for &(px, py) in &[(0u16, 0u16), (1, 1), (11, 12), (23, 0), (0, 23), (23, 23)] {
            let center = proj.pixel_center_to_screen(px, py);
            assert_eq!(
                proj.screen_to_pixel(center),
                Some((px, py)),
                "roundtrip failed at ({px}, {py}) for {zoom:?}"
            );

            let origin = proj.pixel_to_screen(
                Fixed::from_int(i32::from(px)),
                Fixed::from_int(i32::from(py)),
            );
            let back = proj.screen_to_pixel_f(origin);
            assert!(
                (back.x - Fixed::from_int(i32::from(px))).abs() <= Fixed::from_bits(2),
                "continuous x roundtrip drift at ({px}, {py}) for {zoom:?}: got {back:?}"
            );
            assert!(
                (back.y - Fixed::from_int(i32::from(py))).abs() <= Fixed::from_bits(2),
                "continuous y roundtrip drift at ({px}, {py}) for {zoom:?}: got {back:?}"
            );
        }

        assert_eq!(
            proj.screen_to_pixel(Point::new(
                proj.asset_rect.x - Fixed::ONE,
                proj.asset_rect.y
            )),
            None
        );
        assert_eq!(
            proj.screen_to_pixel(Point::new(
                proj.asset_rect.x + proj.asset_rect.w,
                proj.asset_rect.y
            )),
            None
        );
    }
}

#[test]
fn cursor_anchored_zoom_keeps_source_pixel_stationary_within_one_pixel() {
    let viewport = Rect::new(0, 0, 800, 600);
    let sw = Fixed::from_int(64);
    let sh = Fixed::from_int(64);
    let camera = SharedCanvasCamera::new();

    let anchor = Point::new(Fixed::from_int(460), Fixed::from_int(235));
    let before = camera.projection(viewport, sw, sh);
    let src_before = before.screen_to_pixel_f(anchor);

    assert!(camera.zoom_at(viewport, sw, sh, anchor, Fixed::from_int(12)));
    let after_zoom = camera.projection(viewport, sw, sh);
    let screen_after = after_zoom.pixel_to_screen(src_before.x, src_before.y);
    assert!(
        (screen_after.x - anchor.x).abs() <= Fixed::ONE
            && (screen_after.y - anchor.y).abs() <= Fixed::ONE,
        "zoom_at drifted > 1px: anchor={anchor:?}, mapped={screen_after:?}"
    );

    let anchor2 = Point::new(Fixed::from_int(310), Fixed::from_int(380));
    let before_pinch = camera.projection(viewport, sw, sh);
    let src_before_pinch = before_pinch.screen_to_pixel_f(anchor2);
    assert!(camera.magnify_at(viewport, sw, sh, anchor2, Fixed::from_f32(-0.45)));
    let after_pinch = camera.projection(viewport, sw, sh);
    let screen_after_pinch = after_pinch.pixel_to_screen(src_before_pinch.x, src_before_pinch.y);
    assert!(
        (screen_after_pinch.x - anchor2.x).abs() <= Fixed::ONE
            && (screen_after_pinch.y - anchor2.y).abs() <= Fixed::ONE,
        "magnify_at drifted > 1px: anchor={anchor2:?}, mapped={screen_after_pinch:?}"
    );

    let before_wheel = camera.projection(viewport, sw, sh);
    let src_before_wheel = before_wheel.screen_to_pixel_f(anchor2);
    assert!(camera.wheel_zoom_at(viewport, sw, sh, anchor2, Fixed::from_int(40)));
    let after_wheel = camera.projection(viewport, sw, sh);
    assert!(after_wheel.scale > before_wheel.scale);
    let screen_after_wheel = after_wheel.pixel_to_screen(src_before_wheel.x, src_before_wheel.y);
    assert!(
        (screen_after_wheel.x - anchor2.x).abs() <= Fixed::ONE
            && (screen_after_wheel.y - anchor2.y).abs() <= Fixed::ONE,
        "wheel_zoom_at drifted > 1px: anchor={anchor2:?}, mapped={screen_after_wheel:?}"
    );
}

#[test]
fn shared_camera_synchronizes_two_viewports_with_plugin_cursor_and_pulse() {
    let tex_a = Handle::new(make_rgba_texture(32, 32));
    let tex_b = Handle::new(make_rgba_texture(32, 32));
    let camera = SharedCanvasCamera::new();

    let mut app = App::builder(FramebufSurface::headless(640, 320))
        .config(AppConfig::default())
        .build();
    app.add_plugin(AssetViewportPlugin);
    app.add_resource(MonoClock::manual(0));

    let root = app.spawn_root().id();

    let cam_a = camera.clone();
    let cam_b = camera.clone();
    app.compose(root, |cx| {
        ui! {
            Row (width: Dimension::FULL, height: Dimension::FULL) {
                AssetViewport (
                    id: "vp_a",
                    source: AssetViewportSource::from(tex_a.clone()),
                    camera: cam_a,
                    pixel_grid: true,
                    width: 320,
                    height: 320
                )
                AssetViewport (
                    id: "vp_b",
                    source: AssetViewportSource::from(tex_b.clone()),
                    camera: cam_b,
                    pixel_grid: true,
                    width: 320,
                    height: 320
                )
            }
        };
    });
    let vp_a = app.world.find_by_id("vp_a").expect("vp_a entity");
    let vp_b = app.world.find_by_id("vp_b").expect("vp_b entity");

    app.step();
    app.step();

    // HoverCursor defaults to Grab on viewport entities.
    assert_eq!(
        app.world.get::<HoverCursor>(vp_a).map(|c| c.0),
        Some(CursorIcon::Grab)
    );

    let layers_a = *app.world.get::<AssetViewportLayers>(vp_a).unwrap();
    let layers_b = *app.world.get::<AssetViewportLayers>(vp_b).unwrap();
    let sprite_rect_a0 = app.world.get::<Style>(layers_a.sprite).unwrap().layout;
    let sprite_rect_b0 = app.world.get::<Style>(layers_b.sprite).unwrap().layout;
    assert_eq!(sprite_rect_a0.left, sprite_rect_b0.left);
    assert_eq!(sprite_rect_a0.top, sprite_rect_b0.top);
    assert_eq!(sprite_rect_a0.width, sprite_rect_b0.width);
    assert_eq!(sprite_rect_a0.height, sprite_rect_b0.height);

    // Wheel-zoom inside viewport A; viewport B must synchronize identically.
    app.send_input(InputEvent::Wheel {
        dx: Fixed::ZERO,
        dy: Fixed::from_int(30),
        x: Fixed::from_int(160),
        y: Fixed::from_int(160),
    });
    app.step();
    let sprite_rect_a1 = app.world.get::<Style>(layers_a.sprite).unwrap().layout;
    let sprite_rect_b1 = app.world.get::<Style>(layers_b.sprite).unwrap().layout;
    assert_ne!(sprite_rect_a1.width, sprite_rect_a0.width);
    assert_eq!(sprite_rect_a1.left, sprite_rect_b1.left);
    assert_eq!(sprite_rect_a1.top, sprite_rect_b1.top);
    assert_eq!(sprite_rect_a1.width, sprite_rect_b1.width);

    // Drag toggles HoverCursor Grab -> Grabbing -> Grab.
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(160),
        y: Fixed::from_int(160),
    });
    app.step();
    assert_eq!(
        app.world.get::<HoverCursor>(vp_a).map(|c| c.0),
        Some(CursorIcon::Grabbing)
    );
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(160),
        y: Fixed::from_int(160),
    });
    app.step();
    assert_eq!(
        app.world.get::<HoverCursor>(vp_a).map(|c| c.0),
        Some(CursorIcon::Grab)
    );

    // focus_pixel(27, 5) centers pixel (27, 5) in BOTH viewports and activates HighlightPixel.
    assert!(camera.focus_pixel_with_min_scale(27, 5, (32, 32), Fixed::from_int(8), 100));
    let hl = camera.highlight().expect("highlight must be set");
    assert_eq!((hl.x, hl.y), (27, 5));
    assert_eq!(hl.started_ms, 100);
    assert_eq!(hl.pulse_opacity(100), 255);
    assert!(hl.pulse_opacity(100 + HIGHLIGHT_PULSE_PERIOD_MS / 2) < 120);

    app.advance_ms(100);
    app.step();

    for &(vp, layers) in &[(vp_a, layers_a), (vp_b, layers_b)] {
        let cr = app.world.get::<ComputedRect>(vp).unwrap().0;
        let proj = camera.projection(cr, Fixed::from_int(32), Fixed::from_int(32));
        let center = proj.pixel_center_to_screen(27, 5);
        let vp_cx = cr.x + cr.w / Fixed::from_int(2);
        let vp_cy = cr.y + cr.h / Fixed::from_int(2);
        assert!(
            (center.x - vp_cx).abs() <= Fixed::ONE && (center.y - vp_cy).abs() <= Fixed::ONE,
            "focused pixel not centered: pixel={center:?}, vp_center=({vp_cx:?}, {vp_cy:?})"
        );
        assert!(
            !app.world.has::<Hidden>(layers.highlight),
            "highlight layer must be visible"
        );
        let opa_peak = app
            .world
            .get::<AssetHighlightView>(layers.highlight)
            .unwrap()
            .opacity;
        assert_eq!(opa_peak, 255);
    }

    // Advance half a pulse cycle -> highlight opacity drops smoothly in both viewports.
    app.advance_ms(HIGHLIGHT_PULSE_PERIOD_MS / 2);
    app.step();
    let opa_a = app
        .world
        .get::<AssetHighlightView>(layers_a.highlight)
        .unwrap()
        .opacity;
    let opa_b = app
        .world
        .get::<AssetHighlightView>(layers_b.highlight)
        .unwrap()
        .opacity;
    assert_eq!(opa_a, opa_b);
    assert!(opa_a < 130, "expected pulsed trough opacity, got {opa_a}");

    // Double-click inside viewport A resets the shared camera back to Fit.
    app.advance_ms(500);
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(160),
        y: Fixed::from_int(160),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(160),
        y: Fixed::from_int(160),
    });
    app.step();
    app.advance_ms(80);
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(161),
        y: Fixed::from_int(159),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(161),
        y: Fixed::from_int(159),
    });
    app.step();

    assert_eq!(camera.zoom(), AssetZoom::Fit);
    assert_eq!(camera.pan(), (Fixed::ZERO, Fixed::ZERO));

    // Clearing highlight hides both highlight layers.
    camera.clear_highlight();
    app.step();
    assert!(app.world.has::<Hidden>(layers_a.highlight));
    assert!(app.world.has::<Hidden>(layers_b.highlight));
}

#[test]
fn pixel_sampling_handles_rgba8888_indexed_palettes_and_oob_clamping() {
    let rgba_tex = make_rgba_texture(8, 6);
    let s0 = sample_texture(&rgba_tex, 3, 2).expect("in-bounds RGBA sample");
    assert_eq!((s0.x, s0.y), (3, 2));
    assert_eq!(s0.palette_index, None);
    assert_eq!(s0.a, 128);
    assert_eq!(sample_texture(&rgba_tex, 8, 2), None);
    assert_eq!(sample_texture(&rgba_tex, 3, 6), None);

    let clamped_tl = sample_texture_clamped(&rgba_tex, -10, -5).expect("clamped top-left");
    assert_eq!((clamped_tl.x, clamped_tl.y), (0, 0));
    let clamped_br = sample_texture_clamped(&rgba_tex, 999, 999).expect("clamped bottom-right");
    assert_eq!((clamped_br.x, clamped_br.y), (7, 5));

    let mut indices_i4 = alloc::vec![0u8; 4 * 2];
    indices_i4[2 * 2 + 1] = 0x5A;
    let mut palette_i4 = alloc::vec![0u8; 16 * 4];
    palette_i4[5 * 4..5 * 4 + 4].copy_from_slice(&[11, 22, 33, 255]);
    palette_i4[10 * 4..10 * 4 + 4].copy_from_slice(&[200, 150, 100, 180]);
    let tex_i4 = Texture::from_indexed(&indices_i4, 4, 4, IndexedFormat::I4, &palette_i4)
        .expect("I4 indexed texture");

    let p5 = sample_texture(&tex_i4, 2, 2).expect("I4 high nibble");
    assert_eq!(
        p5,
        AssetPixelSample {
            x: 2,
            y: 2,
            r: 11,
            g: 22,
            b: 33,
            a: 255,
            palette_index: Some(5),
        }
    );
    let p10 = sample_texture(&tex_i4, 3, 2).expect("I4 low nibble");
    assert_eq!(
        p10,
        AssetPixelSample {
            x: 3,
            y: 2,
            r: 200,
            g: 150,
            b: 100,
            a: 180,
            palette_index: Some(10),
        }
    );
    assert_eq!(sample_texture(&tex_i4, 4, 2), None);
    let clamped_i4 = sample_texture_clamped(&tex_i4, 40, 2).expect("clamped I4");
    assert_eq!(clamped_i4, p10);

    let indices_i8 = [0u8, 42, 255, 7];
    let mut palette_i8 = alloc::vec![0u8; 256 * 4];
    palette_i8[42 * 4..42 * 4 + 4].copy_from_slice(&[90, 180, 240, 210]);
    let tex_i8 = Texture::from_indexed(&indices_i8, 2, 2, IndexedFormat::I8, &palette_i8)
        .expect("I8 indexed texture");
    let p42 = sample_texture(&tex_i8, 1, 0).expect("I8 sample");
    assert_eq!(p42.palette_index, Some(42));
    assert_eq!(p42.color(), Color::rgba(90, 180, 240, 210));

    let proj = ViewportProjection::compute(
        Rect::new(0, 0, 200, 200),
        Fixed::from_int(4),
        Fixed::from_int(4),
        AssetZoom::Scale(Fixed::from_int(10)),
        Fixed::ZERO,
        Fixed::ZERO,
    );
    assert_eq!(
        proj.screen_to_pixel_clamped(Point::new(Fixed::from_int(-50), Fixed::from_int(-50))),
        Some((0, 0))
    );
    assert_eq!(
        proj.screen_to_pixel_clamped(Point::new(Fixed::from_int(500), Fixed::from_int(500))),
        Some((3, 3))
    );
}

#[test]
fn cached_checker_tile_reuses_handle_and_rebuilds_on_color_change() {
    let cache = CachedCheckerTile::new();
    let c1 = Color::rgb(40, 40, 50);
    let c2 = Color::rgb(28, 28, 36);
    let (h1, side1) = cache.get_or_build(c1, c2).expect("build checker tile");
    assert_eq!(side1, CHECKER_TILE_PX);
    let (h2, side2) = cache.get_or_build(c1, c2).expect("reuse cached tile");
    assert_eq!(side2, CHECKER_TILE_PX);
    assert!(
        h1.ptr_eq(&h2),
        "identical colors must reuse cached Handle without rebuilding"
    );

    let c3 = Color::rgb(240, 240, 244);
    let (h3, _) = cache.get_or_build(c3, c2).expect("rebuild on theme swap");
    assert!(!h1.ptr_eq(&h3));
}

#[test]
fn zoom_label_and_backdrop_presets_work_without_std() {
    let mut buf = [0u8; 24];
    assert_eq!(
        AssetZoom::Fit.format_label(Fixed::from_int(8), &mut buf),
        "Fit 8×"
    );
    assert_eq!(AssetZoom::ACTUAL.format_label(Fixed::ONE, &mut buf), "1×");
    assert_eq!(
        AssetZoom::Scale(Fixed::from_ratio(1, 2)).format_label(Fixed::from_ratio(1, 2), &mut buf),
        "0.5×"
    );
    assert_eq!(
        AssetZoom::Scale(Fixed::from_ratio(1, 4)).format_label(Fixed::from_ratio(1, 4), &mut buf),
        "0.25×"
    );

    assert_eq!(AssetBackdrop::Checker.next(), AssetBackdrop::Dark);
    assert_eq!(AssetBackdrop::Dark.next(), AssetBackdrop::Light);
    assert_eq!(AssetBackdrop::Light.next(), AssetBackdrop::Checker);
    assert_eq!(
        AssetBackdrop::Custom(Color::rgb(12, 34, 56)).next(),
        AssetBackdrop::Checker
    );
    assert_eq!(
        AssetBackdrop::Custom(Color::rgb(12, 34, 56)).label(),
        "Custom"
    );
}
