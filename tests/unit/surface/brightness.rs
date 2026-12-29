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

#[test]
fn brightness_ramp_eases_monotonically_retargets_smoothly_and_handles_large_timestamps() {
    let mut ramp = BrightnessRamp::new(255, BrightnessRamp::DEFAULT_DURATION_MS);
    assert!(!ramp.is_active());
    assert_eq!(ramp.current(), 255);

    // Dim from 255 -> 90 over 220 ms: strictly monotone downward with cubic ease-out
    // (halfway in time should cover ~87.5% of the perceptual distance).
    let t0 = u64::MAX - 500;
    ramp.set_target(90, t0);
    assert!(ramp.is_active());
    let mut prev = 255u8;
    let mut steps = 0usize;
    for dt in (16u64..=240).step_by(16) {
        if let Some(v) = ramp.advance(t0.saturating_add(dt)) {
            assert!(
                v < prev,
                "ramp down must stay strictly monotone: {v} vs {prev}"
            );
            prev = v;
            steps += 1;
        }
    }
    assert!(
        steps >= 6,
        "expected multi-frame smooth transition, got {steps} steps"
    );
    assert_eq!(ramp.current(), 90);
    assert!(!ramp.is_active());
    assert_eq!(ramp.advance(t0.saturating_add(300)), None);

    // Mid-flight retarget must start smoothly from current lightness without jumping.
    ramp.set_target(255, 1000);
    let mid = ramp.advance(1040).expect("mid-flight step");
    assert!(mid > 90 && mid < 255);
    ramp.set_target(12, 1040);
    assert_eq!(ramp.current(), mid);
    let next = ramp.advance(1060).expect("reversed step");
    assert!(
        next < mid,
        "reversed ramp must move downward from {mid}, got {next}"
    );
    let _ = ramp.advance(1400);
    assert_eq!(ramp.current(), 12);
    assert!(!ramp.is_active());

    // Tiny <= 2 unit nudges snap immediately for crisp 1-step spinbox feedback.
    ramp.set_target(14, 2000);
    assert_eq!(ramp.current(), 14);
    assert!(!ramp.is_active());

    // Explicit zero-duration retarget snaps an active ramp to the same target immediately.
    ramp.set_target_with_duration(255, 2100, 300);
    assert!(ramp.is_active());
    ramp.set_target_with_duration(255, 2120, 0);
    assert_eq!(ramp.current(), 255);
    assert!(!ramp.is_active());

    // Explicit snap cancels active ramps cleanly.
    ramp.set_target_with_duration(10, 2200, 300);
    assert!(ramp.is_active());
    ramp.snap(0);
    assert_eq!(ramp.current(), 0);
    assert!(!ramp.is_active());
}
