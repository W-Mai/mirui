use super::*;

#[test]
fn render_backend_mode_parses_all_supported_formats_and_rejects_unknown() {
    assert_eq!(
        RenderBackendMode::parse("web"),
        Some(RenderBackendMode::WebCanvas)
    );
    assert_eq!(
        RenderBackendMode::parse(" Canvas2D "),
        Some(RenderBackendMode::WebCanvas)
    );
    assert_eq!(
        RenderBackendMode::parse("sw:rgba8888"),
        Some(RenderBackendMode::Software(ColorFormat::RGBA8888))
    );
    assert_eq!(
        RenderBackendMode::parse("sw:bgra8888"),
        Some(RenderBackendMode::Software(ColorFormat::BGRA8888))
    );
    assert_eq!(
        RenderBackendMode::parse("sw:rgb888"),
        Some(RenderBackendMode::Software(ColorFormat::RGB888))
    );
    assert_eq!(
        RenderBackendMode::parse("sw:rgb565"),
        Some(RenderBackendMode::Software(ColorFormat::RGB565))
    );
    assert_eq!(
        RenderBackendMode::parse("sw:rgb565_swapped"),
        Some(RenderBackendMode::Software(ColorFormat::RGB565Swapped))
    );
    assert_eq!(RenderBackendMode::parse("sw:unknown"), None);
    assert_eq!(
        RenderBackendMode::WebCanvas.color_format(),
        ColorFormat::RGBA8888
    );
}

#[test]
fn scale_from_q8_converts_exact_ratios_and_clears_on_zero() {
    assert_eq!(scale_from_q8(0), None);
    assert_eq!(scale_from_q8(256), Some(Fixed::ONE));
    assert_eq!(scale_from_q8(512), Some(Fixed::from_int(2)));
    assert_eq!(scale_from_q8(384), Some(Fixed::from_ratio(3, 2)));
}

#[test]
fn unpack_fb_region_decodes_all_five_color_formats_and_clips_dirty_rects() {
    // 2x2 framebuffer where pixel (1, 1) has R=248 (r5=31->255), G=128 (g6=32->130), B=40 (b5=5->41).
    let mut scratch = Vec::new();
    let dirty = PhysicalRect::new(1, 1, 5, 5).unwrap(); // extends past 2x2 -> must clip to (1,1,1,1)

    // 1. RGBA8888
    let rgba = [
        0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, //
        200, 100, 50, 180,
    ];
    let (rect, len) =
        unpack_fb_region_to_rgba(&rgba, 2, 2, ColorFormat::RGBA8888, dirty, &mut scratch)
            .unwrap()
            .unwrap();
    assert_eq!(rect, PhysicalRect::new(1, 1, 1, 1).unwrap());
    assert_eq!(len, 4);
    assert_eq!(&scratch[..4], &[200, 100, 50, 180]);

    // 2. BGRA8888
    let bgra = [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, //
        50, 100, 200, 180,
    ];
    unpack_fb_region_to_rgba(&bgra, 2, 2, ColorFormat::BGRA8888, dirty, &mut scratch)
        .unwrap()
        .unwrap();
    assert_eq!(&scratch[..4], &[200, 100, 50, 180]);

    // 3. RGB888
    let rgb888 = [0, 0, 0, 0, 0, 0, 0, 0, 0, 200, 100, 50];
    unpack_fb_region_to_rgba(&rgb888, 2, 2, ColorFormat::RGB888, dirty, &mut scratch)
        .unwrap()
        .unwrap();
    assert_eq!(&scratch[..4], &[200, 100, 50, 255]);

    // 4. RGB565 (LE)
    let px565: u16 = (31 << 11) | (32 << 5) | 5;
    let le = px565.to_le_bytes();
    let rgb565 = [0, 0, 0, 0, 0, 0, le[0], le[1]];
    unpack_fb_region_to_rgba(&rgb565, 2, 2, ColorFormat::RGB565, dirty, &mut scratch)
        .unwrap()
        .unwrap();
    assert_eq!(&scratch[..4], &[255, 130, 41, 255]);

    // 5. RGB565Swapped (BE)
    let be = px565.to_be_bytes();
    let rgb565be = [0, 0, 0, 0, 0, 0, be[0], be[1]];
    unpack_fb_region_to_rgba(
        &rgb565be,
        2,
        2,
        ColorFormat::RGB565Swapped,
        dirty,
        &mut scratch,
    )
    .unwrap()
    .unwrap();
    assert_eq!(&scratch[..4], &[255, 130, 41, 255]);

    // Disjoint dirty rect -> None; truncated src -> Err.
    let oob = PhysicalRect::new(4, 4, 2, 2).unwrap();
    assert_eq!(
        unpack_fb_region_to_rgba(&rgb565, 2, 2, ColorFormat::RGB565, oob, &mut scratch).unwrap(),
        None
    );
    assert!(
        unpack_fb_region_to_rgba(&rgb565[..4], 2, 2, ColorFormat::RGB565, dirty, &mut scratch)
            .is_err()
    );
}
