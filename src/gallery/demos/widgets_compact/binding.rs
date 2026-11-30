use super::style::bitmap_label;
use crate::prelude::*;
use crate::ui::widgets::lazy_list::CreateCell;
use crate::ui::widgets::{Text, TextAlign};

pub(super) const ROW_HEIGHT: i32 = 12;
pub(super) const VIRTUAL_ITEM_COUNT: u32 = 600_000;
const ROW_LABELS: [&str; 8] = [
    "ALPHA", "BETA", "GAMMA", "DELTA", "EPS", "ZETA", "ETA", "THETA",
];

#[event]
pub(super) fn create_row(event: event!(CreateCell)) -> Entity {
    let item = event.item.clone();
    ui! {
        Row (
            width: Dimension::FULL,
            padding: Padding::horizontal(7),
            align: AlignItems::Center,
            bg_color: ColorToken::SurfaceVariant
        ) {
            Text (
                text: ${ ROW_LABELS[item.index() as usize % ROW_LABELS.len()] },
                grow: 1,
                font: FontToken::Default,
                font_size: 6,
                text_color: ColorToken::OnSurface,
                paragraph: bitmap_label(TextAlign::Start)
            )
            View (
                frame: 4,
                bg_color: ColorToken::Primary,
                border_radius: 2
            )
        }
    }
}
