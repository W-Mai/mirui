use super::*;

#[test]
fn tiled_samples_share_depth_and_reject_outside_writes() {
    let mut frame = Frame::new(4, 4).unwrap();
    let mut workspace = Workspace::new(4, 4).unwrap();
    let bytes = workspace.bytes();
    // A tall strip uses the same packed storage as a square tile.
    workspace.with_extent(&mut frame, [2, 8], [8, 8], [3, 0], [1, 1, 7, 7], |tile| {
        tile.clear_depth();
        assert_eq!(tile.sample_depth(1, 1), None);
        assert_eq!(tile.sample_depth(0, 0), Some(Fixed::MAX));
        let near = Fixed::ONE;
        let far = Fixed::from_int(2);
        assert!(tile.write_visible(3, 2, far, 0xff010203));
        assert!(tile.write_visible(3, 2, near, 0xff040506));
        assert!(!tile.write_visible(3, 2, far, 0xff010203));
        assert!(!tile.write_visible(3, 2, Fixed::ZERO, 0));
        tile.fill_depth(3, 1, 7, 0xff070809, far);
        assert_eq!(tile.sample_depth(3, 2), Some(near));
        assert_eq!(tile.get(tile.color.index(3, 2)), 0xff040506);
        assert!(!tile.write_visible(2, 2, near, 0xffffffff));
        tile.clear_depth();
        assert_eq!(tile.sample_depth(3, 2), Some(Fixed::MAX));
    });
    assert_eq!(workspace.bytes(), bytes);
}

#[test]
fn checker_spans_keep_global_parity_at_clipped_tile_edges() {
    let mut frame = Frame::new(3, 5).unwrap();
    let mut workspace = Workspace::new(3, 5).unwrap();
    let end = i32::MAX;
    workspace.with_region(
        &mut frame,
        [10, end as usize],
        [2, end - 5],
        [1, end - 4, 4, end],
        |tile| {
            let old = 0xff00ff00;
            let new = 0xff0000ff;
            assert!(tile.write_visible(2, end - 2, Fixed::ONE, old));
            for x in [usize::MAX, 1, 2, 3, 4] {
                tile.fill_span(x, end - 7, end, new, Fixed::from_int(2), true);
            }
            for x in 2..5 {
                for y in end - 5..end {
                    let expected = if (x, y) == (2, end - 2) {
                        old
                    } else if tile.color.contains(x, y) && (x ^ y) & 1 != 0 {
                        new
                    } else {
                        0
                    };
                    assert_eq!(tile.get(tile.color.index(x, y)), expected);
                }
            }
        },
    );
}

#[test]
fn projection_shares_orthographic_and_perspective_coordinates() {
    let mut p = Projection {
        perspective: Fixed64::ZERO,
        slope: Fixed::ZERO,
        scale: Fixed::from_int(2),
        center: [Fixed::from_int(4); 2],
    };
    let v = Fixed::ONE;
    assert_eq!(
        p.project_camera(CameraPoint::new(v, v, v)),
        Some([
            Fixed::from_int(6),
            Fixed::from_int(2),
            Fixed::from_int(2),
            v
        ])
    );
    // Distinct up vs depth values stay unambiguous via CameraPoint fields.
    assert_eq!(
        p.project_camera(CameraPoint::new(
            Fixed::from_int(1),
            Fixed::from_int(3),
            Fixed::from_int(5)
        )),
        Some([
            Fixed::from_int(6),
            Fixed::from_int(-2),
            Fixed::from_int(2),
            Fixed::from_int(5),
        ])
    );
    p.perspective = Fixed64::ONE;
    assert_eq!(
        p.project_camera(CameraPoint::new(v, v, v)),
        Some([Fixed::from_int(5), Fixed::from_int(3), v, v])
    );
    assert!(p.project_camera(CameraPoint::new(v, v, -v)).is_none());
}

