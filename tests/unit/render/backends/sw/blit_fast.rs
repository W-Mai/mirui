use super::*;
use crate::test_support::tracked_allocations;

#[test]
fn rgba_integer_blits_match_straight_alpha_pixel_blending_without_allocating() {
    for (scale, format) in [1, 2].into_iter().flat_map(|scale| {
        [
            ColorFormat::RGBA8888,
            ColorFormat::RGB565,
            ColorFormat::RGB565Swapped,
        ]
        .map(|format| (scale, format))
    }) {
        for destination_alpha in [0, 96, 255] {
            for source_alpha in [
                Some(0),
                Some(1),
                Some(64),
                Some(128),
                Some(254),
                Some(255),
                None,
            ] {
                for cropped in [false, true] {
                    let mut source_bytes = [0u8; 3 * 16];
                    let mut source = Texture::new(&mut source_bytes, 3, 3, ColorFormat::RGBA8888)
                        .expect("valid pixel storage");
                    source.stride = 16;
                    for y in 0..3 {
                        for x in 0..3 {
                            source.pixels_mut().unwrap().set_pixel(
                                x,
                                y,
                                &Color::rgba(
                                    (17 + x * 73) as u8,
                                    (31 + y * 61) as u8,
                                    (47 + (x + y) * 29) as u8,
                                    source_alpha.unwrap_or([0, 128, 255][(x + y) as usize % 3]),
                                ),
                            );
                        }
                    }
                    let mut reference_bytes = [0xa5u8; 6 * 28];
                    {
                        let mut initial = Texture::new(&mut reference_bytes, 6, 6, format)
                            .expect("valid pixel storage");
                        initial.stride = 28;
                        for y in 0..6 {
                            for x in 0..6 {
                                initial.pixels_mut().unwrap().set_pixel(
                                    x,
                                    y,
                                    &Color::rgba(
                                        (233 - x * 19) as u8,
                                        (101 + y * 17) as u8,
                                        (11 + x * 23 + y * 13) as u8,
                                        destination_alpha,
                                    ),
                                );
                            }
                        }
                    }
                    let mut actual_bytes = reference_bytes;
                    let mut reference = Texture::new(&mut reference_bytes, 6, 6, format)
                        .expect("valid pixel storage");
                    reference.stride = 28;
                    reference.alpha_mode = AlphaMode::Blend;
                    let mut actual =
                        Texture::new(&mut actual_bytes, 6, 6, format).expect("valid pixel storage");
                    actual.stride = 28;
                    actual.alpha_mode = AlphaMode::Blend;
                    let clip_start = if cropped { 1 + scale } else { 0 };
                    let clip_end = if cropped { 1 + 2 * scale } else { 6 };
                    for y in 1..1 + 2 * scale {
                        for x in 1..1 + 2 * scale {
                            if x < clip_start || y < clip_start || x >= clip_end || y >= clip_end {
                                continue;
                            }
                            let color = source
                                .read_pixels()
                                .unwrap()
                                .get_pixel(1 + (x - 1) / scale, 1 + (y - 1) / scale);
                            reference
                                .pixels_mut()
                                .unwrap()
                                .blend_pixel_int(x, y, &color, color.a);
                        }
                    }
                    let allocations = tracked_allocations(|| {
                        let blit = if scale == 1 {
                            blit_1to1_fast
                        } else {
                            blit_2to2_fast
                        };
                        blit(
                            &mut actual.pixels_mut().unwrap(),
                            &source.read_pixels().unwrap(),
                            1,
                            1,
                            2,
                            2,
                            1,
                            1,
                            clip_start,
                            clip_start,
                            clip_end,
                            clip_end,
                        );
                    });
                    assert_eq!(allocations, 0);
                    assert_eq!(
                        actual.read_pixels().unwrap().bytes(),
                        reference.read_pixels().unwrap().bytes(),
                        "format={format:?}, scale={scale}, source_alpha={source_alpha:?}, destination_alpha={destination_alpha}, cropped={cropped}"
                    );
                }
            }
        }
    }
}

