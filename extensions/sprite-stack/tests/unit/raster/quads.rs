use super::*;
use crate::raster::{Frame, Workspace};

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
