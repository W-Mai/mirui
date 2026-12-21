use super::*;

#[test]
fn dim_point_centre_resolves_to_half_rect() {
    let (x, y) = DimPoint::CENTER.resolve(Fixed::from_int(100), Fixed::from_int(40));
    assert_eq!(x.to_int(), 50);
    assert_eq!(y.to_int(), 20);
}

#[test]
fn dim_point_px_passthrough() {
    let (x, y) = DimPoint::px(30, 10).resolve(Fixed::from_int(100), Fixed::from_int(100));
    assert_eq!(x.to_int(), 30);
    assert_eq!(y.to_int(), 10);
}

#[test]
fn resolve_px() {
    let d = Dimension::Px(Fixed::from_int(50));
    assert_eq!(d.resolve(Fixed::from_int(200)), Some(Fixed::from_int(50)));
}

#[test]
fn resolve_percent() {
    let d = Dimension::Percent(Fixed::from_int(50));
    let result = d.resolve(Fixed::from_int(200)).unwrap();
    assert_eq!(result.to_int(), 100);
}

#[test]
fn resolve_percent_large_parent() {
    // Pre-i64-div, these parents all overflowed to negative Fixed.
    for parent in [640, 1280, 1920, 4096, 8192] {
        let got = Dimension::percent(100)
            .resolve(Fixed::from_int(parent))
            .unwrap();
        assert_eq!(got.to_int(), parent, "Percent(100) on parent={parent}");
    }
}

#[test]
fn resolve_percent_fraction_large_parent() {
    let d = Dimension::percent(33);
    let got = d.resolve(Fixed::from_int(1200)).unwrap();
    assert_eq!(got.to_int(), 396);
}

#[test]
fn resolve_auto() {
    assert_eq!(Dimension::Auto.resolve(Fixed::from_int(200)), None);
}

#[test]
fn from_i32() {
    let d: Dimension = 100.into();
    assert_eq!(d, Dimension::Px(Fixed::from_int(100)));
}

#[test]
fn add_px() {
    let a = Dimension::Px(Fixed::from_int(10));
    let b = Dimension::Px(Fixed::from_int(20));
    assert_eq!((a + b), Dimension::Px(Fixed::from_int(30)));
}

#[test]
fn mul_fixed() {
    let d = Dimension::Px(Fixed::from_int(10));
    let result = d * Fixed::from_f32(1.5);
    assert_eq!(result, Dimension::Px(Fixed::from_f32(15.0)));
}
