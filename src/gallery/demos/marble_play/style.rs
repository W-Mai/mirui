use crate::prelude::{Color, Dimension, Fixed, Padding};

pub(super) const BOARD_WIDTH: i32 = 480;
/// The page area between the top bar and the status line.
pub(super) const BOARD_HEIGHT: i32 = 264;
pub(super) const INK: Color = color(0x17181c);
pub(super) const PANEL: Color = color(0x202126);
pub(super) const CONTROL: Color = color(0x2b2d34);
pub(super) const TRACK: Color = color(0x383b44);
pub(super) const ACTIVE: Color = color(0x3b55ff);
pub(super) const ALERT: Color = color(0xff4355);
pub(super) const MUTED: Color = color(0xaaadb7);
pub(super) const TEXT: Color = color(0xf6f7fb);

pub(super) const fn color(value: u32) -> Color {
    Color::rgb(
        ((value >> 16) & 0xff) as u8,
        ((value >> 8) & 0xff) as u8,
        (value & 0xff) as u8,
    )
}

pub(super) fn mix(a: u32, b: u32, amount: Fixed) -> Color {
    color(a).blend_with(color(b), amount)
}

pub(super) fn symmetric_padding(vertical: i32, horizontal: i32) -> Padding {
    Padding {
        top: Dimension::px(vertical),
        right: Dimension::px(horizontal),
        bottom: Dimension::px(vertical),
        left: Dimension::px(horizontal),
    }
}
