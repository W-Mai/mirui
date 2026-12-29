use super::*;

#[test]
fn cie1931_lightness_is_monotone_and_hits_midpoint() {
    assert_eq!(cie1931_lightness_to_u8(0), 0);
    assert_eq!(cie1931_lightness_to_u8(255), 255);
    // CIE 1931 L*=50 (~128/255) corresponds to ~18.4% physical luminance (~47/255).
    let mid = cie1931_lightness_to_u8(128);
    assert!((44..=54).contains(&mid), "unexpected CIE midpoint: {mid}");

    for i in 1..=255u8 {
        assert!(
            cie1931_lightness_to_u16(i) >= cie1931_lightness_to_u16(i - 1),
            "non-monotone at {i}"
        );
        assert!(
            cie1931_lightness_to_u8(i) >= 1,
            "nonzero brightness must stay lit"
        );
    }
}

#[test]
fn cie1931_clamped_and_pwm_duty_respect_bounds() {
    assert_eq!(cie1931_lightness_to_u8_clamped(0, 8), 0);
    assert_eq!(cie1931_lightness_to_u8_clamped(1, 8), 8);
    assert_eq!(cie1931_lightness_to_u8_clamped(255, 8), 255);
    assert_eq!(cie1931_lightness_to_duty(0, 4095), 0);
    assert_eq!(cie1931_lightness_to_duty(255, 4095), 4095);
    let mid_12bit = cie1931_lightness_to_duty(128, 4095);
    assert!((700..=860).contains(&mid_12bit), "mid_12bit={mid_12bit}");
}
