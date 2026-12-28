use crate::prelude::Color;

pub(super) const BACKGROUND: Color = Color::rgb(255, 249, 235);
pub(super) const HEADER: Color = Color::rgb(255, 251, 239);
pub(super) const BOARD: Color = Color::rgb(248, 245, 238);
pub(super) const PANEL: Color = Color::rgb(251, 245, 221);
pub(super) const CONTROL: Color = Color::rgb(232, 240, 250);
pub(super) const CONTROL_DISABLED: Color = Color::rgb(201, 212, 232);
pub(super) const ACCENT: Color = Color::rgb(31, 87, 171);
pub(super) const TEXT: Color = Color::rgb(15, 51, 108);
pub(super) const MUTED: Color = Color::rgb(53, 82, 122);
pub(super) const TRACK: Color = Color::rgb(255, 248, 219);
pub(super) const TRACK_INACTIVE: Color = Color::rgb(210, 220, 227);
pub(super) const STATION_COLORS: [Color; 3] = [
    Color::rgb(15, 155, 127),
    Color::rgb(129, 70, 195),
    Color::rgb(223, 86, 27),
];
/// A parcel taken by the wrong station.
pub(super) const MISS: Color = Color::rgb(189, 40, 32);
/// The summary star before a clean shift fills it.
pub(super) const STAR_SLOT: Color = Color::rgb(183, 202, 224);
