use super::*;
use crate::raster::{CameraPoint, DepthSegment, Frame, TexturedQuad, Workspace};

#[test]
fn near_plane_coverage_is_independent_of_edge_direction() {
    let q = |value| Fixed::from_ratio(value, 256);
    let near = Projection::NEAR_DENOMINATOR - Fixed::ONE;
    let outside = near - q(1);
    let inside = near + q(2);
    let face = [
        [q(0), outside, -q(16)],
        [q(3), inside, -q(16)],
        [q(3), inside, q(16)],
        [q(0), outside, q(16)],
    ];
    let projection = Projection {
        perspective: Fixed64::ONE,
        slope: Fixed::ZERO,
        scale: Fixed::from_int(16),
        center: [Fixed::from_ratio(49, 4), Fixed::from_int(12)],
    };
    let mut frame = Frame::new(24, 24).unwrap();
    let mut workspace = Workspace::new(24, 24).unwrap();
    let mut coverage = |corners| {
        workspace.with_canvas(&mut frame, |tile| {
            tile.clear_depth();
            draw_quad(tile, &projection, corners, 0xffff_ffff);
            let mut result = [false; 24 * 24];
            for y in 0..24 {
                for x in 0..24 {
                    result[y as usize * 24 + x as usize] =
                        tile.sample_depth(x, y) != Some(Fixed::MAX);
                }
            }
            result
        })
    };
    let forward = coverage(face);
    let [a, b, c, d] = face;
    let backward = coverage([d, c, b, a]);
    assert!(forward.iter().any(|&covered| covered));
    for i in 0..forward.len() {
        assert_eq!(forward[i], backward[i], "pixel {},{}", i % 24, i / 24);
    }
}

#[test]
fn depth_segment_occludes_behind_opaque_wall_and_never_double_blends() {
    use crate::allocations;

    let projection = Projection {
        perspective: Fixed64::from_ratio(1, 40),
        slope: Fixed::ZERO,
        scale: Fixed::from_int(2),
        center: [Fixed::from_int(32), Fixed::from_int(32)],
    };
    let mut frame = Frame::new(64, 64).unwrap();
    let mut workspace = Workspace::new(64, 64).unwrap();

    let bg = u32::from_le_bytes([20, 20, 20, 255]);
    let wall = u32::from_le_bytes([40, 80, 160, 255]);
    let beam = u32::from_le_bytes([240, 60, 20, 128]);
    let expected_over_bg = u32::from_le_bytes([130, 40, 20, 255]);
    let expected_over_wall = u32::from_le_bytes([140, 70, 90, 255]);

    let allocs = allocations::tracked_allocations(|| {
        workspace.with_canvas(&mut frame, |tile| {
            tile.clear_depth();
            for px in tile.color.bytes.chunks_exact_mut(4) {
                px.copy_from_slice(&bg.to_le_bytes());
            }
            // Opaque vertical wall sitting at depth = 10 spanning x in [-4, 4], up in [-8, 8].
            let z_wall = Fixed::from_int(10);
            draw_quad(
                tile,
                &projection,
                [
                    [Fixed::from_int(-4), z_wall, Fixed::from_int(-8)],
                    [Fixed::from_int(4), z_wall, Fixed::from_int(-8)],
                    [Fixed::from_int(4), z_wall, Fixed::from_int(8)],
                    [Fixed::from_int(-4), z_wall, Fixed::from_int(8)],
                ],
                wall,
            );

            // Translucent diagonal 3D laser beam going from front-left (depth 0) through the wall
            // to far-right (depth 20): left half is in front of wall, right half is behind wall.
            tile.draw_depth_segment(
                &projection,
                DepthSegment::new(
                    CameraPoint::new(Fixed::from_int(-14), Fixed::from_int(-6), Fixed::ZERO),
                    CameraPoint::new(Fixed::from_int(14), Fixed::from_int(6), Fixed::from_int(20)),
                    Fixed::from_int(5),
                    beam,
                ),
            );

            let mut over_bg = 0usize;
            let mut over_wall = 0usize;
            let mut untouched_wall_right = 0usize;
            for y in 0..64 {
                for x in 0..64 {
                    let px = tile.get(tile.color.index(x, y));
                    let bytes = px.to_le_bytes();
                    if px == bg {
                        continue;
                    }
                    if px == wall {
                        // Right side of wall (x > 33) must block the rear half of the beam.
                        if x > 33 && (28..=36).contains(&y) {
                            untouched_wall_right += 1;
                        }
                        continue;
                    }
                    // Every blended pixel must be blended EXACTLY ONCE (no double-blend bright seam).
                    let close = |a: [u8; 4], b: [u8; 4]| (0..4).all(|c| a[c].abs_diff(b[c]) <= 1);
                    if close(bytes, expected_over_bg.to_le_bytes()) {
                        over_bg += 1;
                    } else if close(bytes, expected_over_wall.to_le_bytes()) {
                        over_wall += 1;
                    } else {
                        panic!(
                            "unexpected double-blended or corrupted pixel at ({x},{y}): {bytes:?}"
                        );
                    }
                }
            }
            assert!(over_bg > 20, "expected beam over bg, got {over_bg}");
            assert!(
                over_wall > 8,
                "expected front beam blended over wall, got {over_wall}"
            );
            assert!(
                untouched_wall_right > 4,
                "expected rear beam occluded by wall on right side, got {untouched_wall_right}"
            );
        });
    });
    assert_eq!(allocs, 0, "draw_depth_segment must not allocate");
}

