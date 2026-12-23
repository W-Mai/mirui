use super::GlyphPose;
use crate::types::{Fixed, Point};

#[kani::proof]
fn proof_glyph_pose_has_unit_tangent_full_i32() {
    let x: i32 = kani::any();
    let y: i32 = kani::any();
    let pose = GlyphPose::new(
        0,
        Point::ZERO,
        Point::new(
            Fixed::from_le_bytes(x.to_le_bytes()),
            Fixed::from_le_bytes(y.to_le_bytes()),
        ),
    );
    let exact = i128::from(x) * i128::from(x) + i128::from(y) * i128::from(y);
    let expected = (254_i128 * 254_i128..=258_i128 * 258_i128).contains(&exact);
    assert_eq!(pose.has_unit_tangent(), expected);
}
