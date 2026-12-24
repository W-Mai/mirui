use super::*;

fn pt(x: f32, y: f32) -> Point {
    Point {
        x: Fixed::from_f32(x),
        y: Fixed::from_f32(y),
    }
}

fn square_cw() -> [Point; 4] {
    [pt(0.0, 0.0), pt(10.0, 0.0), pt(10.0, 10.0), pt(0.0, 10.0)]
}

fn cov_at(edges: &[PreparedEdge; 4], px: i32, py: i32) -> Fixed {
    let cx = Fixed::from_int(px) + Fixed::HALF;
    let cy = Fixed::from_int(py) + Fixed::HALF;
    let row = EdgeRowState::new(edges, cx, cy);
    quad_pixel_coverage_row(edges, None, cx, cy, &row)
}

#[test]
fn straight_quad_center_cov_is_full() {
    let q = square_cw();
    let edges = prepare_quad_edges(&q, true);
    assert_eq!(cov_at(&edges, 5, 5), Fixed::ONE);
}

#[test]
fn straight_quad_outside_cov_is_zero() {
    let q = square_cw();
    let edges = prepare_quad_edges(&q, true);
    assert_eq!(cov_at(&edges, 20, 20), Fixed::ZERO);
}

// Partial coverage only makes sense under `quad-aa`; the binary
// fallback returns 0 or 1, never anything in between.
#[cfg(feature = "quad-aa")]
#[test]
fn straight_quad_edge_half_cov() {
    // Shift right edge so it falls through pixel (9, 5) center.
    let q = [pt(0.0, 0.0), pt(9.5, 0.0), pt(9.5, 10.0), pt(0.0, 10.0)];
    let edges = prepare_quad_edges(&q, true);
    let cov = cov_at(&edges, 9, 5);
    assert!((cov.to_f32() - 0.5).abs() < 0.05, "cov = {}", cov.to_f32());
}

#[test]
fn straight_quad_ccw_still_inside() {
    let q = [pt(0.0, 0.0), pt(0.0, 10.0), pt(10.0, 10.0), pt(10.0, 0.0)];
    let cw = shoelace_is_cw(&q);
    assert!(!cw);
    let edges = prepare_quad_edges(&q, cw);
    assert_eq!(cov_at(&edges, 5, 5), Fixed::ONE);
}

#[test]
fn shoelace_cw_positive() {
    assert!(shoelace_is_cw(&square_cw()));
}

#[test]
fn huge_perspective_quad_does_not_overflow_shoelace_or_edges() {
    // Vertices spanning 12_000 px × 12_000 px (area 144M >> Fixed::MAX = 8.38M)
    // and extreme 100_000 px edge (used to underflow inv_len to 0).
    let q = [
        pt(-4000.0, -4000.0),
        pt(8000.0, -4000.0),
        pt(8000.0, 8000.0),
        pt(-4000.0, 8000.0),
    ];
    assert!(shoelace_signed_area2(&q) > 0);
    assert!(shoelace_is_cw(&q));
    let edges = prepare_quad_edges(&q, true);
    assert_eq!(cov_at(&edges, 640, 360), Fixed::ONE);

    let huge_edge = [
        pt(-50_000.0, 0.0),
        pt(50_000.0, 0.0),
        pt(50_000.0, 50_000.0),
        pt(-50_000.0, 50_000.0),
    ];
    assert!(shoelace_is_cw(&huge_edge));
    let huge_edges = prepare_quad_edges(&huge_edge, true);
    assert_eq!(cov_at(&huge_edges, 10, 10), Fixed::ONE);
}

#[test]
fn degenerate_zero_length_edge_keeps_full_interior_and_zero_area_detected() {
    // Triangle encoded as 4-vertex quad with duplicated last vertex.
    let tri = [pt(0.0, 0.0), pt(20.0, 0.0), pt(10.0, 20.0), pt(10.0, 20.0)];
    let area2 = shoelace_signed_area2(&tri);
    assert!(area2 > 0);
    let edges = prepare_quad_edges(&tri, true);
    assert_eq!(cov_at(&edges, 10, 5), Fixed::ONE);
    assert_eq!(cov_at(&edges, 1, 15), Fixed::ZERO);

    // Zero-area collapsed quad.
    let collapsed = [pt(0.0, 0.0), pt(20.0, 0.0), pt(20.0, 0.0), pt(0.0, 0.0)];
    assert_eq!(shoelace_signed_area2(&collapsed), 0);
}

