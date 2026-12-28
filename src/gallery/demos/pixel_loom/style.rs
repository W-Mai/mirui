use crate::core::i18n::Phrase;
use crate::gallery::play::pixel::{COLOR_COUNT, TEMPLATE_COUNT};
use crate::prelude::Color;
use crate::tr;

pub(super) const BACKGROUND: Color = Color::rgb(255, 251, 241);
pub(super) const BOARD: Color = Color::rgb(39, 96, 146);
pub(super) const PANEL: Color = Color::rgb(255, 246, 242);
pub(super) const CONTROL: Color = Color::rgb(247, 221, 204);
pub(super) const ACTIVE: Color = Color::rgb(188, 22, 61);
pub(super) const TEXT: Color = Color::rgb(67, 36, 45);
pub(super) const MUTED: Color = Color::rgb(117, 78, 79);
pub(super) const PALETTE: [Color; COLOR_COUNT as usize + 1] = [
    Color::rgb(29, 34, 43),
    Color::rgb(203, 179, 240),
    Color::rgb(185, 229, 171),
    Color::rgb(240, 211, 132),
    Color::rgb(234, 165, 134),
    Color::rgb(167, 212, 236),
    Color::rgb(242, 238, 224),
    Color::rgb(160, 93, 202),
    Color::rgb(52, 106, 219),
    Color::rgb(51, 26, 66),
    Color::rgb(218, 15, 56),
    Color::rgb(251, 107, 162),
    Color::rgb(255, 253, 251),
];
pub(super) const TEMPLATE_NAMES: [Phrase; TEMPLATE_COUNT as usize] = [
    tr!(en: "ALIEN", zh: "小外星人"),
    tr!(en: "SPROUT", zh: "风中绿芽"),
    tr!(en: "WINGED NOTE", zh: "会飞的信"),
    tr!(en: "SCARF CAT", zh: "追风"),
];
