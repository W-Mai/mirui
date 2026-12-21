use super::*;

#[test]
fn contain_rect_preserves_square_and_tall_aspect_ratios_with_integer_pixel_art_snap() {
    let canvas = Rect::new(0, 0, 640, 320);

    // 24x24 pixel-art icon inside 640x320 -> avail 584x264 -> raw 11.0 -> exact 11x = 264x264 square!
    let (sq, sq_scale) = compute_contain_rect(canvas, 24.0, 24.0, AssetZoom::Fit, 0.0, 0.0);
    assert_eq!(sq.w, sq.h, "square icon must stay strictly 1:1 square");
    assert_eq!(sq_scale, 11.0);
    assert_eq!(sq.w, Fixed::from_int(264));

    // 48x384 vertical tile strip inside 640x320 -> exact proportional 33x264, never stretched wide!
    let (tall, _) = compute_contain_rect(canvas, 48.0, 384.0, AssetZoom::Fit, 0.0, 0.0);
    let ratio = tall.h.to_f32() / tall.w.to_f32();
    assert!(
        (ratio - 8.0).abs() < 0.25,
        "expected 1:8 aspect, got {ratio}"
    );
}

#[test]
fn sample_texture_rgba_and_save_png_handle_indexed_i4_palette_without_oob() {
    use mirui::render::texture::IndexedFormat;

    // 24x24 I4 indexed texture: stride = 12 bytes/row, 288 bytes total.
    let mut indices = vec![0u8; 24 * 12];
    // Pixel (20, 23) = high nibble 1, pixel (21, 23) = low nibble 3.
    indices[23 * 12 + 10] = 0x13;
    let mut palette = vec![0u8; 16 * 4];
    palette[4..8].copy_from_slice(&[10, 20, 30, 255]);
    palette[12..16].copy_from_slice(&[240, 128, 64, 200]);

    let tex = Texture::from_indexed(&indices, 24, 24, IndexedFormat::I4, &palette)
        .expect("indexed texture");

    assert_eq!(sample_texture_rgba(&tex, 20, 23), Some((10, 20, 30, 255)));
    assert_eq!(sample_texture_rgba(&tex, 21, 23), Some((240, 128, 64, 200)));
    assert_eq!(sample_texture_rgba(&tex, 24, 23), None);

    let png_path = std::env::temp_dir().join("mircc_indexed_i4_export_test.png");
    mirui::preview::save_png(&png_path, &tex).expect("save_png must support indexed textures");
    let png = std::fs::read(&png_path).expect("read exported PNG");
    let _ = std::fs::remove_file(&png_path);
    assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(u32::from_be_bytes([png[16], png[17], png[18], png[19]]), 24);
    assert_eq!(u32::from_be_bytes([png[20], png[21], png[22], png[23]]), 24);
}

#[test]
fn trackpad_wheel_pans_in_2d_and_pinch_zooms_around_cursor() {
    use mirui::app::{App, AppConfig};
    use mirui::input::event::input::InputEvent;
    use mirui::surface::framebuf::FramebufSurface;

    let ctrl: AssetCanvasControl = std::rc::Rc::new(std::cell::RefCell::new(
        crate::preview::assets::AssetCanvasState {
            asset_size: Some((24, 24)),
            asset_extent: Some((24.0, 24.0)),
            ..Default::default()
        },
    ));
    let initial_snap = {
        let mut st = ctrl.borrow_mut();
        compute_snapshot(&mut st, Rect::new(0, 0, 800, 520), false)
    };
    let mut app = App::builder(FramebufSurface::headless(800, 520))
        .config(AppConfig::default())
        .build();
    app.with_widget(asset_backdrop_view::view());
    let model = app
        .add_model(AssetCanvasModel::from_snapshot(initial_snap))
        .finish();
    app.add_resource(AssetCanvasHost::new(
        std::rc::Rc::clone(&ctrl),
        model.clone(),
        false,
        false,
        initial_snap,
    ));
    app.add_system(asset_canvas_sync_system::system());
    let root = app.spawn_root().id();
    app.compose(root, compose_asset_backdrop(model));
    app.step();

    let fit_scale = ctrl.borrow().effective_scale;
    assert!(fit_scale >= 1.0);

    // Two-finger swipe right (dx = -30) and down (dy = +20) -> pan_x += 30, pan_y += 20.
    app.send_input(InputEvent::Wheel {
        dx: Fixed::from_int(-30),
        dy: Fixed::from_int(20),
        x: Fixed::from_int(400),
        y: Fixed::from_int(260),
    });
    app.step();
    {
        let st = ctrl.borrow();
        assert!((st.pan_x - 30.0).abs() < 0.01);
        assert!((st.pan_y - 20.0).abs() < 0.01);
        assert!(matches!(st.zoom, AssetZoom::Fixed(z) if (z - fit_scale).abs() < 0.01));
    }

    // Two-finger pinch zoom-out (delta = -0.5 -> scale = fit_scale * exp(-0.5)).
    app.send_input(InputEvent::Magnify {
        delta: Fixed::from_f32(-0.5),
        x: Fixed::from_int(400),
        y: Fixed::from_int(260),
    });
    app.step();
    let st = ctrl.borrow();
    let expected = fit_scale * (-0.5f32).exp();
    assert!(
        (st.effective_scale - expected).abs() < 0.05,
        "expected ~{expected}, got {}",
        st.effective_scale
    );
}