#[test]
fn textured_quad_has_zero_diagonal_seam_early_z_skips_sampler_and_interpolates_q16_uvs() {
    use crate::allocations;

    let projection = Projection {
        perspective: Fixed64::from_ratio(1, 50),
        slope: Fixed::ZERO,
        scale: Fixed::from_int(2),
        center: [Fixed::from_int(32), Fixed::from_int(32)],
    };
    let mut frame = Frame::new(64, 64).unwrap();
    let mut workspace = Workspace::new(64, 64).unwrap();

    let bg = u32::from_le_bytes([40, 40, 40, 255]);
    let glass = u32::from_le_bytes([60, 200, 120, 128]);
    let expected_single_blend = [50u8, 120, 80, 255];

    // 1. Translucent perspective quad: top-left rule must blend every interior pixel EXACTLY ONCE
    // (no brighter seam along the shared diagonal between its two triangles).
    let corners = [
        CameraPoint::new(
            Fixed::from_int(-12),
            Fixed::from_int(-10),
            Fixed::from_int(4),
        ),
        CameraPoint::new(
            Fixed::from_int(12),
            Fixed::from_int(-10),
            Fixed::from_int(18),
        ),
        CameraPoint::new(
            Fixed::from_int(12),
            Fixed::from_int(10),
            Fixed::from_int(18),
        ),
        CameraPoint::new(
            Fixed::from_int(-12),
            Fixed::from_int(10),
            Fixed::from_int(4),
        ),
    ];
    let uvs = [
        [Fixed64::ZERO, Fixed64::ZERO],
        [Fixed64::from_int(64), Fixed64::ZERO],
        [Fixed64::from_int(64), Fixed64::from_int(64)],
        [Fixed64::ZERO, Fixed64::from_int(64)],
    ];
    let quad = TexturedQuad::new(corners, uvs);

    let allocs = allocations::tracked_allocations(|| {
        workspace.with_canvas(&mut frame, |tile| {
            tile.clear_depth();
            for px in tile.color.bytes.chunks_exact_mut(4) {
                px.copy_from_slice(&bg.to_le_bytes());
            }
            let mut min_u = Fixed64::from_int(1000);
            let mut max_u = Fixed64::from_int(-1000);
            let mut min_depth = Fixed::MAX;
            let mut max_depth = Fixed::MIN;
            tile.draw_textured_quad(&projection, quad, |u, v, depth| {
                assert!(
                    u >= Fixed64::from_int(-1)
                        && u <= Fixed64::from_int(65)
                        && v >= Fixed64::from_int(-1)
                        && v <= Fixed64::from_int(65),
                    "UV out of range: ({u:?}, {v:?})"
                );
                min_u = min_u.min(u);
                max_u = max_u.max(u);
                min_depth = min_depth.min(depth);
                max_depth = max_depth.max(depth);
                glass
            });
            assert!(max_u - min_u > Fixed64::from_int(50));
            assert!(max_depth - min_depth > Fixed::from_int(10));

            let mut blended_count = 0usize;
            for y in 0..64 {
                for x in 0..64 {
                    let px = tile.get(tile.color.index(x, y));
                    if px == bg {
                        continue;
                    }
                    let bytes = px.to_le_bytes();
                    assert!(
                        (0..4).all(|c| bytes[c].abs_diff(expected_single_blend[c]) <= 1),
                        "double-blended diagonal seam at ({x},{y}): {bytes:?}"
                    );
                    blended_count += 1;
                }
            }
            assert!(
                blended_count > 400,
                "expected >400 blended pixels, got {blended_count}"
            );
        });

        // 2. Early-Z: when an opaque closer surface covers the entire tile, sampler must be called 0 times.
        workspace.with_canvas(&mut frame, |tile| {
            tile.clear_depth();
            tile.depth.fill(Fixed::ZERO);
            let mut calls = 0usize;
            tile.draw_textured_quad(&projection, quad, |_, _, _| {
                calls += 1;
                glass
            });
            assert_eq!(
                calls, 0,
                "Early-Z must reject occluded pixels before invoking sampler"
            );
        });
    });
    assert_eq!(allocs, 0, "draw_textured_quad must not allocate");
}

