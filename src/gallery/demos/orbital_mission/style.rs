use crate::prelude::Color;
use crate::ui::widgets::ParagraphStyle;

pub(super) const INK: Color = Color::rgb(31, 34, 73);
pub(super) const BACKGROUND: Color = Color::rgb(255, 244, 218);
pub(super) const PANEL: Color = Color::rgb(255, 249, 239);
pub(super) const SPACE: Color = Color::rgb(22, 23, 62);
/// Buttons and readouts on the dark header, footer and plan panel.
pub(super) const DEEP: Color = Color::rgb(49, 47, 94);
pub(super) const LINE: Color = Color::rgb(206, 207, 239);
pub(super) const MUTED: Color = Color::rgb(154, 152, 190);
pub(super) const ORANGE: Color = Color::rgb(255, 144, 103);
pub(super) const CYAN: Color = Color::rgb(113, 244, 246);
pub(super) const VIOLET: Color = Color::rgb(231, 176, 255);
pub(super) const RED: Color = Color::rgb(255, 85, 61);
/// The planned path ahead of the craft.
pub(super) const COAST: Color = Color::rgba(250, 243, 231, 214);
pub(super) const CLEAR: Color = Color::rgba(0, 0, 0, 0);

/// The header ends and the pages begin here.
pub(super) const PAGE_TOP: i32 = 30;
/// The footer with the dial and the actions starts here.
pub(super) const FOOTER_TOP: i32 = 284;
/// The value boxes of the footer dial: Δv, then the burn angle.
pub(super) const DV_BOX: (i32, i32) = (96, 44);
pub(super) const ANGLE_BOX: (i32, i32) = (232, 38);

/// Wrapping text, such as a mission description.
pub(super) fn body_style() -> ParagraphStyle {
    ParagraphStyle::default().with_line_height(15)
}