#[test]
fn integer_blits_match_pixel_blending_in_every_destination_format() {
    for format in [
        ColorFormat::RGBA8888,
        ColorFormat::BGRA8888,
        ColorFormat::RGB888,
        ColorFormat::RGB565,
        ColorFormat::RGB565Swapped,
    ] {
        for alpha_mode in [AlphaMode::Opaque, AlphaMode::Blend] {
            for scale in [1, 2] {
                for source_alpha in 0..=255 {
                    let source_color = Color::rgba(201, 37, 9, source_alpha);
                    let destination_color = Color::rgba(17, 101, 233, 96);
                    let mut source_bytes = [0u8; 4];
                    let mut source = Texture::new(&mut source_bytes, 1, 1, ColorFormat::RGBA8888)
                        .expect("valid pixel storage");
                    source.pixels_mut().unwrap().set_pixel(0, 0, &source_color);
                    let mut destination_bytes = [0u8; 16];
                    let mut destination = Texture::new(&mut destination_bytes, 2, 2, format)
                        .expect("valid pixel storage");
                    destination.alpha_mode = alpha_mode;
                    for y in 0..2 {
                        for x in 0..2 {
                            destination
                                .pixels_mut()
                                .unwrap()
                                .set_pixel(x, y, &destination_color);
                        }
                    }
                    let mut expected_bytes = [0u8; 16];
                    let mut reference = Texture::new(&mut expected_bytes, 2, 2, format).unwrap();
                    reference.alpha_mode = alpha_mode;
                    for y in 0..2 {
                        for x in 0..2 {
                            reference
                                .pixels_mut()
                                .unwrap()
                                .set_pixel(x, y, &destination_color);
                            if x < scale && y < scale {
                                reference.pixels_mut().unwrap().blend_pixel_int(
                                    x,
                                    y,
                                    &source_color,
                                    source_alpha,
                                );
                            }
                        }
                    }
                    let blit = if scale == 1 {
                        blit_1to1_fast
                    } else {
                        blit_2to2_fast
                    };
                    blit(
                        &mut destination.pixels_mut().unwrap(),
                        &source.read_pixels().unwrap(),
                        0,
                        0,
                        1,
                        1,
                        0,
                        0,
                        0,
                        0,
                        2,
                        2,
                    );
                    assert_eq!(
                        destination.read_pixels().unwrap().bytes(),
                        reference.read_pixels().unwrap().bytes(),
                        "{format:?}, {alpha_mode:?}, scale={scale}, alpha={source_alpha}"
                    );
                }
            }
        }
    }
}

