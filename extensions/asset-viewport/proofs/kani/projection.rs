use super::{
    AssetZoom, Fixed, HighlightPixel, MAX_ZOOM_SCALE, MIN_FIT_SCALE, MIN_ZOOM_SCALE, Point, Rect,
    ViewportProjection,
};

fn any_bounded_fixed(min_px: i16, max_px: i16) -> Fixed {
    let v: i16 = kani::any();
    kani::assume((min_px..=max_px).contains(&v));
    Fixed::from_int(i32::from(v))
}

#[kani::proof]
fn proof_viewport_projection_contain_and_screen_to_pixel_bounds() {
    let viewport = Rect::new(
        any_bounded_fixed(-256, 256),
        any_bounded_fixed(-256, 256),
        any_bounded_fixed(0, 1024),
        any_bounded_fixed(0, 1024),
    );
    let content_w_px: u16 = kani::any();
    let content_h_px: u16 = kani::any();
    kani::assume((1..=512).contains(&content_w_px));
    kani::assume((1..=512).contains(&content_h_px));
    let content_w = Fixed::from_int(i32::from(content_w_px));
    let content_h = Fixed::from_int(i32::from(content_h_px));

    let pad = any_bounded_fixed(0, 64);
    let zoom = if kani::any() {
        AssetZoom::Fit
    } else {
        let bits: i32 = kani::any();
        kani::assume((-256..=10_240).contains(&bits));
        AssetZoom::Scale(Fixed::from_bits(bits))
    };
    let pan_x = any_bounded_fixed(-512, 512);
    let pan_y = any_bounded_fixed(-512, 512);

    let proj =
        ViewportProjection::compute_padded(viewport, content_w, content_h, pad, zoom, pan_x, pan_y);

    match zoom {
        AssetZoom::Fit => {
            assert!(proj.scale >= MIN_FIT_SCALE);
            assert!(proj.scale <= MAX_ZOOM_SCALE);
        }
        AssetZoom::Scale(_) => {
            assert!(proj.scale >= MIN_ZOOM_SCALE);
            assert!(proj.scale <= MAX_ZOOM_SCALE);
        }
    }
    assert!(proj.asset_rect.w >= Fixed::ONE);
    assert!(proj.asset_rect.h >= Fixed::ONE);
    assert_eq!(proj.asset_rect_local().w, proj.asset_rect.w);
    assert_eq!(proj.asset_rect_local().h, proj.asset_rect.h);

    let screen = Point::new(any_bounded_fixed(-512, 1536), any_bounded_fixed(-512, 1536));
    if let Some((px, py)) = proj.screen_to_pixel(screen) {
        assert!(px < content_w_px);
        assert!(py < content_h_px);
    }
    let (cx, cy) = proj
        .screen_to_pixel_clamped(screen)
        .expect("asset_rect has strictly positive dimensions");
    assert!(cx < content_w_px);
    assert!(cy < content_h_px);
}

#[kani::proof]
fn proof_highlight_pixel_pulse_opacity_bounded_and_peak_at_start() {
    let started_ms: u32 = kani::any();
    let now_ms: u32 = kani::any();
    let period_ms: u32 = kani::any();

    let hl = HighlightPixel::new(0, 0)
        .with_started_ms(started_ms)
        .with_pulse_period_ms(period_ms);

    let alpha = hl.pulse_opacity(now_ms);
    assert!((110..=255).contains(&alpha));

    if period_ms == 0 || now_ms == started_ms {
        assert_eq!(alpha, 255);
    }
}
