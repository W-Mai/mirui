use super::{TitlebarDoubleClickAction, compute_traffic_light_layout};

#[test]
fn default_integrated_height_expands_unflipped_superview_and_centers_buttons() {
    // Default integrated height is 38 pt; standard macOS button height is 12 pt;
    // AppKit's default NSTitlebarContainerView height is 28 pt (unflipped).
    let layout = compute_traffic_light_layout(38.0, 12.0, 28.0, false, None);
    assert!((layout.origin_x - 14.0).abs() < 1e-6);
    // top_y = (38 - 12) / 2 = 13; needed_h = 13 + 12 + 4 = 29 > 28
    assert!((layout.target_super_h - 29.0).abs() < 1e-6);
    // unflipped origin_y = target_super_h - top_y - btn_h = 29 - 13 - 12 = 4
    assert!((layout.origin_y - 4.0).abs() < 1e-6);
}

#[test]
fn tall_integrated_titlebar_expands_superview_downward_for_both_orientations() {
    let unflipped = compute_traffic_light_layout(48.0, 12.0, 28.0, false, None);
    // top_y = (48 - 12) / 2 = 18; needed_h = 18 + 12 + 4 = 34 > 28
    assert!((unflipped.target_super_h - 34.0).abs() < 1e-6);
    assert!((unflipped.origin_y - 4.0).abs() < 1e-6);
    assert!(unflipped.origin_y >= 0.0);
    assert!(unflipped.origin_y + 12.0 <= unflipped.target_super_h);

    let flipped = compute_traffic_light_layout(48.0, 12.0, 28.0, true, None);
    assert!((flipped.target_super_h - 34.0).abs() < 1e-6);
    assert!((flipped.origin_y - 18.0).abs() < 1e-6);
    assert!(flipped.origin_y + 12.0 <= flipped.target_super_h);
}

#[test]
fn explicit_traffic_light_offset_is_respected_and_clamped_non_negative() {
    let layout = compute_traffic_light_layout(38.0, 12.0, 28.0, true, Some((18, 16)));
    assert!((layout.origin_x - 18.0).abs() < 1e-6);
    assert!((layout.origin_y - 16.0).abs() < 1e-6);
    // needed_h = 16 + 12 + 4 = 32 > 28
    assert!((layout.target_super_h - 32.0).abs() < 1e-6);

    let clamped = compute_traffic_light_layout(28.0, 12.0, 28.0, false, Some((-4, -2)));
    assert!((clamped.origin_x - 0.0).abs() < 1e-6);
    assert!((clamped.target_super_h - 28.0).abs() < 1e-6);
    assert!((clamped.origin_y - 16.0).abs() < 1e-6);
}

#[test]
fn titlebar_double_click_action_parses_macos_defaults() {
    assert_eq!(
        TitlebarDoubleClickAction::from_apple_default(Some("Minimize")),
        TitlebarDoubleClickAction::Minimize
    );
    assert_eq!(
        TitlebarDoubleClickAction::from_apple_default(Some(" minimize ")),
        TitlebarDoubleClickAction::Minimize
    );
    assert_eq!(
        TitlebarDoubleClickAction::from_apple_default(Some("None")),
        TitlebarDoubleClickAction::None
    );
    assert_eq!(
        TitlebarDoubleClickAction::from_apple_default(Some("none")),
        TitlebarDoubleClickAction::None
    );
    assert_eq!(
        TitlebarDoubleClickAction::from_apple_default(Some("Maximize")),
        TitlebarDoubleClickAction::Zoom
    );
    assert_eq!(
        TitlebarDoubleClickAction::from_apple_default(Some("Fill")),
        TitlebarDoubleClickAction::Zoom
    );
    assert_eq!(
        TitlebarDoubleClickAction::from_apple_default(None),
        TitlebarDoubleClickAction::Zoom
    );
    assert_eq!(
        TitlebarDoubleClickAction::from_apple_default(Some("UnexpectedValue")),
        TitlebarDoubleClickAction::Zoom
    );
}

#[test]
fn appearance_name_maps_to_color_scheme() {
    use super::color_scheme_from_appearance_name;
    use crate::ui::ColorScheme;

    assert_eq!(
        color_scheme_from_appearance_name("NSAppearanceNameDarkAqua"),
        Some(ColorScheme::Dark)
    );
    assert_eq!(
        color_scheme_from_appearance_name("NSAppearanceNameAccessibilityHighContrastDarkAqua"),
        Some(ColorScheme::Dark)
    );
    assert_eq!(
        color_scheme_from_appearance_name("NSAppearanceNameAqua"),
        Some(ColorScheme::Light)
    );
    assert_eq!(
        color_scheme_from_appearance_name("NSAppearanceNameVibrantLight"),
        Some(ColorScheme::Light)
    );
    assert_eq!(color_scheme_from_appearance_name("Unknown"), None);
}
