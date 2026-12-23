use super::{Scene, SceneOp};

#[test]
fn push_appends_and_chains() {
    let mut scene = Scene::new();
    scene.push(SceneOp::GroupEnd).push(SceneOp::PopClip);

    assert_eq!(scene.ops, [SceneOp::GroupEnd, SceneOp::PopClip]);
}

#[test]
fn has_unit_tangent_handles_i32_min_without_overflow() {
    use crate::types::{Fixed, Point};

    let min = Fixed::from_le_bytes(i32::MIN.to_le_bytes());
    let pose = super::GlyphPose::new(0, Point::ZERO, Point::new(min, min));
    assert!(!pose.has_unit_tangent());

    let unit = super::GlyphPose::new(0, Point::ZERO, Point::new(Fixed::ONE, Fixed::ZERO));
    assert!(unit.has_unit_tangent());
}
