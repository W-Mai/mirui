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
    // when interpolated without i128 intermediates.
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
