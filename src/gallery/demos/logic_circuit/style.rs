use crate::prelude::Color;

pub(super) const INK: Color = Color::rgb(8, 40, 104);
pub(super) const BACKGROUND: Color = Color::rgb(244, 251, 255);
pub(super) const PANEL: Color = Color::rgb(222, 240, 255);
pub(super) const WORK: Color = Color::rgb(186, 220, 251);
pub(super) const LINE: Color = Color::rgb(131, 179, 231);
pub(super) const MUTED: Color = Color::rgb(51, 87, 132);
pub(super) const ACCENT: Color = Color::rgb(0, 83, 216);
pub(super) const SIGNAL_OFF: Color = Color::rgb(13, 39, 87);
pub(super) const SIGNAL_ON: Color = Color::rgb(12, 234, 242);
pub(super) const GREEN: Color = Color::rgb(0, 104, 81);
pub(super) const RED: Color = Color::rgb(199, 29, 63);
pub(super) const STAR_EMPTY: Color = Color::rgb(110, 160, 209);
/// The side column right of the board: left, top, width and height.
pub(super) const SIDE: (i32, i32, i32, i32) = (358, 30, 118, 264);
/// Left edge and width of the side column's contents.
pub(super) const SIDE_LEFT: i32 = 364;
pub(super) const SIDE_WIDTH: i32 = 106;
/// The rows of side buttons: board tools, scanner and the main action.
pub(super) const SCAN_TOP: i32 = 196;
pub(super) const TOOLS_TOP: i32 = 228;
pub(super) const PRIMARY_TOP: i32 = 262;
/// The live truth table in the side column.
pub(super) const LIVE_TOP: i32 = 80;
pub(super) const fn live_step(inputs: u8) -> i32 {
    match inputs {
        1 => 45,
        2 => 28,
        _ => 15,
    }
}
/// The input pads: left edge, width and height.
pub(super) const PAD_LEFT: i32 = 8;
pub(super) const PAD_WIDTH: i32 = 40;
pub(super) const PAD_HEIGHT: i32 = 68;
/// The Y pad right of the output pin.
pub(super) const OUTPUT_PAD: (i32, i32, i32, i32) = (313, 128, 40, 68);
/// The result card over the board.
pub(super) const CARD: (i32, i32, i32, i32) = (72, 72, 336, 176);
/// Rows of the full table on the truth page.
pub(super) const TRUTH_TOP: i32 = 74;
pub(super) const fn truth_step(inputs: u8) -> i32 {
    192 >> inputs
}
pub(super) const fn truth_font(inputs: u8) -> u16 {
    match inputs {
        1 => 18,
        2 => 14,
        _ => 12,
    }
}

pub(super) const fn switch_x(count: u8, index: u8) -> i32 {
    SIDE_LEFT + SIDE_WIDTH / 2 + 17 * (2 * index as i32 + 1 - count as i32)
}
