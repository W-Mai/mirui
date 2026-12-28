use crate::prelude::Color;

pub(super) const BACKGROUND: Color = Color::rgb(15, 23, 53);
pub(super) const HEADER: Color = Color::rgba(21, 29, 64, 238);
pub(super) const PANEL: Color = Color::rgb(34, 44, 86);
pub(super) const WALL: Color = Color::rgb(31, 37, 76);
pub(super) const LINE: Color = Color::rgb(81, 100, 161);
pub(super) const TEXT: Color = Color::rgb(249, 250, 255);
pub(super) const MUTED: Color = Color::rgb(190, 202, 246);
pub(super) const ACCENT: Color = Color::rgb(149, 232, 255);
pub(super) const TEAL: Color = Color::rgb(107, 240, 255);
pub(super) const VIOLET: Color = Color::rgb(204, 178, 255);
pub(super) const ROSE: Color = Color::rgb(255, 150, 185);
/// The first, second and third echo, on the board and on their tapes.
pub(super) const ECHO_COLORS: [Color; 3] = [TEAL, VIOLET, ROSE];