#[test]
fn sw_renderer_respects_color_alpha_and_transformed_blit_opa() {
    use crate::render::backends::sw::SwRenderer;
    use crate::render::canvas::Canvas;
    use crate::render::command::{CompositeMode, DrawCommand};
    use crate::render::texture::{ColorFormat, Texture};
    use crate::types::{Color, PhysicalRect, Rect, Transform, Viewport};

    let black = Color::rgb(0, 0, 0);
    let clip = Rect::new(0, 0, 32, 32);
    let clear_rect = PhysicalRect::new(0, 0, 32, 32).unwrap();

    // 1. Rounded border with translucent color.a and opa=255: corners must match straight edges.
    let mut target_buf = alloc::vec![0u8; 32 * 32 * 4];
    {
        let target = Texture::new(&mut target_buf, 32, 32, ColorFormat::RGBA8888).unwrap();
        let mut r = SwRenderer::new(target);
        r.viewport = Viewport::new(32, 32, Fixed::ONE);
        r.clear(&clear_rect, &black);
        r.draw(
            &DrawCommand::Border {
                area: Rect::new(2, 2, 28, 28),
                width: Fixed::from_int(3),
                color: Color::rgba(200, 0, 0, 128),
                radius: Fixed::from_int(6),
                opa: 255,
                transform: Transform::IDENTITY,
                quad: None,
            },
            &clip,
        );
    }
    let read_px = |buf: &[u8], x: usize, y: usize| -> Color {
        let i = (y * 32 + x) * 4;
        Color::rgba(buf[i], buf[i + 1], buf[i + 2], buf[i + 3])
    };
    let straight_r = read_px(&target_buf, 16, 3).r;
    // Corner pixels along the rounded arc must never exceed straight-edge brightness.
    for y in 2..10 {
        for x in 2..10 {
            let px = read_px(&target_buf, x, y);
            assert!(
                px.r <= straight_r + 1,
                "rounded border corner ({x},{y}) over-bright: {} > {straight_r}",
                px.r
            );
        }
    }
    assert!(
        straight_r > 80 && straight_r < 120,
        "straight_r={straight_r}"
    );

    // 2. Quad fill (both cornerless and rounded) respects color.a.
    let quad_pts = [pt(4.0, 4.0), pt(28.0, 4.0), pt(28.0, 28.0), pt(4.0, 28.0)];
    {
        let target = Texture::new(&mut target_buf, 32, 32, ColorFormat::RGBA8888).unwrap();
        let mut r = SwRenderer::new(target);
        r.viewport = Viewport::new(32, 32, Fixed::ONE);
        r.clear(&clear_rect, &black);
        r.draw(
            &DrawCommand::Fill {
                area: Rect::new(4, 4, 24, 24),
                color: Color::rgba(200, 0, 0, 128),
                radius: Fixed::ZERO,
                opa: 255,
                transform: Transform::IDENTITY,
                quad: Some(quad_pts),
            },
            &clip,
        );
    }
    let q_r = read_px(&target_buf, 16, 16).r;
    assert!(q_r > 80 && q_r < 120, "quad fill ignored color.a: r={q_r}");

    // 3. Transformed blit respects DrawCommand::Blit.opa.
    let mut src_buf = alloc::vec![0u8; 16 * 16 * 4];
    for px in src_buf.chunks_exact_mut(4) {
        px.copy_from_slice(&[200, 0, 0, 255]);
    }
    let src = Texture::new(&mut src_buf, 16, 16, ColorFormat::RGBA8888).unwrap();
    {
        let target = Texture::new(&mut target_buf, 32, 32, ColorFormat::RGBA8888).unwrap();
        let mut r = SwRenderer::new(target);
        r.viewport = Viewport::new(32, 32, Fixed::ONE);
        r.clear(&clear_rect, &black);
        let tf = Transform::translate(Fixed::from_int(16), Fixed::from_int(16))
            .compose(&Transform::rotate_deg(Fixed::from_int(45)))
            .compose(&Transform::translate(
                Fixed::from_int(-8),
                Fixed::from_int(-8),
            ));
        r.draw_transformed(
            &DrawCommand::Blit {
                pos: Point::ZERO,
                size: Point::new(Fixed::from_int(16), Fixed::from_int(16)),
                transform: Transform::IDENTITY,
                quad: None,
                texture: &src,
                src_rect: None,
                opa: 128,
                radius: Fixed::ZERO,
                composite: CompositeMode::SourceOver,
            },
            &clip,
            &tf,
        );
    }
    let b_r = read_px(&target_buf, 16, 16).r;
    assert!(
        b_r > 80 && b_r < 120,
        "transformed blit ignored opa: r={b_r}"
    );
}

