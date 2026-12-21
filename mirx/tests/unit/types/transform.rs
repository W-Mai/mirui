use super::*;

#[test]
fn identity_is_default() {
    assert_eq!(Transform::default(), Transform::IDENTITY);
}

#[test]
fn translate_preserves_identity_classification() {
    let t = Transform::translate(Fixed::ZERO, Fixed::ZERO);
    assert!(t.is_identity());
}

#[test]
fn non_zero_translate_breaks_identity() {
    let t = Transform::translate(Fixed::from_int(1), Fixed::ZERO);
    assert!(!t.is_identity());
}
