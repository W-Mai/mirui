use crate::prelude::{Color, Dimension, Padding};

pub(super) const CLEAR: Color = Color::rgba(0, 0, 0, 0);
pub(super) const INK: Color = color(0xc6cefd);
pub(super) const PANEL: Color = color(0xf3f4ff);
pub(super) const CONTROL: Color = color(0xfafaff);
pub(super) const TRACK: Color = color(0x9aa5d4);
pub(super) const ACTIVE: Color = color(0x234be6);
pub(super) const ALERT: Color = color(0xfa4568);
pub(super) const MUTED: Color = color(0x394471);
pub(super) const TEXT: Color = color(0x181e49);

pub(super) const fn color(value: u32) -> Color {
    Color::rgb(
        ((value >> 16) & 0xff) as u8,
        ((value >> 8) & 0xff) as u8,
        (value & 0xff) as u8,
    )
}

pub(super) fn symmetric_padding(vertical: i32, horizontal: i32) -> Padding {
    Padding {
        top: Dimension::px(vertical),
        right: Dimension::px(horizontal),
        bottom: Dimension::px(vertical),
        left: Dimension::px(horizontal),
    }
}
