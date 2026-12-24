use super::*;

#[test]
fn solid_spans_match_scalar_writes_for_all_formats_modes_and_tails() {
    for format in [
        ColorFormat::RGBA8888,
        ColorFormat::BGRA8888,
        ColorFormat::RGB888,
        ColorFormat::RGB565,
        ColorFormat::RGB565Swapped,
    ] {
        for mode in [AlphaMode::Opaque, AlphaMode::Blend] {
            for alpha in [0, 1, 17, 127, 128, 254, 255] {
                for length in 0..=33 {
                    for prefix in 0..=4 {
                        let color = Color::rgba(19, 254, 87, 41);
                        let mut actual = [0_u8; 148];
                        for (i, byte) in actual.iter_mut().enumerate() {
                            *byte = (i as u8).wrapping_mul(71).wrapping_add(9);
                        }
                        let mut expected = actual;
                        let end = prefix + length * format.bytes_per_pixel();
                        format.blend_solid_span(&mut actual[prefix..end], &color, alpha, mode);
                        for offset in (prefix..end).step_by(format.bytes_per_pixel()) {
                            format.blend_pixel(&mut expected, offset, &color, alpha, mode);
                        }
                        assert_eq!(
                            actual, expected,
                            "{format:?} {mode:?} {alpha} {length} {prefix}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn opaque_blending_kernels_match_all_scalar_channel_inputs() {
    for alpha in 0..=255_u8 {
        for source in 0..=255_u8 {
            for destination in 0..=255_u8 {
                let a = Color::rgba(source, source ^ 0x55, source.rotate_left(3), source ^ alpha);
                let b = Color::rgba(
                    destination,
                    destination ^ 0xAA,
                    destination.rotate_right(2),
                    destination ^ alpha,
                );
                let scalar = |s: u8, d: u8| {
                    let sum = u32::from(s) * u32::from(alpha)
                        + u32::from(d) * (255 - u32::from(alpha))
                        + 127;
                    ((sum + (sum >> 8)) >> 8) as u8
                };
                let expected = Color::rgb(scalar(a.r, b.r), scalar(a.g, b.g), scalar(a.b, b.b));
                assert_eq!(blend_opaque(&a, &b, alpha), expected);
                let mut rgba = [b.r, b.g, b.b, b.a];
                blend_constant_bytes::<4>(&mut rgba, [a.r, a.g, a.b], alpha);
                assert_eq!(rgba, [expected.r, expected.g, expected.b, 255]);
                let mut rgb = [b.r, b.g, b.b];
                blend_constant_bytes::<3>(&mut rgb, [a.r, a.g, a.b], alpha);
                assert_eq!(rgb, [expected.r, expected.g, expected.b]);
            }
        }
    }
}

#[test]
fn packed_writes_preserve_surrounding_bytes_in_every_format() {
    for format in [
        ColorFormat::RGB565,
        ColorFormat::RGB565Swapped,
        ColorFormat::RGB888,
        ColorFormat::RGBA8888,
        ColorFormat::BGRA8888,
    ] {
        for channel in 0..=255 {
            let color = Color::rgba(channel, 255 - channel, channel / 2, channel);
            for offset in 0..=4 {
                let mut bytes = [0xa5; 8];
                format.write_pixel(&mut bytes, offset, &color);
                let end = offset + format.bytes_per_pixel();
                assert!(bytes[..offset].iter().all(|byte| *byte == 0xa5));
                assert!(bytes[end..].iter().all(|byte| *byte == 0xa5));
                assert_eq!(
                    &bytes[offset..end],
                    &format.pack(&color).to_le_bytes()[..format.bytes_per_pixel()]
                );
                let decoded = format.read_pixel(&bytes, offset);
                match format {
                    ColorFormat::RGBA8888 | ColorFormat::BGRA8888 => assert_eq!(decoded, color),
                    ColorFormat::RGB888 => assert_eq!(decoded, Color { a: 255, ..color }),
                    ColorFormat::RGB565 | ColorFormat::RGB565Swapped => {
                        assert_eq!(decoded.a, 255);
                        assert!(decoded.r.abs_diff(color.r) <= 7);
                        assert!(decoded.g.abs_diff(color.g) <= 3);
                        assert!(decoded.b.abs_diff(color.b) <= 7);
                    }
                }
            }
        }
    }
}

#[test]
fn every_rgb565_encoding_roundtrips_in_both_byte_orders() {
    for encoded in 0..=u16::MAX {
        let little = encoded.to_le_bytes();
        let big = encoded.to_be_bytes();
        let color = ColorFormat::RGB565.read_pixel(&little, 0);
        assert_eq!(color, ColorFormat::RGB565Swapped.read_pixel(&big, 0));
        let mut bytes = [0; 2];
        ColorFormat::RGB565.write_pixel(&mut bytes, 0, &color);
        assert_eq!(bytes, little);
        ColorFormat::RGB565Swapped.write_pixel(&mut bytes, 0, &color);
        assert_eq!(bytes, big);
    }
}

#[test]
fn shared_565_helpers_match_scalar_blending_in_both_byte_orders() {
    let color = Color::rgba(213, 142, 77, 99);
    for (format, swapped) in [
        (ColorFormat::RGB565, false),
        (ColorFormat::RGB565Swapped, true),
    ] {
        let packed = pack_565(&color, swapped);
        let mut expected_px = [0u8; 2];
        format.write_pixel(&mut expected_px, 0, &color);
        assert_eq!(packed, expected_px);

        for alpha in [1u8, 63, 128, 173, 254] {
            for seed in [0x0000u16, 0x1234, 0x7BEF, 0xF81F, 0xFFFF] {
                let mut fast = if swapped {
                    seed.to_be_bytes()
                } else {
                    seed.to_le_bytes()
                };
                let mut scalar = fast;
                blend_565_pixel(&mut fast, &color, alpha, swapped);
                format.blend_pixel(&mut scalar, 0, &color, alpha, AlphaMode::Opaque);
                assert_eq!(fast, scalar, "{format:?} alpha={alpha} seed={seed:#x}");
            }
        }
    }
}

#[test]
fn fast_565_swar_matches_invariants_bounds_and_span_parity() {
    for (n, &entry) in COV4_A5.iter().enumerate() {
        assert_eq!(entry, ((n as u32) * 17 + 4) >> 3);
    }

    for swapped in [false, true] {
        for color in [
            Color::rgb(0, 0, 0),
            Color::rgb(255, 255, 255),
            Color::rgb(213, 142, 77),
            Color::rgb(17, 250, 231),
        ] {
            for alpha in [0u8, 1, 3, 4, 17, 64, 127, 128, 192, 251, 252, 254, 255] {
                let mut span_buf = [0u8; 34];
                for (i, b) in span_buf.iter_mut().enumerate() {
                    *b = (i as u8).wrapping_mul(53).wrapping_add(11);
                }
                let mut per_px = span_buf;
                blend_565_span_fast(&mut span_buf, &color, alpha, swapped);
                for chunk in per_px.chunks_exact_mut(2) {
                    blend_565_pixel_fast(chunk, &color, alpha, swapped);
                }
                assert_eq!(span_buf, per_px, "swapped={swapped} alpha={alpha}");

                // Verify identity and 8-bit error bounds against exact RGB565 blend.
                let src_le = crate::render::math::rgb565_pack(color.r, color.g, color.b);
                let a5 = (u32::from(alpha) + 4) >> 3;
                assert_eq!(blend_565_u16_fast_a5(src_le, src_le, a5), src_le);
                assert_eq!(blend_565_u16_fast_a5(0x5A5A, src_le, 0), 0x5A5A);
                assert_eq!(blend_565_u16_fast_a5(0x5A5A, src_le, 32), src_le);

                for dst_le in [0x0000u16, 0x001F, 0x07E0, 0xF800, 0x7BEF, 0xFFFF] {
                    let mut fast_px = if swapped {
                        dst_le.to_be_bytes()
                    } else {
                        dst_le.to_le_bytes()
                    };
                    let mut exact_px = fast_px;
                    blend_565_pixel_fast(&mut fast_px, &color, alpha, swapped);
                    blend_565_pixel(&mut exact_px, &color, alpha, swapped);
                    let f = if swapped {
                        u16::from_be_bytes(fast_px)
                    } else {
                        u16::from_le_bytes(fast_px)
                    };
                    let e = if swapped {
                        u16::from_be_bytes(exact_px)
                    } else {
                        u16::from_le_bytes(exact_px)
                    };
                    assert!(((f >> 11) & 0x1F).abs_diff((e >> 11) & 0x1F) <= 1);
                    assert!(((f >> 5) & 0x3F).abs_diff((e >> 5) & 0x3F) <= 2);
                    assert!((f & 0x1F).abs_diff(e & 0x1F) <= 1);
                }
            }
        }
    }
}
