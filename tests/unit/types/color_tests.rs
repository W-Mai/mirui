use super::*;

#[test]
fn lerp_endpoints() {
    let a = Color::rgb(0, 100, 200);
    let b = Color::rgb(200, 50, 100);
    assert_eq!(Color::lerp(a, b, Fixed::ZERO), a);
    assert_eq!(Color::lerp(a, b, Fixed::ONE), b);
}

#[test]
fn lerp_midpoint() {
    let a = Color::rgb(0, 0, 0);
    let b = Color::rgb(200, 100, 60);
    let mid = Color::lerp(a, b, Fixed::ONE / 2);
    assert!((mid.r as i32 - 100).abs() <= 1);
    assert!((mid.g as i32 - 50).abs() <= 1);
    assert!((mid.b as i32 - 30).abs() <= 1);
}

#[test]
fn lerp_preserves_equal_channels_and_alpha_at_every_weight() {
    for weight in 0..=256 {
        let t = Fixed::from_ratio(weight, 256);
        for channel in 0..=255 {
            let color = Color::rgba(channel, 255 - channel, channel, 255 - channel);
            assert_eq!(Color::lerp(color, color, t), color);
        }
    }
}

#[test]
fn lerp_clamps_oob_t() {
    let a = Color::rgb(50, 50, 50);
    let b = Color::rgb(200, 200, 200);
    assert_eq!(Color::lerp(a, b, Fixed::from_int(-5)), a);
    assert_eq!(Color::lerp(a, b, Fixed::from_int(5)), b);
}
