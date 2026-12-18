//! Studio theme, semantic [`ColorToken`] vocabulary, single-line label style,
//! and reusable `style! { ... }` presets shared across the preview HUD and
//! built-in asset viewers.
//!
//! All palette colors live in [`studio_theme_for`]; widgets and custom views
//! reference only semantic [`ColorToken`] roles (or resolve them from
//! `res!(Theme)`), never scattered raw RGB literals.

use mirui::prelude::*;
use mirui::types::{Color, Fixed};
use mirui::ui::layout::{AlignItems, FlexDirection, Padding};
use mirui::ui::theme::{ColorToken, Theme, ThemeInfo, ThemedColor};
use mirui::ui::widgets::{ParagraphStyle, TextWrap};

use super::super::PreviewTheme;

pub const HUD_HEIGHT: i32 = 44;
pub const INSPECTOR_HEIGHT: i32 = 34;
pub const HELP_CARD_HEIGHT: i32 = 104;
pub const DIAG_BAR_HEIGHT: i32 = 30;
pub const DIAG_DRAWER_EXTRA: i32 = 88;
pub const MODELS_PANEL_WIDTH: i32 = 276;
pub(crate) const STAGE_PADDING: i32 = 24;

// Built-in ColorToken semantic aliases (mirroring `src/gallery/demos/iris/style.rs`).
pub(crate) const CANVAS: ColorToken = ColorToken::Surface;
pub(crate) const CHROME: ColorToken = ColorToken::SurfaceVariant;
pub(crate) const INK: ColorToken = ColorToken::OnSurface;
pub(crate) const MUTED: ColorToken = ColorToken::OnSurfaceVariant;
pub(crate) const BORDER: ColorToken = ColorToken::Outline;
pub(crate) const SHADOW: ColorToken = ColorToken::Shadow;
pub(crate) const PRIMARY: ColorToken = ColorToken::Primary;
pub(crate) const ON_PRIMARY: ColorToken = ColorToken::OnPrimary;
pub(crate) const INFO: ColorToken = ColorToken::Secondary;
pub(crate) const WARN: ColorToken = ColorToken::Tertiary;
pub(crate) const OK: ColorToken = ColorToken::Success;
pub(crate) const ERR: ColorToken = ColorToken::Error;

// Studio container & elevation custom tokens — all derived from the 14 built-in
// tokens inside `studio_theme_for` so dark and light themes stay unified.
pub(crate) const WELL: ColorToken = ColorToken::custom("studio.well");
pub(crate) const PANEL: ColorToken = ColorToken::custom("studio.panel");
pub(crate) const ELEVATED: ColorToken = ColorToken::custom("studio.elevated");
pub(crate) const KEYCAP: ColorToken = ColorToken::custom("studio.keycap");
pub(crate) const INK_SOFT: ColorToken = ColorToken::custom("studio.ink_soft");
pub(crate) const PRIMARY_SOFT: ColorToken = ColorToken::custom("studio.primary_soft");
pub(crate) const INFO_SOFT: ColorToken = ColorToken::custom("studio.info_soft");
pub(crate) const PRIMARY_BG: ColorToken = ColorToken::custom("studio.primary_bg");
pub(crate) const PRIMARY_BORDER: ColorToken = ColorToken::custom("studio.primary_border");
pub(crate) const OK_BG: ColorToken = ColorToken::custom("studio.ok_bg");
pub(crate) const OK_BORDER: ColorToken = ColorToken::custom("studio.ok_border");
pub(crate) const WARN_BG: ColorToken = ColorToken::custom("studio.warn_bg");
pub(crate) const WARN_BORDER: ColorToken = ColorToken::custom("studio.warn_border");
pub(crate) const ERR_BG: ColorToken = ColorToken::custom("studio.err_bg");
pub(crate) const ERR_SURFACE: ColorToken = ColorToken::custom("studio.err_surface");
pub(crate) const ERR_BORDER: ColorToken = ColorToken::custom("studio.err_border");
pub(crate) const CHECKER_A: ColorToken = ColorToken::custom("studio.checker_a");
pub(crate) const CHECKER_B: ColorToken = ColorToken::custom("studio.checker_b");
pub(crate) const BACKDROP_DARK: ColorToken = ColorToken::custom("studio.backdrop_dark");
pub(crate) const BACKDROP_LIGHT: ColorToken = ColorToken::custom("studio.backdrop_light");

