use super::*;

#[test]
fn zero_is_constructible() {
    assert_eq!(Point::ZERO, Point::new(Fixed::ZERO, Fixed::ZERO));
}