#[test]
fn near_plane_clip_handles_extreme_coordinates_without_i64_overflow() {
    // Values near Fixed::MAX / Fixed::MIN produce products up to ~2^63 that overflow i64
    // without ordered u64 difference interpolation.
    let near = Projection::NEAR_DENOMINATOR;
    let prev = [
        Fixed::from_int(6_000_000),
        Fixed::from_int(-6_000_000),
        Fixed::from_int(6_000_000),
    ];
    let current = [
        Fixed::from_int(-6_000_000),
        Fixed::from_int(6_000_000),
        Fixed::from_int(-6_000_000),
    ];
    let d_prev = Fixed::from_int(-6_000_000);
    let d_curr = Fixed::from_int(6_000_000);
    let forward = clip_near_point(prev, d_prev, current, d_curr, near);
    let reverse = clip_near_point(current, d_curr, prev, d_prev, near);
    assert_eq!(forward, reverse, "edge clipping must remain symmetric");
    for coord in forward {
        assert!(
            coord.abs() < Fixed::from_int(2),
            "expected midpoint near 0, got {coord:?}"
        );
    }

    // Same extreme coordinates with UV attributes must also clip symmetrically without overflow.
    let uv_a = [Fixed64::ZERO, Fixed64::from_int(1024)];
    let uv_b = [Fixed64::from_int(1024), Fixed64::ZERO];
    let va = ClipVertex {
        pos: prev,
        denom: d_prev,
        attr: uv_a,
    };
    let vb = ClipVertex {
        pos: current,
        denom: d_curr,
        attr: uv_b,
    };
    let (pos_f, uv_f) = clip_near_vertex(va, vb, near, interp_uv);
    let (pos_r, uv_r) = clip_near_vertex(vb, va, near, interp_uv);
    assert_eq!(pos_f, pos_r);
    assert_eq!(uv_f, uv_r);
    assert!((uv_f[0] - Fixed64::from_int(512)).abs() <= Fixed64::ONE);
    assert!((uv_f[1] - Fixed64::from_int(512)).abs() <= Fixed64::ONE);
}

#[test]
fn near_plane_clip_fixed_min_max_is_exact_and_symmetric() {
    for near in [
        Fixed::ZERO,
        Projection::NEAR_DENOMINATOR,
        Fixed::MIN,
        Fixed::MAX,
        Fixed::from_int(-12345),
        Fixed::from_int(12345),
    ] {
        let va = ClipVertex {
            pos: [Fixed::MIN, Fixed::MAX, Fixed::MIN],
            denom: Fixed::MIN,
            attr: [Fixed64::from_bits(i64::MIN), Fixed64::from_bits(i64::MAX)],
        };
        let vb = ClipVertex {
            pos: [Fixed::MAX, Fixed::MIN, Fixed::MAX],
            denom: Fixed::MAX,
            attr: [Fixed64::from_bits(i64::MAX), Fixed64::from_bits(i64::MIN)],
        };
        let (pos_f, uv_f) = clip_near_vertex(va, vb, near, interp_uv);
        let (pos_r, uv_r) = clip_near_vertex(vb, va, near, interp_uv);
        assert_eq!(pos_f, pos_r, "position asymmetry at near={near:?}");
        assert_eq!(uv_f, uv_r, "UV asymmetry at near={near:?}");
        if near == Fixed::MIN {
            assert_eq!(pos_f, va.pos);
            assert_eq!(uv_f, va.attr);
        } else if near == Fixed::MAX {
            assert_eq!(pos_f, vb.pos);
            assert_eq!(uv_f, vb.attr);
        } else if near == Fixed::ZERO {
            for coord in pos_f {
                assert!(coord.abs() <= Fixed::ONE, "expected ~0, got {coord:?}");
            }
        }
    }
}