/// Transparent sentinel for conditionally invisible chrome (e.g. idle floating pill).
pub(crate) const CLEAR: ThemedColor = ThemedColor::Raw(Color::rgba(0, 0, 0, 0));

/// Default Studio dark theme for the preview host chrome.
pub fn studio_theme() -> Theme {
    studio_theme_for(PreviewTheme::Dark)
}

/// Complete Studio theme (dark or light) with all 14 built-in [`ColorToken`]
/// roles plus derived studio surface/container custom tokens.
pub fn studio_theme_for(mode: PreviewTheme) -> Theme {
    let rgb = Color::rgb;
    let mix = |a: Color, b: Color, t: f32| a.blend_with(b, Fixed::from_f32(t));

    let (
        base,
        info,
        surface,
        on_surface,
        surface_variant,
        on_surface_variant,
        outline,
        shadow,
        primary,
        on_primary,
        secondary,
        on_secondary,
        tertiary,
        on_tertiary,
        success,
        error,
        is_dark,
    ) = match mode {
        PreviewTheme::Dark => (
            Theme::dark(),
            ThemeInfo::new("studio-dark", "Studio Dark", "mircc preview studio palette"),
            rgb(16, 17, 21),
            rgb(234, 238, 246),
            rgb(21, 24, 31),
            rgb(138, 146, 166),
            rgb(42, 46, 58),
            rgb(4, 5, 8),
            rgb(111, 130, 255),
            rgb(240, 244, 255),
            rgb(122, 206, 255),
            rgb(14, 18, 26),
            rgb(244, 186, 76),
            rgb(24, 18, 8),
            rgb(76, 214, 128),
            rgb(244, 102, 112),
            true,
        ),
        PreviewTheme::Light => (
            Theme::light(),
            ThemeInfo::new(
                "studio-light",
                "Studio Light",
                "mircc preview studio light palette",
            ),
            rgb(244, 246, 250),
            rgb(24, 28, 36),
            rgb(252, 253, 255),
            rgb(100, 108, 124),
            rgb(214, 220, 232),
            rgb(20, 24, 34),
            rgb(68, 86, 204),
            rgb(255, 255, 255),
            rgb(24, 122, 184),
            rgb(255, 255, 255),
            rgb(184, 118, 12),
            rgb(255, 255, 255),
            rgb(26, 148, 72),
            rgb(208, 52, 64),
            false,
        ),
    };

    let well = if is_dark {
        mix(surface, shadow, 0.25)
    } else {
        mix(surface, outline, 0.28)
    };
    let panel = mix(surface, surface_variant, 0.45);
    let elevated = if is_dark {
        mix(surface_variant, outline, 0.32)
    } else {
        mix(surface_variant, surface, 0.45)
    };
    let keycap = mix(elevated, outline, 0.35);
    let ink_soft = mix(on_surface, on_surface_variant, 0.32);
    let primary_soft = if is_dark {
        mix(primary, on_surface, 0.45)
    } else {
        primary
    };
    let info_soft = if is_dark {
        mix(secondary, on_surface, 0.25)
    } else {
        secondary
    };
    let primary_bg = mix(surface_variant, primary, if is_dark { 0.18 } else { 0.12 });
    let primary_border = mix(outline, primary, 0.48);
    let ok_bg = mix(surface, success, if is_dark { 0.16 } else { 0.12 });
    let ok_border = mix(outline, success, 0.45);
    let warn_bg = mix(surface, tertiary, if is_dark { 0.16 } else { 0.12 });
    let warn_border = mix(outline, tertiary, 0.45);
    let err_bg = mix(surface, error, if is_dark { 0.18 } else { 0.12 });
    let err_surface = mix(surface, error, if is_dark { 0.10 } else { 0.06 });
    let err_border = mix(outline, error, 0.50);
    let checker_a = if is_dark {
        mix(surface_variant, outline, 0.28)
    } else {
        mix(surface, outline, 0.18)
    };
    let checker_b = if is_dark {
        mix(surface_variant, surface, 0.35)
    } else {
        mix(surface, outline, 0.45)
    };
    let backdrop_dark = rgb(13, 15, 20);
    let backdrop_light = rgb(242, 244, 248);

    base.with_info(info).with_many([
        (ColorToken::Surface, surface),
        (ColorToken::OnSurface, on_surface),
        (ColorToken::SurfaceVariant, surface_variant),
        (ColorToken::OnSurfaceVariant, on_surface_variant),
        (ColorToken::Outline, outline),
        (ColorToken::Shadow, shadow),
        (ColorToken::Primary, primary),
        (ColorToken::OnPrimary, on_primary),
        (ColorToken::Secondary, secondary),
        (ColorToken::OnSecondary, on_secondary),
        (ColorToken::Tertiary, tertiary),
        (ColorToken::OnTertiary, on_tertiary),
        (ColorToken::Success, success),
        (ColorToken::Error, error),
        (WELL, well),
        (PANEL, panel),
        (ELEVATED, elevated),
        (KEYCAP, keycap),
        (INK_SOFT, ink_soft),
        (PRIMARY_SOFT, primary_soft),
        (INFO_SOFT, info_soft),
        (PRIMARY_BG, primary_bg),
        (PRIMARY_BORDER, primary_border),
        (OK_BG, ok_bg),
        (OK_BORDER, ok_border),
        (WARN_BG, warn_bg),
        (WARN_BORDER, warn_border),
        (ERR_BG, err_bg),
        (ERR_SURFACE, err_surface),
        (ERR_BORDER, err_border),
        (CHECKER_A, checker_a),
        (CHECKER_B, checker_b),
        (BACKDROP_DARK, backdrop_dark),
        (BACKDROP_LIGHT, backdrop_light),
    ])
}

