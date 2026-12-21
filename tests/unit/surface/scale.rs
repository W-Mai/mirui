use super::*;

#[test]
fn scale_falls_back_to_one_when_panel_reports_zero_mm() {
    let s = compute_scale(ScaleMode::default(), 800, 600, 0, 0);
    assert_eq!(s, Fixed::ONE);
}

#[test]
fn scale_quantises_high_dpi_to_quarter_steps() {
    let s = compute_scale(ScaleMode::default(), 800, 480, 154, 86);
    assert_eq!(s, Fixed::from_f32(1.25));
}

#[test]
fn scale_phone_class_panel() {
    let s = compute_scale(ScaleMode::default(), 720, 1440, 72, 145);
    assert_eq!(s, Fixed::from_f32(2.5));
}

#[test]
fn scale_clamps_at_four_when_driver_reports_bogus_size() {
    let s = compute_scale(ScaleMode::default(), 800, 600, 1, 1);
    assert_eq!(s, Fixed::from_int(4));
}

#[test]
fn scale_fixed_mode_passes_through_unchanged() {
    let s = compute_scale(ScaleMode::Fixed(Fixed::from_f32(2.5)), 800, 600, 154, 86);
    assert_eq!(s, Fixed::from_f32(2.5));
}
