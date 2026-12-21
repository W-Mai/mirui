use super::*;

#[test]
fn from_int_roundtrips() {
    assert_eq!(Fixed::from_int(0).to_le_bytes(), 0_i32.to_le_bytes());
    assert_eq!(Fixed::from_int(1).to_le_bytes(), 256_i32.to_le_bytes());
    assert_eq!(Fixed::from_int(-1).to_le_bytes(), (-256_i32).to_le_bytes());
    assert_eq!(Fixed::from_int(42).to_int(), 42);
}

#[test]
fn wire_bytes_roundtrip() {
    assert_eq!(
        Fixed::from_le_bytes(1234_i32.to_le_bytes()).to_le_bytes(),
        1234_i32.to_le_bytes()
    );
    assert_eq!(
        Fixed::from_le_bytes((-7_i32).to_le_bytes()).to_le_bytes(),
        (-7_i32).to_le_bytes()
    );
}

#[test]
fn to_f32_is_subpixel_aware() {
    let half = Fixed::from_ratio(1, 2);
    assert!((half.to_f32() - 0.5).abs() < 1e-6);
}

#[test]
fn to_parts_roundtrips_extremes_and_negatives() {
    for raw in [
        0,
        1,
        -1,
        127,
        -128,
        255,
        -255,
        256,
        -256,
        12345,
        -12345,
        i32::MIN,
        i32::MAX,
    ] {
        let fixed = Fixed::from_le_bytes(raw.to_le_bytes());
        let (whole, frac) = fixed.to_parts();
        assert_eq!((whole << 8) | i32::from(frac), raw);
    }
}
