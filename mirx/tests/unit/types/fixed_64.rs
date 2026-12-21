use super::*;

#[test]
fn public_constructors_preserve_q48_16_values() {
    assert_eq!(Fixed64::from_int(7).to_int(), 7);
    assert!((Fixed64::from_ratio(1, 800).to_f64() - 0.001_235_961_914_062_5).abs() < f64::EPSILON);
    assert!((Fixed64::from_ratio(1, 4).to_f64() - 0.25).abs() < f64::EPSILON);
    assert_eq!(Fixed64(i64::MAX).to_parts(), (i64::MAX >> 16, u16::MAX));
    assert_eq!(Fixed64(i64::MIN).to_parts(), (i64::MIN >> 16, 0));
    assert_eq!(Fixed64(-1).to_parts(), (-1, u16::MAX));
}
