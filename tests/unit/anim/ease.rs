use super::*;

#[test]
fn descriptors_preserve_samples_and_static_identity() {
    static CUSTOM: Easing = Easing::new(ease_out_cubic);
    for (curve, sample) in [
        (&LINEAR, linear as EaseFn),
        (&IN_QUAD, ease_in_quad),
        (&OUT_QUAD, ease_out_quad),
        (&IN_OUT_QUAD, ease_in_out_quad),
        (&IN_CUBIC, ease_in_cubic),
        (&OUT_CUBIC, ease_out_cubic),
        (&IN_OUT_CUBIC, ease_in_out_cubic),
    ] {
        assert!(curve == core::hint::black_box(curve));
        assert!(curve != &CUSTOM);
        assert_eq!(curve.sample(Fixed::ZERO), Fixed::ZERO);
        assert_eq!(curve.sample(Fixed::ONE), Fixed::ONE);
        for step in 0..=256 {
            let t = Fixed::from_ratio(step, 256);
            assert_eq!(curve.sample(t), sample(t));
        }
    }
}
