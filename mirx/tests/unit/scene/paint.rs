use super::*;

#[test]
fn stop_sequence_requires_bounded_ascending_offsets() {
    let stop = |offset| GradientStop {
        offset,
        color: Color::rgba(0, 0, 0, 255),
    };
    let negative = Fixed::from_int(-1);
    let too_large = Fixed::from_int(2);
    assert!(!GradientStop::sequence_is_valid(&[]));
    assert!(GradientStop::sequence_is_valid(&[
        stop(Fixed::ZERO),
        stop(Fixed::ONE),
    ]));
    assert!(GradientStop::sequence_is_valid(&[
        stop(Fixed::ZERO),
        stop(Fixed::ZERO),
    ]));
    assert!(!GradientStop::sequence_is_valid(&[
        stop(Fixed::ONE),
        stop(Fixed::ZERO),
    ]));
    assert!(!GradientStop::sequence_is_valid(&[stop(negative)]));
    assert!(!GradientStop::sequence_is_valid(&[stop(too_large)]));
}