#[cfg(feature = "std")]
#[test]
fn sw_quad_fill_and_transformed_blit_allocate_zero_bytes() {
    use crate::render::backends::sw::SwRenderer;
    use crate::render::command::{CompositeMode, DrawCommand};
    use crate::render::texture::{ColorFormat, Texture};
    use crate::types::{Color, Rect, Transform, Viewport};

    let mut target_buf = alloc::vec![0u8; 32 * 32 * 4];
    let mut src_buf = alloc::vec![200u8; 16 * 16 * 4];
    let src = Texture::new(&mut src_buf, 16, 16, ColorFormat::RGBA8888).unwrap();
    let target = Texture::new(&mut target_buf, 32, 32, ColorFormat::RGBA8888).unwrap();
    let mut r = SwRenderer::new(target);
    r.viewport = Viewport::new(32, 32, Fixed::ONE);

    let clip = Rect::new(0, 0, 32, 32);
    let quad_pts = [pt(4.0, 4.0), pt(28.0, 4.0), pt(28.0, 28.0), pt(4.0, 28.0)];
    let tf = Transform::translate(Fixed::from_int(16), Fixed::from_int(16))
        .compose(&Transform::rotate_deg(Fixed::from_int(30)))
        .compose(&Transform::translate(
            Fixed::from_int(-8),
            Fixed::from_int(-8),
        ));

    let allocs = crate::test_support::tracked_allocations(|| {
        r.draw(
            &DrawCommand::Fill {
                area: Rect::new(4, 4, 24, 24),
                color: Color::rgba(200, 0, 0, 128),
                radius: Fixed::from_int(4),
                opa: 255,
                transform: Transform::IDENTITY,
                quad: Some(quad_pts),
            },
            &clip,
        );
        r.draw_transformed(
            &DrawCommand::Blit {
                pos: Point::ZERO,
                size: Point::new(16, 16),
                transform: Transform::IDENTITY,
                quad: None,
                texture: &src,
                src_rect: None,
                opa: 180,
                radius: Fixed::ZERO,
                composite: CompositeMode::SourceOver,
            },
            &clip,
            &tf,
        );
    });
    assert_eq!(
        allocs, 0,
        "SW quad fill and transformed blit must allocate 0 bytes"
    );
}

#[test]
fn interior_span_and_advance_match_per_pixel_edge_evaluation() {
    let quads = [
        square_cw(),
        [pt(2.3, 1.7), pt(17.4, 4.2), pt(14.8, 19.1), pt(0.6, 15.9)],
        // CCW winding
        [pt(0.6, 15.9), pt(14.8, 19.1), pt(17.4, 4.2), pt(2.3, 1.7)],
        // Degenerate triangle encoded as quad
        [pt(1.0, 1.0), pt(18.0, 2.0), pt(9.0, 17.0), pt(9.0, 17.0)],
    ];
    for q in quads {
        let cw = shoelace_is_cw(&q);
        let edges = prepare_quad_edges(&q, cw);
        for py in -2..22 {
            let py_f = Fixed::from_int(py) + Fixed::HALF;
            let x_l = -2;
            let x_r = 22;
            let cx0 = Fixed::from_int(x_l) + Fixed::HALF;
            let row0 = EdgeRowState::new(&edges, cx0, py_f);
            let (int_x0, int_x1) = row0.interior_span(&edges, x_l, x_r);
            assert!(int_x0 >= x_l && int_x0 <= int_x1 && int_x1 <= x_r);

            let mut stepped = EdgeRowState::new(&edges, cx0, py_f);
            for px in x_l..x_r {
                let cx = Fixed::from_int(px) + Fixed::HALF;
                let cov = quad_pixel_coverage_row(&edges, None, cx, py_f, &stepped);
                if px >= int_x0 && px < int_x1 {
                    assert_eq!(cov, Fixed::ONE, "py={py} px={px} in [{int_x0},{int_x1})");
                }
                stepped.step(&edges);
            }
            // Verify advance matches N individual steps bit-for-bit.
            let mut jumped = EdgeRowState::new(&edges, cx0, py_f);
            jumped.advance(&edges, x_r - x_l);
            assert_eq!(jumped.raw, stepped.raw, "py={py}");
        }
    }
}