#[test]
fn indexed_i4_blit_dda_matches_reference_with_run_batching_and_zero_allocs() {
    // 4x4 I4 indexed texture: row 0 fully opaque (tests vertical row memcpy reuse),
    // rows 1..3 mix transparent (0), translucent (1), and opaque (2, 3) entries.
    let mut palette = [0u8; 16 * 4];
    palette[0..4].copy_from_slice(&[0, 0, 0, 0]);
    palette[4..8].copy_from_slice(&[32, 160, 255, 140]);
    palette[8..12].copy_from_slice(&[240, 80, 40, 255]);
    palette[12..16].copy_from_slice(&[90, 220, 120, 255]);
    let indices: [u8; 8] = [
        0x23, 0x32, // row 0: all opaque
        0x01, 0x20, // row 1: transparent + translucent + opaque + transparent
        0x11, 0x33, // row 2: translucent + opaque
        0x00, 0x02, // row 3: mostly transparent
    ];
    let src_tex = Texture::from_indexed(
        &indices,
        4,
        4,
        crate::render::texture::IndexedFormat::I4,
        &palette,
    )
    .unwrap();
    let src_pixels = src_tex.read_pixels().unwrap();

    for format in [
        ColorFormat::RGBA8888,
        ColorFormat::BGRA8888,
        ColorFormat::RGB565,
        ColorFormat::RGB888,
    ] {
        for alpha_mode in [AlphaMode::Opaque, AlphaMode::Blend] {
            for (dx0, dy0, dw, dh) in [(-4, -3, 36, 36), (2, 1, 18, 14), (3, 2, 2, 3)] {
                for opa in [255u8, 173u8] {
                    let (w, h) = (24u16, 20u16);
                    let stride = usize::from(w) * format.bytes_per_pixel() + 5;
                    let byte_len = stride * usize::from(h);
                    let mut actual_buf = alloc::vec![37u8; byte_len];
                    let mut expected_buf = actual_buf.clone();
                    let mut actual = Texture::new(&mut actual_buf, w, h, format)
                        .unwrap()
                        .with_stride(stride)
                        .unwrap();
                    actual.alpha_mode = alpha_mode;
                    let mut reference = Texture::new(&mut expected_buf, w, h, format)
                        .unwrap()
                        .with_stride(stride)
                        .unwrap();
                    reference.alpha_mode = alpha_mode;

                    let (cx0, cy0, cx1, cy1) = (1, 1, 22, 18);
                    let allocations = tracked_allocations(|| {
                        blit_dda(
                            &mut actual.pixels_mut().unwrap(),
                            &src_pixels,
                            0,
                            0,
                            4,
                            4,
                            dx0,
                            dy0,
                            dw,
                            dh,
                            cx0,
                            cy0,
                            cx1,
                            cy1,
                            opa,
                            None,
                        );
                    });
                    assert_eq!(allocations, 0);

                    let sx_step = crate::render::sampling::dda_step(4, dw);
                    let sy_step = crate::render::sampling::dda_step(4, dh);
                    let mut ref_px = reference.pixels_mut().unwrap();
                    let mut sy_acc = 0u32;
                    for drow in 0..dh {
                        let iy = dy0 + drow;
                        let sy = (sy_acc >> 16) as i32;
                        sy_acc = sy_acc.wrapping_add(sy_step);
                        if iy < cy0 || iy >= cy1 {
                            continue;
                        }
                        let mut sx_acc = 0u32;
                        for dcol in 0..dw {
                            let ix = dx0 + dcol;
                            let sx = (sx_acc >> 16) as i32;
                            sx_acc = sx_acc.wrapping_add(sx_step);
                            if ix < cx0 || ix >= cx1 {
                                continue;
                            }
                            let c = src_pixels.get_pixel(sx, sy);
                            let eff = ((u16::from(c.a) * u16::from(opa)) / 255) as u8;
                            if eff == 255 {
                                ref_px.set_pixel(ix, iy, &c);
                            } else if eff > 0 {
                                ref_px.blend_pixel_int(ix, iy, &c, eff);
                            }
                        }
                    }

                    assert_eq!(
                        actual.read_pixels().unwrap().bytes(),
                        reference.read_pixels().unwrap().bytes(),
                        "format={format:?} alpha_mode={alpha_mode:?} dst=({dx0},{dy0},{dw},{dh}) opa={opa}"
                    );
                }
            }
        }
    }
}