#[test]
fn ortho_sloped_depth_and_textured_quad_match_exact_plane_with_zero_allocs() {
    use crate::allocations;

    let projection = Projection {
        perspective: Fixed64::ZERO,
        slope: Fixed::ZERO,
        scale: Fixed::from_int(2),
        center: [Fixed::from_int(32), Fixed::from_int(32)],
    };
    let mut frame = Frame::new(64, 64).unwrap();
    let mut workspace = Workspace::new(64, 64).unwrap();

    // Sloped non-axis-aligned planar quad in camera space:
    // depth(right, up) = 20 + 0.5 * right + 0.25 * up
    // u(right, up)     = 32 + 1.5 * right - 0.5 * up
    // v(right, up)     = 40 + 0.25 * right + 2.0 * up
    // Screen mapping (scale = 2, center = (32, 32)):
    //   x = 32 + 2 * right  =>  right = (x - 32) / 2
    //   y = 32 - 2 * up     =>  up    = (32 - y) / 2
    let make_corner = |right: i32, up: i32| {
        let r = Fixed::from_int(right);
        let u = Fixed::from_int(up);
        let depth = Fixed::from_int(20) + Fixed::from_ratio(right, 2) + Fixed::from_ratio(up, 4);
        let tex_u = Fixed64::from_int(32) + Fixed64::from_ratio(3 * i64::from(right), 2)
            - Fixed64::from_ratio(i64::from(up), 2);
        let tex_v = Fixed64::from_int(40)
            + Fixed64::from_ratio(i64::from(right), 4)
            + Fixed64::from_int(2 * i64::from(up));
        (CameraPoint::new(r, u, depth), [tex_u, tex_v])
    };
    let pts = [
        make_corner(-12, -10),
        make_corner(14, -8),
        make_corner(10, 12),
        make_corner(-14, 10),
    ];
    let raw_corners = pts.map(|(p, _)| p.to_internal());
    let cam_corners = pts.map(|(p, _)| p);
    let uvs = pts.map(|(_, uv)| uv);

    let allocs = allocations::tracked_allocations(|| {
        // 1. Solid sloped orthographic quad: verify every covered pixel's depth within 1 Q24.8 unit.
        workspace.with_canvas(&mut frame, |tile| {
            tile.clear_depth();
            draw_quad(tile, &projection, raw_corners, 0xffff_ffff);
            let mut covered = 0usize;
            for y in 0..64 {
                for x in 0..64 {
                    let Some(depth) = tile.sample_depth(x, y) else {
                        continue;
                    };
                    if depth == Fixed::MAX {
                        continue;
                    }
                    covered += 1;
                    let right = (f64::from(x) + 0.5 - 32.0) / 2.0;
                    let up = (32.0 - (f64::from(y) + 0.5)) / 2.0;
                    let expected_z = (20.0 + 0.5 * right + 0.25 * up) * 256.0;
                    let diff = (f64::from(depth.to_bits()) - expected_z).abs();
                    assert!(
                        diff <= 1.0,
                        "ortho depth error at ({x},{y}): got {} vs expected {expected_z:.2}",
                        depth.to_bits()
                    );
                }
            }
            assert!(
                covered > 1500,
                "expected >1500 covered pixels, got {covered}"
            );
        });

        // 2. Textured sloped orthographic quad: verify zero-allocation draw path.
        workspace.with_canvas(&mut frame, |tile| {
            tile.clear_depth();
            let quad = TexturedQuad::new(cam_corners, uvs).with_write_depth(true);
            let mut sampled = 0usize;
            tile.draw_textured_quad(&projection, quad, |_u, _v, _depth| {
                sampled += 1;
                0xffff_ffff
            });
            assert!(
                sampled > 1500,
                "expected >1500 sampled pixels, got {sampled}"
            );
        });
    });
    assert_eq!(
        allocs, 0,
        "orthographic quad rasterization must not allocate"
    );

    // 3. Per-pixel (x, y) verification for ortho textured quad: encode pixel coordinates by
    // verifying exact planar invariants `z`, `u`, `v` at every pixel using a depth-encoded lookup.
    workspace.with_canvas(&mut frame, |tile| {
        tile.clear_depth();
        let quad = TexturedQuad::new(cam_corners, uvs).with_write_depth(true);
        let mut samples = alloc::vec::Vec::new();
        tile.draw_textured_quad(&projection, quad, |u, v, depth| {
            let idx = samples.len() as u32;
            samples.push((u, v, depth));
            0xff00_0000 | (idx & 0x00ff_ffff)
        });
        let mut checked = 0usize;
        for y in 0..64 {
            for x in 0..64 {
                let Some(depth_buf) = tile.sample_depth(x, y) else {
                    continue;
                };
                if depth_buf == Fixed::MAX {
                    continue;
                }
                let px = tile.get(tile.color.index(x, y));
                let idx = (px & 0x00ff_ffff) as usize;
                let (u, v, depth) = samples[idx];
                assert_eq!(depth, depth_buf);
                let right = (f64::from(x) + 0.5 - 32.0) / 2.0;
                let up = (32.0 - (f64::from(y) + 0.5)) / 2.0;
                let expected_z = (20.0 + 0.5 * right + 0.25 * up) * 256.0;
                let expected_u = (32.0 + 1.5 * right - 0.5 * up) * 65536.0;
                let expected_v = (40.0 + 0.25 * right + 2.0 * up) * 65536.0;
                assert!(
                    (f64::from(depth.to_bits()) - expected_z).abs() <= 1.0,
                    "ortho textured depth error at ({x},{y})"
                );
                assert!(
                    ((u.to_bits() as f64) - expected_u).abs() <= 1.0,
                    "ortho textured u error at ({x},{y}): got {} vs {expected_u:.2}",
                    u.to_bits()
                );
                assert!(
                    ((v.to_bits() as f64) - expected_v).abs() <= 1.0,
                    "ortho textured v error at ({x},{y}): got {} vs {expected_v:.2}",
                    v.to_bits()
                );
                checked += 1;
            }
        }
        assert_eq!(checked, samples.len());
        assert!(checked > 1500);
    });
}