/// Non-wrapping single-line label style so compact HUD chips never split across lines.
pub(crate) const fn label() -> ParagraphStyle {
    ParagraphStyle::new()
        .with_wrap(TextWrap::NoWrap)
        .with_max_lines(1)
}

pub(crate) const WELL_STYLE: StylePreset = style! {
    padding: 2,
    gap: 2,
    border_radius: 8,
    border: (ThemedColor::Token(BORDER), 1),
    bg_color: ThemedColor::Token(WELL),
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};

pub(crate) const INSPECTOR_WELL_STYLE: StylePreset = style! {
    padding: 2,
    gap: 1,
    border_radius: 6,
    border: (ThemedColor::Token(BORDER), 1),
    bg_color: ThemedColor::Token(WELL),
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};

pub(crate) const TELEMETRY_CHIP_STYLE: StylePreset = style! {
    padding: Padding::hv_px(6, 3),
    gap: 4,
    border_radius: 5,
    border: (ThemedColor::Token(BORDER), 1),
    bg_color: ThemedColor::Token(CHROME),
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};

pub(crate) const ICON_BUTTON_STYLE: StylePreset = style! {
    padding: Padding::hv_px(5, 4),
    border_radius: 5,
    direction: FlexDirection::Row,
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};

pub(crate) const COMPACT_BUTTON_STYLE: StylePreset = style! {
    padding: Padding::hv_px(5, 2),
    border_radius: 4,
    direction: FlexDirection::Row,
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};

pub(crate) const MODEL_STEP_BUTTON_STYLE: StylePreset = style! {
    width: 18,
    height: 18,
    border_radius: 4,
    direction: FlexDirection::Row,
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};

pub(crate) const MODEL_PILL_BUTTON_STYLE: StylePreset = style! {
    height: 19,
    padding: Padding::hv_px(6, 0),
    border_radius: 4,
    direction: FlexDirection::Row,
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};