#[test]
fn rounded_source_over_blit_matches_composite_dda_across_circles_scales_and_zero_allocs() {
    use crate::render::command::CompositeMode;
    use crate::types::Fixed;

    let mut src_buf = alloc::vec![0u8; 16 * 16 * 4];
    for y in 0..16usize {
        for x in 0..16usize {
            let off = (y * 16 + x) * 4;
            src_buf[off] = (x * 16) as u8;
            src_buf[off + 1] = (y * 16) as u8;
            src_buf[off + 2] = ((x + y) * 8) as u8;
            src_buf[off + 3] = if (x + y) % 7 == 0 { 160 } else { 255 };
        }
    }
    let src_tex = Texture::new(&mut src_buf, 16, 16, ColorFormat::RGBA8888).unwrap();
    let src_pixels = src_tex.read_pixels().unwrap();

    for format in [ColorFormat::RGBA8888, ColorFormat::RGB565] {
        for alpha_mode in [AlphaMode::Opaque, AlphaMode::Blend] {
            for (dx0, dy0, dw, dh, radius) in [
                (2, 2, 16, 16, Fixed::from_int(8)),   // 1:1 full circle
                (3, 1, 32, 32, Fixed::from_int(16)),  // 2:2 full circle
                (1, 2, 36, 16, Fixed::from_int(8)),   // horizontal capsule
                (-3, -2, 28, 22, Fixed::from_int(6)), // clipped arbitrary scale
                (2, 2, 20, 20, Fixed::from_int(30)),  // clamped over-large radius
            ] {
                for opa in [255u8, 180u8] {
                    let (w, h) = (40u16, 36u16);
                    let bpp = format.bytes_per_pixel();
                    let mut actual_buf = alloc::vec![29u8; usize::from(w) * usize::from(h) * bpp];
                    let mut expected_buf = actual_buf.clone();
                    let mut actual = Texture::new(&mut actual_buf, w, h, format).unwrap();
                    actual.alpha_mode = alpha_mode;
                    let mut reference = Texture::new(&mut expected_buf, w, h, format).unwrap();
                    reference.alpha_mode = alpha_mode;

                    let (cx0, cy0, cx1, cy1) = (1, 1, 38, 34);
                    let allocations = tracked_allocations(|| {
                        blit_rounded_source_over(
                            &mut actual.pixels_mut().unwrap(),
                            &src_pixels,
                            0,
                            0,
                            16,
                            16,
                            dx0,
                            dy0,
                            dw,
                            dh,
                            cx0,
                            cy0,
                            cx1,
                            cy1,
                            opa,
                            radius,
                            false,
                        );
                    });
                    assert_eq!(allocations, 0);

                    blit_composite_dda(
                        &mut reference.pixels_mut().unwrap(),
                        &src_pixels,
                        0,
                        0,
                        16,
                        16,
                        dx0,
                        dy0,
                        dw,
                        dh,
                        cx0,
                        cy0,
                        cx1,
                        cy1,
                        opa,
                        CompositeMode::SourceOver,
                        radius,
                        None,
                    );

                    assert_eq!(
                        actual.read_pixels().unwrap().bytes(),
                        reference.read_pixels().unwrap().bytes(),
                        "format={format:?} alpha_mode={alpha_mode:?} dst=({dx0},{dy0},{dw},{dh}) r={radius:?} opa={opa}"
                    );
                }
            }
        }
    }
}

