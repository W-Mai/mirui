use super::*;

#[test]
fn drag_interpolation_handles_full_i16_span_and_u16_max_steps_without_overflow() {
    assert_eq!(interpolate_coord(i16::MIN, i16::MAX, 0, u16::MAX), i16::MIN);
    assert_eq!(
        interpolate_coord(i16::MIN, i16::MAX, u16::MAX, u16::MAX),
        i16::MAX
    );
    assert_eq!(
        interpolate_coord(i16::MAX, i16::MIN, u16::MAX, u16::MAX),
        i16::MIN
    );
    assert_eq!(interpolate_coord(0, 100, 1, 2), 50);
}
