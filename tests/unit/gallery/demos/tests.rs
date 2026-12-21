use super::*;

#[test]
fn projective_spin_phase_avoids_singular_edge_on_frames() {
    use crate::types::Fixed;
    use crate::types::Transform3D;

    for half_step in 0..720 {
        let angle = PROJECTIVE_SPIN_PHASE + Fixed::from_ratio(half_step, 2);
        assert!(!Fixed::cos_deg(angle).is_zero(), "angle {angle:?}");
        assert!(!Fixed::cos_deg(-angle).is_zero(), "angle -{angle:?}");
        assert!(
            Transform3D::rotate_y_perspective(angle, Fixed::from_int(400))
                .inverse()
                .is_some(),
            "angle {angle:?}"
        );
    }
}
