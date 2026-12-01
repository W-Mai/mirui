//! Shared styles for the Gallery's API samples.

use crate::prelude::*;
use crate::ui::widgets::{Button, ParagraphStyle, Text};

pub(super) const CENTERED_SAMPLE: StylePreset = style!(
    align: AlignItems::Center,
    justify: JustifyContent::Center,
    padding: 20
);

pub(super) const CENTERED_LABEL: StylePreset<Text> =
    style!(width: Dimension::FULL, paragraph: ParagraphStyle::label());

pub(super) const PRIMARY_ACTION: StylePreset<Button> = style!(
    height: 44,
    border_radius: 22,
    normal_color: ColorToken::Primary,
    pressed_color: ColorToken::Secondary,
    text_color: ColorToken::OnPrimary
);

pub(super) const SECONDARY_ACTION: StylePreset<Button> = style!(
    height: 44,
    border_radius: 22,
    normal_color: ColorToken::Outline,
    pressed_color: ColorToken::SurfaceVariant,
    text_color: ColorToken::OnSurface
);

pub(super) const STEPPER_TRACK: StylePreset = style!(
    frame: (Dimension::FULL, 52),
    padding: 4,
    gap: 4,
    bg_color: ColorToken::SurfaceVariant,
    border_radius: 26,
    font_size: 26
);
