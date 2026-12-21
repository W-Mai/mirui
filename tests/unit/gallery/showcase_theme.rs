use super::*;

#[test]
fn showcase_installation_registers_both_palettes_and_selects_dark() {
    let mut app = App::headless(1, 1);
    install(&mut app);

    assert!(app.themes().get(DARK_ID).is_some());
    assert!(app.themes().get(LIGHT_ID).is_some());
    assert_eq!(app.theme().id().as_str(), DARK_ID);
}

#[test]
fn showcase_palettes_have_stable_ids_and_contrast() {
    for theme in [dark(), light()] {
        assert!(matches!(theme.id().as_str(), DARK_ID | LIGHT_ID));
        assert_ne!(
            theme.resolve(ColorToken::Surface),
            theme.resolve(ColorToken::OnSurface)
        );
        assert_ne!(
            theme.resolve(ColorToken::Primary),
            theme.resolve(ColorToken::OnPrimary)
        );
    }
}

#[test]
fn sample_palettes_are_neutral_greys_with_a_teal_action_and_no_purple() {
    for theme in [sample_dark(), sample_light()] {
        // The surfaces are neutral to the eye: no channel strays far from the others.
        for token in [
            ColorToken::Surface,
            ColorToken::SurfaceVariant,
            ColorToken::Outline,
            ColorToken::OnSurface,
        ] {
            let color = theme.resolve(token);
            assert!(color.r.abs_diff(color.b) <= 8, "{token:?} {color:?}");
        }
        // The action is teal: green and blue well over red, and green no less than blue.
        for token in [ColorToken::Primary, ColorToken::Secondary] {
            let color = theme.resolve(token);
            assert!(
                color.g >= color.b && color.g > color.r + 30,
                "{token:?} {color:?}"
            );
        }
        // Purple has red and blue over green.
        for token in [
            ColorToken::Primary,
            ColorToken::Secondary,
            ColorToken::Tertiary,
        ] {
            let color = theme.resolve(token);
            assert!(
                !(color.r > color.g && color.b > color.g),
                "{token:?} {color:?}"
            );
        }
        assert_ne!(
            theme.resolve(ColorToken::Primary),
            theme.resolve(ColorToken::OnPrimary)
        );
    }
    let mut app = App::headless(1, 1);
    super::install_sample(&mut app);
    assert_eq!(app.theme().id().as_str(), SAMPLE_DARK_ID);
    assert!(app.themes().get(SAMPLE_LIGHT_ID).is_some());
}
