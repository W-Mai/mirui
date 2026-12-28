use crate::prelude::*;
pub(super) const BACKGROUND: Color = Color::rgb(248, 252, 255);
pub(super) const BOARD: Color = Color::rgb(255, 255, 255);
pub(super) const PANEL: Color = Color::rgb(235, 243, 255);
pub(super) const DIVIDER: Color = Color::rgb(158, 185, 237);
pub(super) const CONTROL: Color = Color::rgb(211, 228, 255);
pub(super) const CONTROL_PRESSED: Color = Color::rgb(33, 93, 229);
pub(super) const CONTROL_DISABLED: Color = Color::rgb(212, 223, 244);
pub(super) const TEXT_DISABLED: Color = Color::rgb(115, 134, 171);
pub(super) const ACCENT: Color = Color::rgb(9, 60, 200);
pub(super) const LIGHT: Color = Color::rgb(255, 255, 255);
pub(super) const SUCCESS: Color = Color::rgb(1, 105, 95);
pub(super) const HINT: Color = Color::rgb(202, 14, 77);
pub(super) const TEXT: Color = Color::rgb(6, 33, 101);
pub(super) const MUTED: Color = Color::rgb(47, 76, 132);
pub(super) const SCRIM: Color = Color::rgba(13, 41, 98, 131);
pub(super) fn padding(vertical: i32, horizontal: i32) -> Padding {
    Padding {
        top: Dimension::px(vertical),
        right: Dimension::px(horizontal),
        bottom: Dimension::px(vertical),
        left: Dimension::px(horizontal),
    }
}
