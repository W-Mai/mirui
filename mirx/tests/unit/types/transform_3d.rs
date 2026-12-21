use super::*;

#[test]
fn identity_is_default() {
    assert_eq!(Transform3D::default(), Transform3D::IDENTITY);
    assert!(Transform3D::IDENTITY.is_identity());
}

#[test]
fn perspective_term_changes_identity() {
    let transform = Transform3D {
        m20: Fixed64::from_ratio(1, 800),
        ..Transform3D::IDENTITY
    };
    assert!(!transform.is_identity());
}