#[test]
fn blend_visible_handles_transparent_dest_straight_alpha_additive_and_zero_alpha_depth() {
    let mut frame = Frame::new(4, 4).unwrap();
    let mut workspace = Workspace::new(4, 4).unwrap();
    workspace.with_canvas(&mut frame, |tile| {
        tile.clear_depth();
        tile.color.bytes.fill(0);

        let depth_near = Fixed::from_int(5);
        let depth_far = Fixed::from_int(10);

        // src_a == 0 must NOT write color OR depth, even with write_depth = true.
        assert!(!tile.blend_visible(
            0,
            0,
            depth_near,
            u32::from_le_bytes([255, 0, 0, 0]),
            BlendMode::SourceOver,
            true,
        ));
        assert_eq!(tile.sample_depth(0, 0), Some(Fixed::MAX));
        assert_eq!(tile.get(tile.color.index(0, 0)), 0);

        // SourceOver onto transparent destination (dst_a == 0): straight alpha, zero dark fringing.
        let half_red = u32::from_le_bytes([200, 40, 20, 128]);
        assert!(tile.blend_visible(0, 0, depth_far, half_red, BlendMode::SourceOver, false));
        assert_eq!(tile.get(tile.color.index(0, 0)), half_red);
        assert_eq!(tile.sample_depth(0, 0), Some(Fixed::MAX));

        // SourceOver onto partially transparent destination (0 < dst_a < 255):
        // blending same color [200, 40, 20, 128] over [200, 40, 20, 128] keeps exact RGB [200, 40, 20]
        // and raises alpha to ~192 (128 + 128 * 127 / 255 = 191.75 -> 192).
        assert!(tile.blend_visible(0, 0, depth_near, half_red, BlendMode::SourceOver, true));
        let blended = tile.get(tile.color.index(0, 0)).to_le_bytes();
        assert_eq!(
            &blended[..3],
            &[200, 40, 20],
            "straight alpha must not darken RGB: {blended:?}"
        );
        assert!((191..=192).contains(&blended[3]), "alpha={blended:?}");
        assert_eq!(tile.sample_depth(0, 0), Some(depth_near));

        // Depth test rejects samples at equal or greater depth.
        assert!(!tile.blend_visible(
            0,
            0,
            depth_near,
            u32::from_le_bytes([0, 255, 0, 255]),
            BlendMode::SourceOver,
            true,
        ));
        assert!(!tile.blend_visible(
            0,
            0,
            depth_far,
            u32::from_le_bytes([0, 255, 0, 255]),
            BlendMode::SourceOver,
            true,
        ));

        // SourceOver onto opaque destination (dst_a == 255).
        assert!(tile.write_visible(1, 1, depth_far, u32::from_le_bytes([100, 0, 0, 255])));
        assert!(tile.blend_visible(
            1,
            1,
            depth_near,
            u32::from_le_bytes([0, 200, 0, 128]),
            BlendMode::SourceOver,
            false,
        ));
        let opaque_blend = tile.get(tile.color.index(1, 1)).to_le_bytes();
        assert!((48..=52).contains(&opaque_blend[0]), "{opaque_blend:?}");
        assert!((98..=102).contains(&opaque_blend[1]), "{opaque_blend:?}");
        assert_eq!(opaque_blend[3], 255);
        assert_eq!(tile.sample_depth(1, 1), Some(depth_far));

        // Add onto opaque dest saturates cleanly and onto transparent dest preserves color.
        assert!(tile.write_visible(2, 2, depth_far, u32::from_le_bytes([200, 100, 50, 255])));
        assert!(tile.blend_visible(
            2,
            2,
            depth_near,
            u32::from_le_bytes([200, 100, 40, 128]),
            BlendMode::Add,
            false,
        ));
        let add_opaque = tile.get(tile.color.index(2, 2)).to_le_bytes();
        assert_eq!(add_opaque[0], 255);
        assert!((149..=151).contains(&add_opaque[1]), "{add_opaque:?}");
        assert!((69..=71).contains(&add_opaque[2]), "{add_opaque:?}");
        assert_eq!(add_opaque[3], 255);

        let glow = u32::from_le_bytes([80, 180, 255, 160]);
        assert!(tile.blend_visible(3, 3, depth_near, glow, BlendMode::Add, false));
        assert_eq!(tile.get(tile.color.index(3, 3)), glow);
    });
}
