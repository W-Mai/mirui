use crate::prelude::Color;

pub(super) const INK: Color = Color::rgb(28, 47, 93);
pub(super) const BACKGROUND: Color = Color::rgb(255, 251, 240);
pub(super) const PANEL: Color = Color::rgb(252, 250, 244);
pub(super) const WORK: Color = Color::rgb(236, 235, 232);
pub(super) const LINE: Color = Color::rgb(190, 197, 205);
pub(super) const MUTED: Color = Color::rgb(65, 83, 115);
pub(super) const ACCENT: Color = Color::rgb(196, 74, 36);
pub(super) const CYAN: Color = Color::rgb(45, 102, 189);
pub(super) const GREEN: Color = Color::rgb(32, 133, 106);
pub(super) const RED: Color = Color::rgb(195, 57, 44);
/// Secondary text on the header and tiles.
pub(super) const DIM: Color = Color::rgb(46, 67, 116);
/// Header buttons.
pub(super) const HEADER_BUTTON: Color = Color::rgb(52, 79, 142);
/// A star not earned on the result card.
pub(super) const STAR_EMPTY: Color = Color::rgb(210, 214, 230);

/// The factory floor: left, top, width and height.
pub(super) const FRAME: (i32, i32, i32, i32) = (2, 30, 366, 264);
/// The grid inside the floor, under its column numbers.
pub(super) const GRID_LEFT: i32 = 25;
pub(super) const GRID_TOP: i32 = 64;
pub(super) const CELL: i32 = 36;
/// The side column right of the floor, and its contents.
pub(super) const SIDE: (i32, i32, i32, i32) = (372, 30, 104, 264);
pub(super) const SIDE_LEFT: i32 = 377;
pub(super) const SIDE_WIDTH: i32 = 94;
/// The rows of side buttons: the tool, rotate / undo / step, and run.
pub(super) const TOOL_TOP: i32 = 198;
pub(super) const TOOLS_TOP: i32 = 230;
pub(super) const PRIMARY_TOP: i32 = 262;
/// The order tiles on the order page.
pub(super) const TILE_WIDTH: i32 = 174;
pub(super) const TILE_HEIGHT: i32 = 58;
/// The result card over the floor.
pub(super) const CARD: (i32, i32, i32, i32) = (70, 84, 300, 150);
