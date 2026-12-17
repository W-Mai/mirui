//! Studio dark theme, semantic palette, single-line label style, and reusable
//! `style! { ... }` presets for the preview chrome.

use mirui::prelude::*;
use mirui::types::{Color, Fixed};
use mirui::ui::layout::{AlignItems, FlexDirection, Padding};
use mirui::ui::theme::{ColorToken, Theme, ThemedColor};
use mirui::ui::widgets::{ParagraphStyle, TextWrap};

pub const HUD_HEIGHT: i32 = 44;
pub const INSPECTOR_HEIGHT: i32 = 34;
pub const HELP_CARD_HEIGHT: i32 = 104;
pub const DIAG_BAR_HEIGHT: i32 = 30;
pub const DIAG_DRAWER_EXTRA: i32 = 88;
pub(crate) const STAGE_PADDING: i32 = 24;

// Semantic chrome colors (kept centralized instead of scattered raw RGB literals).
pub(crate) const DOCK_BG: Color = Color::rgb(19, 21, 26);
pub(crate) const WELL_BG: Color = Color::rgb(13, 15, 19);
pub(crate) const WELL_BORDER: Color = Color::rgb(40, 44, 56);
pub(crate) const INSPECTOR_BG: Color = Color::rgb(15, 17, 22);
pub(crate) const INSPECTOR_WELL_BG: Color = Color::rgb(12, 13, 17);
pub(crate) const CHIP_BG: Color = Color::rgb(21, 24, 31);
pub(crate) const CHIP_BORDER: Color = Color::rgb(36, 40, 52);
pub(crate) const DIVIDER_COLOR: Color = Color::rgb(38, 42, 54);
pub(crate) const ICON_MUTED: Color = Color::rgb(180, 186, 204);
pub(crate) const ICON_SUBTLE: Color = Color::rgb(164, 170, 188);
pub(crate) const TEXT_SOFT: Color = Color::rgb(202, 208, 224);
pub(crate) const TEXT_DIM: Color = Color::rgb(112, 120, 142);
pub(crate) const INDIGO_FG: Color = Color::rgb(176, 190, 255);
pub(crate) const CYAN_FG: Color = Color::rgb(132, 212, 255);
pub(crate) const AMBER_FG: Color = Color::rgb(248, 204, 112);
pub(crate) const EMERALD_FG: Color = Color::rgb(104, 218, 142);
pub(crate) const CORAL_FG: Color = Color::rgb(246, 128, 136);

/// Studio dark theme aligned with the mirui Playground palette.
pub fn studio_theme() -> Theme {
    let rgb = Color::rgb;
    Theme::dark().with_many([
        (ColorToken::Surface, rgb(16, 17, 21)),
        (ColorToken::OnSurface, rgb(236, 238, 244)),
        (ColorToken::SurfaceVariant, rgb(26, 28, 36)),
        (ColorToken::OnSurfaceVariant, rgb(148, 156, 172)),
        (ColorToken::Outline, rgb(42, 46, 58)),
        (ColorToken::Primary, rgb(111, 130, 255)),
        (ColorToken::OnPrimary, rgb(14, 15, 18)),
        (ColorToken::Success, rgb(64, 198, 112)),
        (ColorToken::Error, rgb(228, 76, 86)),
    ])
}

/// Non-wrapping single-line label style so compact HUD chips never split across lines.
pub(crate) const fn label() -> ParagraphStyle {
    ParagraphStyle::new()
        .with_wrap(TextWrap::NoWrap)
        .with_max_lines(1)
}

pub(crate) const WELL: StylePreset = style! {
    padding: 2,
    gap: 2,
    border_radius: 8,
    border: (ThemedColor::Raw(WELL_BORDER), 1),
    bg_color: ThemedColor::Raw(WELL_BG),
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};

pub(crate) const INSPECTOR_WELL: StylePreset = style! {
    padding: 2,
    gap: 1,
    border_radius: 6,
    border: (ThemedColor::Raw(CHIP_BORDER), 1),
    bg_color: ThemedColor::Raw(INSPECTOR_WELL_BG),
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};

pub(crate) const TELEMETRY_CHIP: StylePreset = style! {
    padding: Padding::hv_px(6, 3),
    gap: 4,
    border_radius: 5,
    border: (ThemedColor::Raw(CHIP_BORDER), 1),
    bg_color: ThemedColor::Raw(CHIP_BG),
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};

pub(crate) const ICON_BTN_STYLE: StylePreset = style! {
    padding: Padding::hv_px(5, 4),
    border_radius: 5,
    direction: FlexDirection::Row,
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};

pub(crate) const COMPACT_BTN_STYLE: StylePreset = style! {
    padding: Padding::hv_px(5, 2),
    border_radius: 4,
    direction: FlexDirection::Row,
    align: AlignItems::Center,
    shrink: Fixed::ZERO,
};
