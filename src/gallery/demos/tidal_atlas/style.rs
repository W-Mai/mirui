use crate::prelude::Color;

pub(super) const BACKGROUND: Color = Color::rgb(239, 246, 253);
pub(super) const PANEL: Color = Color::rgb(255, 253, 249);
pub(super) const LINE: Color = Color::rgb(149, 183, 206);
pub(super) const TEXT: Color = Color::rgb(22, 50, 83);
pub(super) const MUTED: Color = Color::rgb(68, 94, 123);
pub(super) const ACCENT: Color = Color::rgb(0, 99, 174);
pub(super) const PAPER: Color = Color::rgb(18, 75, 144);
pub(super) const DARK: Color = Color::rgb(255, 255, 255);
pub(super) const CONTROL: Color = Color::rgb(220, 235, 251);
pub(super) const CLEAR: Color = Color::rgba(0, 0, 0, 0);

/// The 6x6 board: its top-left corner, the cell size and the step between
/// cells.
pub(super) const BOARD_X: i32 = 6;
pub(super) const BOARD_Y: i32 = 10;
pub(super) const CELL: i32 = 48;
pub(super) const PITCH: i32 = 50;
/// The side panel right of the board.
pub(super) const PANEL_X: i32 = 314;
pub(super) const PANEL_W: i32 = 160;
/// The three tiles in hand, as large as board cells.
pub(super) const RACK_Y: i32 = 118;
pub(super) const RACK_PITCH: i32 = 56;
/// Where a harvest score sits in its cell before it rises.
pub(super) const GAIN_TOP: i32 = 18;

/// The top-left corner of a board cell.
pub(super) const fn cell_origin(index: usize) -> (i32, i32) {
    (
        BOARD_X + (index % 6) as i32 * PITCH,
        BOARD_Y + (index / 6) as i32 * PITCH,
    )
}

/// `color` with its opacity in eighths.
pub(super) const fn eighths(color: Color, alpha: u8) -> Color {
    let alpha = if alpha > 8 { 8 } else { alpha };
    Color {
        a: (alpha as u16 * 255 / 8) as u8,
        ..color
    }
}