#[test]
fn transformed_fill_and_blit_match_brute_force_reference_bit_exact() {
    use crate::render::backends::sw::transformed::{blit_transformed, fill_rect_transformed};
    use crate::render::texture::{AlphaMode, ColorFormat, Texture};
    use crate::types::{Color, Rect, Transform};

    // Build varied RGBA8888 and RGB565Swapped source textures (13x11 non-power-of-two).
    let (sw, sh) = (13u16, 11u16);
    let mut src_rgba_buf = alloc::vec![0u8; sw as usize * sh as usize * 4];
    let mut src_565_buf = alloc::vec![0u8; sw as usize * sh as usize * 2];
    for y in 0..sh as usize {
        for x in 0..sw as usize {
            let r = ((x * 23 + y * 7) & 0xFF) as u8;
            let g = ((x * 11 + y * 29) & 0xFF) as u8;
            let b = ((x * 31 + y * 13) & 0xFF) as u8;
            let a = if (x + y) % 5 == 0 {
                0
            } else if (x + y) % 3 == 0 {
                255
            } else {
                ((x * 19 + y * 41) & 0xFF) as u8
            };
            let i4 = (y * sw as usize + x) * 4;
            src_rgba_buf[i4..i4 + 4].copy_from_slice(&[r, g, b, a]);
            let px565 = crate::render::math::rgb565_pack(r, g, b).to_be_bytes();
            let i2 = (y * sw as usize + x) * 2;
            src_565_buf[i2..i2 + 2].copy_from_slice(&px565);
        }
    }
    let src_rgba = Texture::new(&mut src_rgba_buf, sw, sh, ColorFormat::RGBA8888).unwrap();
    let src_565 = Texture::new(&mut src_565_buf, sw, sh, ColorFormat::RGB565Swapped).unwrap();

    let transforms = [
        Transform::IDENTITY,
        Transform::translate(Fixed::from_int(16), Fixed::from_int(16))
            .compose(&Transform::rotate_deg(Fixed::from_int(37)))
            .compose(&Transform::scale(
                Fixed::from_f32(1.37),
                Fixed::from_f32(0.83),
            ))
            .compose(&Transform::translate(
                Fixed::from_int(-9),
                Fixed::from_int(-7),
            )),
        Transform::translate(Fixed::from_int(20), Fixed::from_int(16))
            .compose(&Transform::rotate_deg(Fixed::from_int(90)))
            .compose(&Transform::translate(
                Fixed::from_int(-8),
                Fixed::from_int(-8),
            )),
        Transform::translate(Fixed::from_int(24), Fixed::from_int(20))
            .compose(&Transform::rotate_deg(Fixed::from_int(180))),
        Transform::translate(Fixed::from_int(16), Fixed::from_int(16))
            .compose(&Transform::rotate_deg(Fixed::from_int(270))),
        // Mirror + shear
        Transform {
            m00: Fixed::from_f32(-1.15),
            m01: Fixed::from_f32(0.35),
            tx: Fixed::from_int(25),
            m10: Fixed::from_f32(-0.25),
            m11: Fixed::from_f32(0.95),
            ty: Fixed::from_int(6),
        },
    ];

    let clip = Rect::new(2, 3, 28, 26);
    let dst_rect = Rect {
        x: Fixed::from_f32(1.25),
        y: Fixed::from_f32(2.5),
        w: Fixed::from_f32(19.375),
        h: Fixed::from_f32(13.625),
    };
    let src_rect = Rect::new(0, 0, sw as i32, sh as i32);

    for (ti, tf) in transforms.iter().enumerate() {
        let Some(inv) = tf.inverse() else { continue };
        for opa in [255u8, 137u8] {
            // 1. fill_rect_transformed differential (RGB565Swapped + RGBA8888 Blend)
            for (fmt, mode) in [
                (ColorFormat::RGB565Swapped, AlphaMode::Opaque),
                (ColorFormat::RGBA8888, AlphaMode::Blend),
            ] {
                let bpp = fmt.bytes_per_pixel();
                let mut got_buf = alloc::vec![0x5Au8; 32 * 32 * bpp];
                let mut ref_buf = got_buf.clone();
                let mut got_tex = Texture::new(&mut got_buf, 32, 32, fmt).unwrap();
                got_tex.alpha_mode = mode;
                let mut ref_tex = Texture::new(&mut ref_buf, 32, 32, fmt).unwrap();
                ref_tex.alpha_mode = mode;
                let color = Color::rgba(210, 90, 45, 220);

                {
                    let mut p = got_tex.pixels_mut().unwrap();
                    fill_rect_transformed(&mut p, dst_rect, clip, tf, &color, opa);
                }
                {
                    let mut p = ref_tex.pixels_mut().unwrap();
                    let eff = ((u16::from(color.a) * u16::from(opa) + 127) / 255) as u8;
                    let rx0 = dst_rect.x;
                    let ry0 = dst_rect.y;
                    let rx1 = dst_rect.x + dst_rect.w;
                    let ry1 = dst_rect.y + dst_rect.h;
                    let (x0, y0, x1, y1) = tf
                        .apply_rect_bbox(dst_rect)
                        .intersect(&clip)
                        .and_then(|a| a.intersect(&Rect::new(0, 0, 32, 32)))
                        .map_or((0, 0, 0, 0), |a| a.pixel_bounds());
                    for py in y0..y1 {
                        for px in x0..x1 {
                            let s = inv.apply_point(Point {
                                x: Fixed::from_int(px) + Fixed::HALF,
                                y: Fixed::from_int(py) + Fixed::HALF,
                            });
                            if s.x >= rx0 && s.x < rx1 && s.y >= ry0 && s.y < ry1 {
                                if eff == 255 {
                                    p.set_pixel(px, py, &color);
                                } else if eff > 0 {
                                    p.blend_pixel_int(px, py, &color, eff);
                                }
                            }
                        }
                    }
                }
                assert_eq!(
                    got_buf, ref_buf,
                    "fill_rect_transformed ti={ti} opa={opa} {fmt:?}"
                );
            }

            // 2. blit_transformed differential (RGB565Swapped->RGB565Swapped and RGBA8888->RGB565Swapped)
            for src in [&src_565, &src_rgba] {
                let mut got_buf = alloc::vec![0x3Cu8; 32 * 32 * 2];
                let mut ref_buf = got_buf.clone();
                let mut got_tex =
                    Texture::new(&mut got_buf, 32, 32, ColorFormat::RGB565Swapped).unwrap();
                let mut ref_tex =
                    Texture::new(&mut ref_buf, 32, 32, ColorFormat::RGB565Swapped).unwrap();
                let src_px = src.read_pixels().unwrap();
                {
                    let mut p = got_tex.pixels_mut().unwrap();
                    blit_transformed(&mut p, &src_px, &src_rect, dst_rect, clip, tf, opa);
                }
                {
                    let mut p = ref_tex.pixels_mut().unwrap();
                    let (x0, y0, x1, y1) = tf
                        .apply_rect_bbox(dst_rect)
                        .intersect(&clip)
                        .and_then(|a| a.intersect(&Rect::new(0, 0, 32, 32)))
                        .map_or((0, 0, 0, 0), |a| a.pixel_bounds());
                    for py in y0..y1 {
                        for px in x0..x1 {
                            let dp = inv.apply_point(Point {
                                x: Fixed::from_int(px) + Fixed::HALF,
                                y: Fixed::from_int(py) + Fixed::HALF,
                            });
                            let u = dp.x - dst_rect.x;
                            let v = dp.y - dst_rect.y;
                            if u < Fixed::ZERO
                                || v < Fixed::ZERO
                                || u >= dst_rect.w
                                || v >= dst_rect.h
                            {
                                continue;
                            }
                            let sx = (u * Fixed::from_int(sw as i32) / dst_rect.w).to_int();
                            let sy = (v * Fixed::from_int(sh as i32) / dst_rect.h).to_int();
                            if sx < 0 || sx >= sw as i32 || sy < 0 || sy >= sh as i32 {
                                continue;
                            }
                            let c = src_px.get_pixel(sx, sy);
                            if c.a == 0 {
                                continue;
                            }
                            let alpha = if opa == 255 {
                                c.a
                            } else {
                                ((u16::from(c.a) * u16::from(opa) + 127) / 255) as u8
                            };
                            if alpha == 255 {
                                p.set_pixel(px, py, &c);
                            } else if alpha > 0 {
                                p.blend_pixel_int(px, py, &c, alpha);
                            }
                        }
                    }
                }
                assert_eq!(got_buf, ref_buf, "blit_transformed ti={ti} opa={opa}");
            }
        }
    }
}
