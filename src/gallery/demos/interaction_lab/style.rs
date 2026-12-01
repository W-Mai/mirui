use crate::prelude::{ColorToken, Dimension, Fixed};
use crate::ui::widgets::{ParagraphStyle, TextOverflow, TextWrap};

pub(super) const BACKGROUND: ColorToken = ColorToken::Surface;
pub(super) const PANEL: ColorToken = ColorToken::SurfaceVariant;
pub(super) const PANEL_ALT: ColorToken = ColorToken::Surface;
pub(super) const BORDER: ColorToken = ColorToken::Outline;
pub(super) const TEXT: ColorToken = ColorToken::OnSurface;
pub(super) const MUTED: ColorToken = ColorToken::OnSurfaceVariant;
/// Neutral fill for pressed targets and status banners.
pub(super) const RAISED: ColorToken = ColorToken::Outline;
/// The one accent: the primary target in each card and live scrolling.
pub(super) const ACCENT: ColorToken = ColorToken::Primary;
/// A mid-grey fill for secondary targets.
pub(super) const SLATE: ColorToken = ColorToken::Secondary;
pub(super) const ERROR: ColorToken = ColorToken::Error;

pub(super) const fn bounded_text(lines: u16) -> ParagraphStyle {
    let wrap = if lines == 1 {
        TextWrap::NoWrap
    } else {
        TextWrap::Word
    };
    ParagraphStyle::new()
        .with_wrap(wrap)
        .with_overflow(TextOverflow::Ellipsis)
        .with_max_lines(lines)
}

pub(super) const fn ellipsis_label() -> ParagraphStyle {
    ParagraphStyle::label()
        .with_overflow(TextOverflow::Ellipsis)
        .with_max_lines(1)
}

pub(super) const fn status_text() -> ParagraphStyle {
    ParagraphStyle::label_start()
        .with_overflow(TextOverflow::Ellipsis)
        .with_max_lines(1)
}

pub(super) fn card_width(width: Fixed) -> Dimension {
    if width < 800 {
        Dimension::FULL
    } else {
        Dimension::percent(48)
    }
}

pub(super) fn gesture_cell_width(width: Fixed) -> Dimension {
    if width < 400 {
        Dimension::percent(48)
    } else {
        Dimension::percent(23)
    }
}