#[test]
fn indexed_i4_and_i8_integer_blits_match_generic_reference_without_allocating() {
    use crate::render::texture::{IndexedFormat, Region};

    // Build I4 (16-color) and I8 (256-color) palettes mixing alpha=0, translucent, and opaque entries.
    let i4_palette: alloc::vec::Vec<u8> = (0..16u8)
        .flat_map(|i| {
            let a = match i % 4 {
                0 => 0,
                1 => 96,
                2 => 180,
                _ => 255,
            };
            [
                i.wrapping_mul(17),
                240 - i.wrapping_mul(13),
                40 + i.wrapping_mul(11),
                a,
            ]
        })
        .collect();
    let i8_palette: alloc::vec::Vec<u8> = (0..=255u8)
        .flat_map(|i| {
            let a = match i % 5 {
                0 => 0,
                1 => 64,
                2 => 160,
                _ => 255,
            };
            [i, i.wrapping_mul(3), 255 - i, a]
        })
        .collect();

    // 7x5 I4 samples with padded stride=5 (min stride=4).
    let mut i4_samples = [0u8; 5 * 5];
    for y in 0..5usize {
        for x in 0..7usize {
            let idx = ((x * 5 + y * 3 + 1) % 16) as u8;
            let byte = &mut i4_samples[y * 5 + (x >> 1)];
            if (x & 1) == 0 {
                *byte |= idx << 4;
            } else {
                *byte |= idx;
            }
        }
    }
    // 7x5 I8 samples with padded stride=9.
    let mut i8_samples = [0u8; 5 * 9];
    for y in 0..5usize {
        for x in 0..7usize {
            i8_samples[y * 9 + x] = (x * 31 + y * 53 + 7) as u8;
        }
    }

    let i4_tex = Texture::from_indexed(&i4_samples, 7, 5, IndexedFormat::I4, &i4_palette)
        .unwrap()
        .with_stride(5)
        .unwrap();
    // Also test a cropped I4 view starting at odd x=1 so bit_offset == 4 is exercised!
    let i4_crop_region = i4_tex
        .pixels_in(Region::new(1, 0, 5, 5).unwrap())
        .unwrap()
        .unwrap();
    let i4_crop_pixels = i4_crop_region.pixels().unwrap();
    let i8_tex = Texture::from_indexed(&i8_samples, 7, 5, IndexedFormat::I8, &i8_palette)
        .unwrap()
        .with_stride(9)
        .unwrap();

    let sources = [
        (
            "I4-full-even",
            i4_tex.read_pixels().unwrap(),
            0i32,
            5u16,
            4u16,
        ),
        (
            "I4-full-odd",
            i4_tex.read_pixels().unwrap(),
            1i32,
            5u16,
            4u16,
        ),
        ("I4-bit4-crop", i4_crop_pixels, 0i32, 5u16, 4u16),
        ("I8-full", i8_tex.read_pixels().unwrap(), 1i32, 5u16, 4u16),
    ];

    for (label, ref src_pixels, sx0, sw, sh) in sources {
        for scale in [1i32, 2] {
            for format in [
                ColorFormat::RGBA8888,
                ColorFormat::BGRA8888,
                ColorFormat::RGB565,
                ColorFormat::RGB565Swapped,
            ] {
                for alpha_mode in [AlphaMode::Opaque, AlphaMode::Blend] {
                    let mut ref_bytes = [0u8; 16 * 16 * 4];
                    {
                        let mut init = Texture::new(&mut ref_bytes, 16, 16, format).unwrap();
                        let mut p = init.pixels_mut().unwrap();
                        for y in 0..16 {
                            for x in 0..16 {
                                p.set_pixel(
                                    x,
                                    y,
                                    &Color::rgba(
                                        (20 + x * 9) as u8,
                                        (50 + y * 11) as u8,
                                        (120 + (x ^ y) * 5) as u8,
                                        if (x + y) % 3 == 0 {
                                            0
                                        } else if (x + y) % 3 == 1 {
                                            120
                                        } else {
                                            255
                                        },
                                    ),
                                );
                            }
                        }
                    }
                    let mut actual_bytes = ref_bytes;
                    let mut reference = Texture::new(&mut ref_bytes, 16, 16, format).unwrap();
                    reference.alpha_mode = alpha_mode;
                    let mut actual = Texture::new(&mut actual_bytes, 16, 16, format).unwrap();
                    actual.alpha_mode = alpha_mode;

                    let (dx0, dy0) = (2, 2);
                    let (cx0, cy0, cx1, cy1) =
                        (2, 2, 2 + i32::from(sw) * scale, 2 + i32::from(sh) * scale);

                    blit_generic_slow(
                        &mut reference.pixels_mut().unwrap(),
                        src_pixels,
                        sx0,
                        1,
                        sw,
                        sh,
                        dx0,
                        dy0,
                        i32::from(sw) * scale,
                        i32::from(sh) * scale,
                        cx0,
                        cy0,
                        cx1,
                        cy1,
                        255,
                    );

                    let allocs = tracked_allocations(|| {
                        let blit = if scale == 1 {
                            blit_1to1_fast
                        } else {
                            blit_2to2_fast
                        };
                        blit(
                            &mut actual.pixels_mut().unwrap(),
                            src_pixels,
                            sx0,
                            1,
                            sw,
                            sh,
                            dx0,
                            dy0,
                            cx0,
                            cy0,
                            cx1,
                            cy1,
                        );
                    });
                    assert_eq!(
                        allocs, 0,
                        "{label} scale={scale} format={format:?} allocated"
                    );
                    assert_eq!(
                        actual.read_pixels().unwrap().bytes(),
                        reference.read_pixels().unwrap().bytes(),
                        "pixel mismatch for {label} scale={scale} format={format:?} mode={alpha_mode:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn same_format_565_integer_blits_match_generic_in_both_byte_orders() {
    for format in [ColorFormat::RGB565, ColorFormat::RGB565Swapped] {
        let mut src_bytes = [0u8; 8 * 6 * 2];
        {
            let mut src_tex = Texture::new(&mut src_bytes, 8, 6, format).unwrap();
            let mut p = src_tex.pixels_mut().unwrap();
            for y in 0..6 {
                for x in 0..8 {
                    p.set_pixel(
                        x,
                        y,
                        &Color::rgb((x * 31) as u8, (y * 41) as u8, ((x ^ y) * 29) as u8),
                    );
                }
            }
        }
        let src_tex = Texture::new(&mut src_bytes, 8, 6, format).unwrap();
        let src_pixels = src_tex.read_pixels().unwrap();

        for scale in [1i32, 2] {
            let mut ref_bytes = [0x5Au8; 20 * 16 * 2];
            let mut actual_bytes = ref_bytes;
            let mut reference = Texture::new(&mut ref_bytes, 20, 16, format).unwrap();
            let mut actual = Texture::new(&mut actual_bytes, 20, 16, format).unwrap();

            let (sx0, sy0, sw, sh) = (1, 1, 6u16, 4u16);
            let (dx0, dy0) = (3, 2);
            let (cx0, cy0, cx1, cy1) = (
                4,
                3,
                3 + i32::from(sw) * scale - 1,
                2 + i32::from(sh) * scale - 1,
            );

            blit_generic_slow(
                &mut reference.pixels_mut().unwrap(),
                &src_pixels,
                sx0,
                sy0,
                sw,
                sh,
                dx0,
                dy0,
                i32::from(sw) * scale,
                i32::from(sh) * scale,
                cx0,
                cy0,
                cx1,
                cy1,
                255,
            );

            let allocs = tracked_allocations(|| {
                if scale == 1 {
                    blit_1to1_fast(
                        &mut actual.pixels_mut().unwrap(),
                        &src_pixels,
                        sx0,
                        sy0,
                        sw,
                        sh,
                        dx0,
                        dy0,
                        cx0,
                        cy0,
                        cx1,
                        cy1,
                    );
                } else {
                    blit_2to2_fast(
                        &mut actual.pixels_mut().unwrap(),
                        &src_pixels,
                        sx0,
                        sy0,
                        sw,
                        sh,
                        dx0,
                        dy0,
                        cx0,
                        cy0,
                        cx1,
                        cy1,
                    );
                }
            });
            assert_eq!(allocs, 0);
            assert_eq!(
                actual.read_pixels().unwrap().bytes(),
                reference.read_pixels().unwrap().bytes(),
                "mismatch for {format:?} scale={scale}"
            );
        }
    }
}

#[test]
fn fast_and_composite_blits_clamp_out_of_bounds_and_degenerate_inputs() {
    use crate::render::command::CompositeMode;
    use crate::types::Fixed;

    let mut src_bytes = [0xAAu8; 2 * 2 * 4];
    let src_tex = Texture::new(&mut src_bytes, 2, 2, ColorFormat::RGBA8888).unwrap();
    let src_px = src_tex.read_pixels().unwrap();

    let mut dst_bytes = [0x11u8; 4 * 4 * 4];
    let mut dst_tex = Texture::new(&mut dst_bytes, 4, 4, ColorFormat::RGBA8888).unwrap();
    let mut dst_px = dst_tex.pixels_mut().unwrap();

    // Negative / OOB clips & source offsets must never panic.
    blit_1to1_fast(&mut dst_px, &src_px, -1, -1, 4, 4, -2, -2, -5, -5, 10, 10);
    blit_2to2_fast(&mut dst_px, &src_px, -1, -1, 4, 4, -2, -2, -5, -5, 10, 10);
    blit_composite_dda(
        &mut dst_px,
        &src_px,
        0,
        0,
        2,
        2,
        -2,
        -2,
        0,
        4,
        -5,
        -5,
        10,
        10,
        255,
        CompositeMode::Add,
        Fixed::from_int(2),
        None,
    );
    blit_composite_dda(
        &mut dst_px,
        &src_px,
        0,
        0,
        2,
        2,
        -2,
        -2,
        4,
        4,
        -5,
        -5,
        10,
        10,
        200,
        CompositeMode::Add,
        Fixed::from_int(-3),
        None,
    );
}
