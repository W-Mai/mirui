use super::*;
use crate::render::command::CompositeMode;
use crate::render::texture::Texture;

#[test]
fn scaled_row_reuse_preserves_background_alpha_pitch_and_clipping() {
    let mask = [255_u8; 12 * 9];
    for mixed_alpha in [false, true] {
        let mut bytes = [0xAC_u8; 32 * 4];
        for y in 0..4 {
            for x in 0..6 {
                let i = y * 32 + x * 4;
                bytes[i..i + 4].copy_from_slice(&[
                    (17 * x + 31 * y) as u8,
                    (113 + 3 * x + 5 * y) as u8,
                    (19 * x + 7 * y) as u8,
                    if mixed_alpha && y == 2 {
                        [0, 1, 96, 128, 254, 255][x]
                    } else {
                        255
                    },
                ]);
            }
        }
        let mut texture = Texture::from_ref(&bytes, 6, 4, ColorFormat::RGBA8888).unwrap();
        texture.stride = 32;
        let source = texture.read_pixels().unwrap();
        for mode in [AlphaMode::Opaque, AlphaMode::Blend] {
            for opacity in [127, 254, 255] {
                for rect in [(0, 0, 6, 4), (1, 1, 4, 2)] {
                    for destination in [
                        (0, 0, 12, 9),
                        (-3, -2, 13, 10),
                        (3, 2, 6, 5),
                        (0, 0, 6, 4),
                        (2, 3, 3, 2),
                    ] {
                        for clip in [(0, 0, 12, 9), (1, 2, 11, 8), (-5, -6, 19, 20)] {
                            let mut actual = [0xB7_u8; 56 * 9 + 8];
                            for y in 0..9 {
                                for x in 0..12 {
                                    let i = y * 56 + x * 4;
                                    actual[i..i + 4].copy_from_slice(&[
                                        (19 * x) as u8,
                                        (23 * y) as u8,
                                        (7 * x + 17 * y) as u8,
                                        (11 * x + 13 * y) as u8,
                                    ]);
                                }
                            }
                            let mut expected = actual;
                            {
                                let mut fast =
                                    Texture::new(&mut actual, 12, 9, ColorFormat::RGBA8888)
                                        .unwrap();
                                fast.stride = 56;
                                fast.alpha_mode = mode;
                                let mut slow =
                                    Texture::new(&mut expected, 12, 9, ColorFormat::RGBA8888)
                                        .unwrap();
                                slow.stride = 56;
                                slow.alpha_mode = mode;
                                assert_eq!(
                                    crate::test_support::tracked_allocations(|| {
                                        assert!(try_dda(
                                            &mut fast.pixels_mut().unwrap(),
                                            &source,
                                            rect,
                                            destination,
                                            clip,
                                            opacity,
                                            false,
                                        ));
                                    }),
                                    0
                                );
                                let (sx, sy, sw, sh) = rect;
                                let (dx, dy, dw, dh) = destination;
                                let (x0, y0, x1, y1) = clip;
                                super::super::blit_fast::blit_dda(
                                    &mut slow.pixels_mut().unwrap(),
                                    &source,
                                    sx,
                                    sy,
                                    sw,
                                    sh,
                                    dx,
                                    dy,
                                    dw,
                                    dh,
                                    x0.max(0),
                                    y0.max(0),
                                    x1.min(12),
                                    y1.min(9),
                                    opacity,
                                    Some(&mask),
                                );
                            }
                            assert_eq!(
                                actual, expected,
                                "{mixed_alpha} {opacity} {rect:?} {destination:?} {clip:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn packed_rows_match_masked_generic_sampling_with_stride_alpha_clipping_and_invalid_sources() {
    let mut bytes = [0_u8; 32 * 7];
    for y in 0..7 {
        for x in 0..6 {
            let i = y * 32 + x * 4;
            bytes[i..i + 4].copy_from_slice(&[
                (17 * x + 31 * y) as u8,
                (113 + 3 * x + 5 * y) as u8,
                (19 * x + 7 * y) as u8,
                [0, 1, 96, 128, 254, 255][(x + y) % 6],
            ]);
        }
    }
    let mut texture = Texture::from_ref(&bytes, 6, 7, ColorFormat::RGBA8888).unwrap();
    texture.stride = 32;
    let source = texture.read_pixels().unwrap();
    let mask = [255_u8; 12 * 9];
    for mode in [AlphaMode::Opaque, AlphaMode::Blend] {
        for opacity in [0, 1, 127, 254, 255] {
            for source_rect in [(1, 1, 4, 3), (-1, 0, 4, 3), (4, 5, 4, 3)] {
                for (dx, dy, dw, dh) in [
                    (0, 0, 12, 9),
                    (-3, -2, 13, 10),
                    (3, 2, 6, 5),
                    (15, 0, 8, 7),
                    (0, 12, 8, 7),
                ] {
                    let mut actual = [61_u8; 56 * 9 + 8];
                    let mut expected = actual;
                    {
                        let mut fast =
                            Texture::new(&mut actual, 12, 9, ColorFormat::RGBA8888).unwrap();
                        fast.stride = 56;
                        fast.alpha_mode = mode;
                        let mut slow =
                            Texture::new(&mut expected, 12, 9, ColorFormat::RGBA8888).unwrap();
                        slow.stride = 56;
                        slow.alpha_mode = mode;
                        let (sx, sy, sw, sh) = source_rect;
                        let allocations = crate::test_support::tracked_allocations(|| {
                            super::super::blit_fast::blit_dda(
                                &mut fast.pixels_mut().unwrap(),
                                &source,
                                sx,
                                sy,
                                sw,
                                sh,
                                dx,
                                dy,
                                dw,
                                dh,
                                1,
                                1,
                                11,
                                8,
                                opacity,
                                None,
                            )
                        });
                        assert_eq!(allocations, 0);
                        super::super::blit_fast::blit_dda(
                            &mut slow.pixels_mut().unwrap(),
                            &source,
                            sx,
                            sy,
                            sw,
                            sh,
                            dx,
                            dy,
                            dw,
                            dh,
                            1,
                            1,
                            11,
                            8,
                            opacity,
                            Some(&mask),
                        );
                    }
                    assert_eq!(
                        actual,
                        expected,
                        "DDA {opacity} {source_rect:?} {:?}",
                        (dx, dy, dw, dh)
                    );
                }
                for n in [-320, -128, 0, 77, 256] {
                    let mut actual = [61_u8; 56 * 9 + 8];
                    let mut expected = actual;
                    {
                        let mut fast =
                            Texture::new(&mut actual, 12, 9, ColorFormat::RGBA8888).unwrap();
                        fast.stride = 56;
                        fast.alpha_mode = mode;
                        let mut slow =
                            Texture::new(&mut expected, 12, 9, ColorFormat::RGBA8888).unwrap();
                        slow.stride = 56;
                        slow.alpha_mode = mode;
                        let (sx, sy, sw, sh) = source_rect;
                        let rect = (sx, sy, i32::from(sw), i32::from(sh));
                        let area = Rect::new(
                            Fixed::from_ratio(n, 256),
                            Fixed::from_ratio(n + 64, 256),
                            Fixed::from_ratio(1341, 256),
                            Fixed::from_ratio(1207, 256),
                        );
                        let clip = Rect::new(1, 1, 10, 7);
                        assert_eq!(
                            crate::test_support::tracked_allocations(|| {
                                super::super::blit_fractional::blit_fractional(
                                    &mut fast.pixels_mut().unwrap(),
                                    &source,
                                    rect,
                                    area,
                                    clip,
                                    opacity,
                                    Fixed::ZERO,
                                    CompositeMode::SourceOver,
                                    None,
                                )
                            }),
                            0
                        );
                        super::super::blit_fractional::blit_fractional(
                            &mut slow.pixels_mut().unwrap(),
                            &source,
                            rect,
                            area,
                            clip,
                            opacity,
                            Fixed::ZERO,
                            CompositeMode::SourceOver,
                            Some(&mask),
                        );
                    }
                    assert_eq!(actual, expected, "fractional {opacity} {source_rect:?} {n}");
                }
            }
        }
    }
}

#[test]
fn fractional_row_reuse_preserves_edge_blending_and_background_gradient() {
    let mut src_bytes = [0xFF_u8; 24 * 4];
    for y in 0..4 {
        for x in 0..6 {
            let i = y * 24 + x * 4;
            src_bytes[i..i + 4].copy_from_slice(&[
                (29 * x + 13 * y) as u8,
                (71 + 17 * x + 19 * y) as u8,
                (211 - 23 * x) as u8,
                if y == 2 {
                    [0, 64, 128, 255, 255, 192][x]
                } else {
                    255
                },
            ]);
        }
    }
    let texture = Texture::from_ref(&src_bytes, 6, 4, ColorFormat::RGBA8888).unwrap();
    let source = texture.read_pixels().unwrap();
    let mask = [255_u8; 20 * 16];

    for mode in [AlphaMode::Opaque, AlphaMode::Blend] {
        for (ox, oy, ow, oh) in [
            (
                Fixed::from_ratio(5, 4),
                Fixed::from_ratio(3, 4),
                Fixed::from_ratio(53, 4),
                Fixed::from_ratio(45, 4),
            ),
            (
                Fixed::from_ratio(-3, 4),
                Fixed::from_ratio(-5, 4),
                Fixed::from_ratio(67, 4),
                Fixed::from_ratio(57, 4),
            ),
        ] {
            let area = Rect::new(ox, oy, ow, oh);
            for clip in [Rect::new(0, 0, 20, 16), Rect::new(2, 2, 14, 11)] {
                let mut actual = [0_u8; 20 * 16 * 4];
                // Fill target with a 2D gradient so any leaked reuse on fractional
                // left/right edge columns immediately fails the byte comparison.
                for y in 0..16 {
                    for x in 0..20 {
                        let i = (y * 20 + x) * 4;
                        actual[i..i + 4].copy_from_slice(&[
                            (x * 11) as u8,
                            (y * 15) as u8,
                            ((x + y) * 7) as u8,
                            (96 + y * 9) as u8,
                        ]);
                    }
                }
                let mut expected = actual;
                {
                    let mut fast =
                        Texture::new(&mut actual, 20, 16, ColorFormat::RGBA8888).unwrap();
                    fast.alpha_mode = mode;
                    let mut slow =
                        Texture::new(&mut expected, 20, 16, ColorFormat::RGBA8888).unwrap();
                    slow.alpha_mode = mode;
                    assert_eq!(
                        crate::test_support::tracked_allocations(|| {
                            super::super::blit_fractional::blit_fractional(
                                &mut fast.pixels_mut().unwrap(),
                                &source,
                                (0, 0, 6, 4),
                                area,
                                clip,
                                255,
                                Fixed::ZERO,
                                CompositeMode::SourceOver,
                                None,
                            )
                        }),
                        0
                    );
                    super::super::blit_fractional::blit_fractional(
                        &mut slow.pixels_mut().unwrap(),
                        &source,
                        (0, 0, 6, 4),
                        area,
                        clip,
                        255,
                        Fixed::ZERO,
                        CompositeMode::SourceOver,
                        Some(&mask),
                    );
                }
                assert_eq!(actual, expected, "{mode:?} area={area:?} clip={clip:?}");
            }
        }
    }
}

#[test]
fn rgba_to_rgb565_dda_and_1to1_match_masked_reference_bit_for_bit() {
    let mask = [255_u8; 15 * 11];
    for dst_fmt in [ColorFormat::RGB565, ColorFormat::RGB565Swapped] {
        for mixed_alpha in [false, true] {
            let mut src_bytes = [0xA5_u8; 32 * 5];
            for y in 0..5 {
                for x in 0..6 {
                    let i = y * 32 + x * 4;
                    src_bytes[i..i + 4].copy_from_slice(&[
                        (23 * x + 37 * y) as u8,
                        (91 + 19 * x + 11 * y) as u8,
                        (211 - 29 * x + 7 * y) as u8,
                        if mixed_alpha && (y == 1 || y == 3) {
                            [0, 1, 73, 128, 254, 255][x]
                        } else {
                            255
                        },
                    ]);
                }
            }
            let mut src_tex = Texture::from_ref(&src_bytes, 6, 5, ColorFormat::RGBA8888).unwrap();
            src_tex.stride = 32;
            let source = src_tex.read_pixels().unwrap();

            for mode in [AlphaMode::Opaque, AlphaMode::Blend] {
                for opacity in [0, 1, 127, 254, 255] {
                    for rect in [(0, 0, 6, 5), (1, 1, 4, 3)] {
                        for destination in [
                            (0, 0, 15, 11),  // upscale both axes (9-slice center)
                            (0, 0, 6, 11),   // 1:1 X, upscale Y (9-slice vertical edge)
                            (0, 0, 15, 5),   // upscale X, 1:1 Y (9-slice horizontal edge)
                            (-2, -3, 13, 9), // negative origin + odd width
                            (2, 1, 3, 2),    // downscale both axes
                            (1, 2, 5, 3),    // odd downscale
                            (0, 0, 6, 5),    // 1:1
                        ] {
                            for clip in [(0, 0, 15, 11), (1, 2, 14, 10)] {
                                let mut actual = [0x5B_u8; 36 * 11 + 6];
                                for y in 0..11 {
                                    for x in 0..15 {
                                        let i = y * 36 + x * 2;
                                        actual[i] = (x * 17 + y * 9) as u8;
                                        actual[i + 1] = (y * 23 + x * 5) as u8;
                                    }
                                }
                                let mut expected = actual;
                                {
                                    let mut fast =
                                        Texture::new(&mut actual, 15, 11, dst_fmt).unwrap();
                                    fast.stride = 36;
                                    fast.alpha_mode = mode;
                                    let mut slow =
                                        Texture::new(&mut expected, 15, 11, dst_fmt).unwrap();
                                    slow.stride = 36;
                                    slow.alpha_mode = mode;
                                    assert_eq!(
                                        crate::test_support::tracked_allocations(|| {
                                            assert!(try_dda(
                                                &mut fast.pixels_mut().unwrap(),
                                                &source,
                                                rect,
                                                destination,
                                                clip,
                                                opacity,
                                                false,
                                            ));
                                        }),
                                        0
                                    );
                                    let (sx, sy, sw, sh) = rect;
                                    let (dx, dy, dw, dh) = destination;
                                    let (cx0, cy0, cx1, cy1) = clip;
                                    super::super::blit_fast::blit_dda(
                                        &mut slow.pixels_mut().unwrap(),
                                        &source,
                                        sx,
                                        sy,
                                        sw,
                                        sh,
                                        dx,
                                        dy,
                                        dw,
                                        dh,
                                        cx0,
                                        cy0,
                                        cx1,
                                        cy1,
                                        opacity,
                                        Some(&mask),
                                    );
                                }
                                assert_eq!(
                                    actual, expected,
                                    "{dst_fmt:?} mixed={mixed_alpha} mode={mode:?} opa={opacity} rect={rect:?} dst={destination:?} clip={clip:?}"
                                );
                            }
                        }
                    }
                }
            }

            // Also verify 1:1 fast path (including opaque-row 2px batching + odd widths)
            for run_w in [1u16, 4, 5, 6] {
                let mut actual = [0x3C_u8; 36 * 8];
                let mut expected = actual;
                {
                    let mut fast = Texture::new(&mut actual, 15, 8, dst_fmt).unwrap();
                    fast.stride = 36;
                    let mut slow = Texture::new(&mut expected, 15, 8, dst_fmt).unwrap();
                    slow.stride = 36;
                    assert_eq!(
                        crate::test_support::tracked_allocations(|| {
                            super::super::blit_fast::blit_1to1_fast(
                                &mut fast.pixels_mut().unwrap(),
                                &source,
                                0,
                                0,
                                run_w,
                                5,
                                2,
                                1,
                                0,
                                0,
                                15,
                                8,
                            );
                        }),
                        0
                    );
                    super::super::blit_fast::blit_generic_slow(
                        &mut slow.pixels_mut().unwrap(),
                        &source,
                        0,
                        0,
                        run_w,
                        5,
                        2,
                        1,
                        i32::from(run_w),
                        5,
                        0,
                        0,
                        15,
                        8,
                        255,
                    );
                }
                assert_eq!(
                    actual, expected,
                    "1to1 {dst_fmt:?} mixed={mixed_alpha} w={run_w}"
                );
            }
        }
    }
}

#[test]
fn rgb565_same_format_dda_matches_masked_reference_bit_for_bit() {
    let mask = [255_u8; 15 * 11];
    for fmt in [ColorFormat::RGB565, ColorFormat::RGB565Swapped] {
        let mut src_bytes = [0x7E_u8; 20 * 5];
        for y in 0..5 {
            for x in 0..6 {
                let i = y * 20 + x * 2;
                src_bytes[i] = (31 * x + 17 * y) as u8;
                src_bytes[i + 1] = (19 * y + 7 * x) as u8;
            }
        }
        let mut src_tex = Texture::from_ref(&src_bytes, 6, 5, fmt).unwrap();
        src_tex.stride = 20;
        let source = src_tex.read_pixels().unwrap();

        for mode in [AlphaMode::Opaque, AlphaMode::Blend] {
            for opacity in [0, 1, 128, 254, 255] {
                for rect in [(0, 0, 6, 5), (1, 1, 4, 3)] {
                    for destination in [
                        (0, 0, 15, 11),
                        (0, 0, 6, 11),
                        (0, 0, 15, 5),
                        (-2, -1, 11, 9),
                        (2, 1, 3, 2),
                        (1, 2, 5, 3),
                    ] {
                        for clip in [(0, 0, 15, 11), (1, 2, 13, 9)] {
                            let mut actual = [0x42_u8; 36 * 11 + 4];
                            for y in 0..11 {
                                for x in 0..15 {
                                    let i = y * 36 + x * 2;
                                    actual[i] = (x * 13 + y * 3) as u8;
                                    actual[i + 1] = (y * 29 + x * 11) as u8;
                                }
                            }
                            let mut expected = actual;
                            {
                                let mut fast = Texture::new(&mut actual, 15, 11, fmt).unwrap();
                                fast.stride = 36;
                                fast.alpha_mode = mode;
                                let mut slow = Texture::new(&mut expected, 15, 11, fmt).unwrap();
                                slow.stride = 36;
                                slow.alpha_mode = mode;
                                assert_eq!(
                                    crate::test_support::tracked_allocations(|| {
                                        assert!(try_dda(
                                            &mut fast.pixels_mut().unwrap(),
                                            &source,
                                            rect,
                                            destination,
                                            clip,
                                            opacity,
                                            false,
                                        ));
                                    }),
                                    0
                                );
                                let (sx, sy, sw, sh) = rect;
                                let (dx, dy, dw, dh) = destination;
                                let (cx0, cy0, cx1, cy1) = clip;
                                super::super::blit_fast::blit_dda(
                                    &mut slow.pixels_mut().unwrap(),
                                    &source,
                                    sx,
                                    sy,
                                    sw,
                                    sh,
                                    dx,
                                    dy,
                                    dw,
                                    dh,
                                    cx0,
                                    cy0,
                                    cx1,
                                    cy1,
                                    opacity,
                                    Some(&mask),
                                );
                            }
                            assert_eq!(
                                actual, expected,
                                "{fmt:?} mode={mode:?} opa={opacity} rect={rect:?} dst={destination:?} clip={clip:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn try_dda_fast_blend_565_matches_scalar_within_one_rgb565_lsb_with_zero_allocs() {
    let mut src_rgba = [0u8; 16 * 12 * 4];
    for y in 0..12 {
        for x in 0..16 {
            let i = (y * 16 + x) * 4;
            src_rgba[i] = (x * 17 + y * 5) as u8;
            src_rgba[i + 1] = (y * 21 + x * 9) as u8;
            src_rgba[i + 2] = (255 - x * 11 - y * 7) as u8;
            // Rows 3..9 are fully opaque (exercises hoisted row_opaque fast path);
            // outer rows carry mixed 0 / partial / 255 alpha (exercises per-pixel path).
            src_rgba[i + 3] = if (3..9).contains(&y) {
                255
            } else if x < 2 || x >= 14 {
                0
            } else if x == 2 || x == 13 {
                96
            } else {
                255
            };
        }
    }
    let src_tex = Texture::from_ref(&src_rgba, 16, 12, ColorFormat::RGBA8888).unwrap();
    let src = src_tex.read_pixels().unwrap();

    let mut src_565_buf = [0u8; 16 * 12 * 2];
    for y in 0..12 {
        for x in 0..16 {
            let i = (y * 16 + x) * 2;
            let p = crate::render::math::rgb565_pack(
                (x * 15 + 10) as u8,
                (y * 19 + 12) as u8,
                (220 - x * 8) as u8,
            )
            .to_le_bytes();
            src_565_buf[i] = p[0];
            src_565_buf[i + 1] = p[1];
        }
    }

    for dst_fmt in [ColorFormat::RGB565, ColorFormat::RGB565Swapped] {
        let mut src_565_fmt = src_565_buf;
        if dst_fmt == ColorFormat::RGB565Swapped {
            for px in src_565_fmt.chunks_exact_mut(2) {
                px.swap(0, 1);
            }
        }
        let src_565_tex = Texture::from_ref(&src_565_fmt, 16, 12, dst_fmt).unwrap();
        let src_565 = src_565_tex.read_pixels().unwrap();

        for (label, source) in [("rgba->565", &src), ("565->565", &src_565)] {
            for mode in [AlphaMode::Opaque, AlphaMode::Blend] {
                for opacity in [0u8, 1, 3, 77, 128, 210, 253, 254, 255] {
                    // Covers downscale (0.94x), 1:1, slight spring overshoot (1.06x), and >=2x upscale.
                    for (destination, clip) in [
                        ((0, 0, 15, 11), (0, 0, 40, 30)),
                        ((1, 1, 16, 12), (3, 2, 15, 11)),
                        ((0, 0, 17, 13), (0, 0, 40, 30)),
                        ((0, 0, 34, 26), (4, 3, 30, 23)),
                    ] {
                        let mut fast_buf = [0u8; 40 * 30 * 2];
                        for y in 0..30 {
                            for x in 0..40 {
                                let i = (y * 40 + x) * 2;
                                let p = crate::render::math::rgb565_pack(
                                    (x * 6) as u8,
                                    (y * 8) as u8,
                                    ((x + y) * 3) as u8,
                                );
                                let bytes = if dst_fmt == ColorFormat::RGB565Swapped {
                                    p.to_be_bytes()
                                } else {
                                    p.to_le_bytes()
                                };
                                fast_buf[i] = bytes[0];
                                fast_buf[i + 1] = bytes[1];
                            }
                        }
                        let mut exact_buf = fast_buf;
                        {
                            let mut fast_tex =
                                Texture::new(&mut fast_buf, 40, 30, dst_fmt).unwrap();
                            fast_tex.alpha_mode = mode;
                            let mut exact_tex =
                                Texture::new(&mut exact_buf, 40, 30, dst_fmt).unwrap();
                            exact_tex.alpha_mode = mode;
                            let allocs = crate::test_support::tracked_allocations(|| {
                                assert!(try_dda(
                                    &mut fast_tex.pixels_mut().unwrap(),
                                    source,
                                    (0, 0, 16, 12),
                                    destination,
                                    clip,
                                    opacity,
                                    true,
                                ));
                            });
                            assert_eq!(allocs, 0);
                            assert!(try_dda(
                                &mut exact_tex.pixels_mut().unwrap(),
                                source,
                                (0, 0, 16, 12),
                                destination,
                                clip,
                                opacity,
                                false,
                            ));
                        }
                        for (px_idx, (f_px, e_px)) in fast_buf
                            .chunks_exact(2)
                            .zip(exact_buf.chunks_exact(2))
                            .enumerate()
                        {
                            let fp = if dst_fmt == ColorFormat::RGB565Swapped {
                                u16::from_be_bytes([f_px[0], f_px[1]])
                            } else {
                                u16::from_le_bytes([f_px[0], f_px[1]])
                            };
                            let ep = if dst_fmt == ColorFormat::RGB565Swapped {
                                u16::from_be_bytes([e_px[0], e_px[1]])
                            } else {
                                u16::from_le_bytes([e_px[0], e_px[1]])
                            };
                            if mode == AlphaMode::Blend
                                || opacity == 0
                                || (label == "565->565" && opacity == 255)
                            {
                                assert_eq!(
                                    fp, ep,
                                    "{label} {dst_fmt:?} {mode:?} opa={opacity} dst={destination:?} clip={clip:?} px={px_idx}"
                                );
                            } else {
                                let dr = ((fp >> 11) & 0x1F).abs_diff((ep >> 11) & 0x1F);
                                let dg = ((fp >> 5) & 0x3F).abs_diff((ep >> 5) & 0x3F);
                                let db = (fp & 0x1F).abs_diff(ep & 0x1F);
                                assert!(
                                    dr <= 1 && dg <= 2 && db <= 1,
                                    "{label} {dst_fmt:?} {mode:?} opa={opacity} dst={destination:?} clip={clip:?} px={px_idx} dr={dr} dg={dg} db={db}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