#[test]
fn extreme_perspective_1000_to_1_ratio_preserves_depth_and_uv_accuracy() {
    let projection = Projection {
        perspective: Fixed64::ONE,
        slope: Fixed::ZERO,
        scale: Fixed::from_int(100),
        center: [Fixed::from_int(32), Fixed::from_int(32)],
    };
    let mut frame = Frame::new(64, 64).unwrap();
    let mut workspace = Workspace::new(64, 64).unwrap();

    // Near edge at depth = 0 (denom = 1), far edge at depth = 999 (denom = 1000): 1000:1 ratio!
    let corners = [
        CameraPoint::new(
            Fixed::from_ratio(-1, 4),
            Fixed::from_ratio(-1, 4),
            Fixed::ZERO,
        ),
        CameraPoint::new(
            Fixed::from_ratio(1, 4),
            Fixed::from_ratio(-1, 4),
            Fixed::ZERO,
        ),
        CameraPoint::new(
            Fixed::from_int(250),
            Fixed::from_int(250),
            Fixed::from_int(999),
        ),
        CameraPoint::new(
            Fixed::from_int(-250),
            Fixed::from_int(250),
            Fixed::from_int(999),
        ),
    ];
    let uvs = [
        [Fixed64::ZERO, Fixed64::ZERO],
        [Fixed64::from_int(64), Fixed64::ZERO],
        [Fixed64::from_int(64), Fixed64::from_int(64)],
        [Fixed64::ZERO, Fixed64::from_int(64)],
    ];
    let quad = TexturedQuad::new(corners, uvs).with_write_depth(true);

    // Project corners identically to `draw_textured_quad` so we can evaluate exact f64 reference
    // perspective interpolation on both triangles `(0,1,2)` and `(0,2,3)`.
    let projected: [[f64; 4]; 4] = corners.map(|c| {
        let [right, depth, up] = c.to_internal();
        let d = Fixed::ONE + projection.apply_perspective(depth);
        let [sx, sy] = projection.screen_point(right, up, projection.scale / d);
        [
            f64::from(sx.to_bits()) / 256.0,
            f64::from(sy.to_bits()) / 256.0,
            f64::from(depth.to_bits()) / 256.0,
            f64::from(d.to_bits()) / 256.0,
        ]
    });
    let uv_f64: [[f64; 2]; 4] = uvs.map(|[u, v]| {
        [
            (u.to_bits() as f64) / 65536.0,
            (v.to_bits() as f64) / 65536.0,
        ]
    });

    workspace.with_canvas(&mut frame, |tile| {
        tile.clear_depth();
        let mut samples = alloc::vec::Vec::new();
        tile.draw_textured_quad(&projection, quad, |u, v, depth| {
            let idx = samples.len() as u32;
            samples.push((u, v, depth));
            0xff00_0000 | (idx & 0x00ff_ffff)
        });

        let eval_tri = |idx: [usize; 3], px: f64, py: f64| -> Option<(f64, f64, f64)> {
            let [p0, p1, p2] = idx.map(|i| projected[i]);
            let cross = |a: [f64; 4], b: [f64; 4], x: f64, y: f64| {
                (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
            };
            let area = cross(p0, p1, p2[0], p2[1]);
            let sign = if area < 0.0 { -1.0 } else { 1.0 };
            let b0 = cross(p1, p2, px, py) * sign;
            let b1 = cross(p2, p0, px, py) * sign;
            let b2 = cross(p0, p1, px, py) * sign;
            if b0 < -1e-6 || b1 < -1e-6 || b2 < -1e-6 {
                return None;
            }
            let w0 = b0.max(0.0) / p0[3];
            let w1 = b1.max(0.0) / p1[3];
            let w2 = b2.max(0.0) / p2[3];
            let w_sum = w0 + w1 + w2;
            let z = (w0 * p0[2] + w1 * p1[2] + w2 * p2[2]) / w_sum;
            let u =
                (w0 * uv_f64[idx[0]][0] + w1 * uv_f64[idx[1]][0] + w2 * uv_f64[idx[2]][0]) / w_sum;
            let v =
                (w0 * uv_f64[idx[0]][1] + w1 * uv_f64[idx[1]][1] + w2 * uv_f64[idx[2]][1]) / w_sum;
            Some((z, u, v))
        };

        let mut checked = 0usize;
        for y in 0..64 {
            for x in 0..64 {
                let Some(depth_buf) = tile.sample_depth(x, y) else {
                    continue;
                };
                if depth_buf == Fixed::MAX {
                    continue;
                }
                let px = tile.get(tile.color.index(x, y));
                let idx = (px & 0x00ff_ffff) as usize;
                let (u, v, depth) = samples[idx];
                let fx = f64::from(x) + 0.5;
                let fy = f64::from(y) + 0.5;
                let (ref_z, ref_u, ref_v) = eval_tri([0, 1, 2], fx, fy)
                    .or_else(|| eval_tri([0, 2, 3], fx, fy))
                    .expect("covered pixel must lie in one of the two triangles");
                let got_z = f64::from(depth.to_bits()) / 256.0;
                let got_u = (u.to_bits() as f64) / 65536.0;
                let got_v = (v.to_bits() as f64) / 65536.0;
                assert!(
                    (got_z - ref_z).abs() < 0.05,
                    "1000:1 depth error at ({x},{y}): got {got_z:.4} vs ref {ref_z:.4}"
                );
                assert!(
                    (got_u - ref_u).abs() < 0.01,
                    "1000:1 u error at ({x},{y}): got {got_u:.4} vs ref {ref_u:.4}"
                );
                assert!(
                    (got_v - ref_v).abs() < 0.01,
                    "1000:1 v error at ({x},{y}): got {got_v:.4} vs ref {ref_v:.4}"
                );
                checked += 1;
            }
        }
        assert!(
            checked > 1500,
            "expected >1500 checked pixels, got {checked}"
        );
    });
}

#[test]
fn extreme_large_q48_16_uvs_never_overflow_in_perspective_or_ortho() {
    let mut frame = Frame::new(32, 32).unwrap();
    let mut workspace = Workspace::new(32, 32).unwrap();

    let corners = [
        CameraPoint::new(Fixed::from_int(-8), Fixed::from_int(-8), Fixed::from_int(2)),
        CameraPoint::new(Fixed::from_int(8), Fixed::from_int(-8), Fixed::from_int(10)),
        CameraPoint::new(Fixed::from_int(8), Fixed::from_int(8), Fixed::from_int(10)),
        CameraPoint::new(Fixed::from_int(-8), Fixed::from_int(8), Fixed::from_int(2)),
    ];

    // Case 1: UVs well past `2^32` raw Q48.16 (`1_000_000` px => ~6.55e10 > 2^35),
    // Case 2: near-full-span `i64::MIN / 2 ..= i64::MAX / 2` where `du = i64::MAX`,
    // Case 3: full-span `i64::MIN ..= i64::MAX` where `u1.checked_sub(u0)` is `None`.
    let uv_sets = [
        (Fixed64::from_int(-1_000_000), Fixed64::from_int(1_000_000)),
        (
            Fixed64::from_bits(i64::MIN / 2),
            Fixed64::from_bits(i64::MAX / 2),
        ),
        (Fixed64::from_bits(i64::MIN), Fixed64::from_bits(i64::MAX)),
    ];

    let projections = [
        Projection {
            perspective: Fixed64::ZERO,
            slope: Fixed::ZERO,
            scale: Fixed::ONE,
            center: [Fixed::from_int(16), Fixed::from_int(16)],
        },
        Projection {
            perspective: Fixed64::from_ratio(1, 20),
            slope: Fixed::ZERO,
            scale: Fixed::ONE,
            center: [Fixed::from_int(16), Fixed::from_int(16)],
        },
    ];

    for (uv_min, uv_max) in uv_sets {
        let uvs = [
            [uv_min, uv_min],
            [uv_max, uv_min],
            [uv_max, uv_max],
            [uv_min, uv_max],
        ];
        let quad = TexturedQuad::new(corners, uvs).with_write_depth(true);
        for projection in projections {
            workspace.with_canvas(&mut frame, |tile| {
                tile.clear_depth();
                let mut count = 0usize;
                let mut saw_neg_u = false;
                let mut saw_pos_u = false;
                let mut saw_neg_v = false;
                let mut saw_pos_v = false;
                tile.draw_textured_quad(&projection, quad, |u, v, depth| {
                    assert!(
                        u >= uv_min && u <= uv_max,
                        "u out of range: {u:?} not in [{uv_min:?}, {uv_max:?}]"
                    );
                    assert!(
                        v >= uv_min && v <= uv_max,
                        "v out of range: {v:?} not in [{uv_min:?}, {uv_max:?}]"
                    );
                    assert!(
                        depth >= Fixed::from_int(2) && depth <= Fixed::from_int(10),
                        "depth out of range: {depth:?}"
                    );
                    saw_neg_u |= u < Fixed64::ZERO;
                    saw_pos_u |= u > Fixed64::ZERO;
                    saw_neg_v |= v < Fixed64::ZERO;
                    saw_pos_v |= v > Fixed64::ZERO;
                    count += 1;
                    0xffff_ffff
                });
                assert!(count > 100, "expected >100 pixels, got {count}");
                assert!(saw_neg_u && saw_pos_u && saw_neg_v && saw_pos_v);
            });
        }
    }
}

#[test]
fn rgba_le_to_rgb565_matches_bit_truncation() {
    assert_eq!(
        rgba_le_to_rgb565(u32::from_le_bytes([0, 0, 0, 255])),
        0x0000
    );
    assert_eq!(
        rgba_le_to_rgb565(u32::from_le_bytes([255, 255, 255, 255])),
        0xFFFF
    );
    assert_eq!(
        rgba_le_to_rgb565(u32::from_le_bytes([255, 0, 0, 255])),
        0xF800
    );
    assert_eq!(
        rgba_le_to_rgb565(u32::from_le_bytes([0, 255, 0, 255])),
        0x07E0
    );
    assert_eq!(
        rgba_le_to_rgb565(u32::from_le_bytes([0, 0, 255, 255])),
        0x001F
    );
}

#[test]
fn draw_quad_f32_rgb565_wbuf_matches_rgba_reference() {
    let projection = Projection {
        perspective: Fixed64::from_ratio(1, 20),
        slope: Fixed::from_ratio(1, 2),
        scale: Fixed::from_int(3),
        center: [Fixed::from_int(24), Fixed::from_int(24)],
    };
    let fp = FastProj::from_projection(&projection);
    let corners = [
        [-4.0f32, 2.0, -3.0],
        [4.0, 2.0, -3.0],
        [4.0, 8.0, 4.0],
        [-4.0, 8.0, 4.0],
    ];
    let color = u32::from_le_bytes([212, 124, 52, 255]);
    let expected_565 = rgba_le_to_rgb565(color);

    let mut rgba_frame = Frame::new(48, 48).unwrap();
    let mut rgb565_frame =
        Frame::with_format(48, 48, mirui::render::texture::ColorFormat::RGB565).unwrap();
    let mut workspace = Workspace::new(48, 48).unwrap();

    workspace.with_canvas(&mut rgba_frame, |tile| {
        tile.clear_depth();
        tile.color.bytes.fill(0);
        draw_quad_f32::<true, false>(tile, &fp, corners, color);
    });
    workspace
        .render_rows_rgb565(&mut rgb565_frame, |tile| {
            tile.clear_depth();
            tile.color.bytes.fill(0);
            draw_quad_f32::<true, true>(tile, &fp, corners, color);
            Ok(())
        })
        .unwrap();

    let rgba_view = rgba_frame.texture.read_pixels().unwrap();
    let rgb565_view = rgb565_frame.texture.read_pixels().unwrap();
    let rgba_px = rgba_view.bytes();
    let rgb565_px = rgb565_view.bytes();
    let mut covered = 0usize;
    for i in 0..(48 * 48) {
        let r = rgba_px[i * 4];
        let g = rgba_px[i * 4 + 1];
        let b = rgba_px[i * 4 + 2];
        let a = rgba_px[i * 4 + 3];
        let actual = u16::from_le_bytes([rgb565_px[i * 2], rgb565_px[i * 2 + 1]]);
        if a == 255 {
            covered += 1;
            assert_eq!(actual, expected_565, "pixel {i}");
            assert_eq!(actual, rgba_le_to_rgb565(u32::from_le_bytes([r, g, b, a])));
        } else {
            assert_eq!(actual, 0, "uncovered pixel {i}");
        }
    }
    assert!(covered > 40, "expected >40 covered pixels, got {covered}");
}

#[test]
fn draw_textured_quad_f32_rgb565_wbuf_matches_rgba_reference() {
    let projection = Projection {
        perspective: Fixed64::from_ratio(1, 20),
        slope: Fixed::from_ratio(1, 2),
        scale: Fixed::from_int(3),
        center: [Fixed::from_int(24), Fixed::from_int(24)],
    };
    let fp = FastProj::from_projection(&projection);
    let corners = [
        [-4.0f32, 3.0, 0.0],
        [4.0, 3.0, 0.0],
        [4.0, 9.0, 0.0],
        [-4.0, 9.0, 0.0],
    ];
    let uvs = [[0.0f32, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let tex_rgba = [
        u32::from_le_bytes([240, 40, 20, 255]),
        u32::from_le_bytes([32, 220, 48, 255]),
        u32::from_le_bytes([0, 0, 0, 255]), // opaque black (sentinel bit keeps non-zero)
        0,                                  // transparent texel must be skipped
    ];
    let tex_rgb565 = tex_rgba.map(|px| {
        if px == 0 {
            0
        } else {
            0x0001_0000 | u32::from(rgba_le_to_rgb565(px))
        }
    });

    let mut rgba_frame = Frame::new(48, 48).unwrap();
    let mut rgb565_frame =
        Frame::with_format(48, 48, mirui::render::texture::ColorFormat::RGB565).unwrap();
    let mut workspace = Workspace::new(48, 48).unwrap();

    workspace.with_canvas(&mut rgba_frame, |tile| {
        tile.clear_depth();
        tile.color.bytes.fill(0);
        draw_textured_quad_f32::<true, false>(tile, &fp, corners, uvs, &tex_rgba, 2, 2);
    });
    workspace
        .render_rows_rgb565(&mut rgb565_frame, |tile| {
            tile.clear_depth();
            tile.color.bytes.fill(0);
            draw_textured_quad_f32::<true, true>(tile, &fp, corners, uvs, &tex_rgb565, 2, 2);
            Ok(())
        })
        .unwrap();

    let rgba_view = rgba_frame.texture.read_pixels().unwrap();
    let rgb565_view = rgb565_frame.texture.read_pixels().unwrap();
    let rgba_px = rgba_view.bytes();
    let rgb565_px = rgb565_view.bytes();
    let mut covered = 0usize;
    for i in 0..(48 * 48) {
        let px = u32::from_le_bytes([
            rgba_px[i * 4],
            rgba_px[i * 4 + 1],
            rgba_px[i * 4 + 2],
            rgba_px[i * 4 + 3],
        ]);
        let actual = u16::from_le_bytes([rgb565_px[i * 2], rgb565_px[i * 2 + 1]]);
        if px != 0 {
            covered += 1;
            assert_eq!(actual, rgba_le_to_rgb565(px), "pixel {i}");
        } else {
            assert_eq!(actual, 0, "transparent pixel {i}");
        }
    }
    assert!(covered > 30, "expected >30 opaque texels, got {covered}");
}

#[test]
fn write_span_helpers_handle_aligned_and_unaligned_slices() {
    let mut buf16 = [0u8; 10];
    let mut depth16 = [Fixed::MAX; 4];
    // Offset by 1 byte to force unaligned fallback path.
    write_span_u16(&mut buf16[1..9], &mut depth16, |d| {
        *d = Fixed::ZERO;
        Some(0xF81F)
    });
    for chunk in buf16[1..9].chunks_exact(2) {
        assert_eq!(chunk, 0xF81Fu16.to_le_bytes());
    }

    let mut buf32 = [0u8; 18];
    let mut depth32 = [Fixed::MAX; 4];
    write_span_u32(&mut buf32[1..17], &mut depth32, |d| {
        *d = Fixed::ZERO;
        Some(0x1122_3344)
    });
    for chunk in buf32[1..17].chunks_exact(4) {
        assert_eq!(chunk, 0x1122_3344u32.to_le_bytes());
    }
}
