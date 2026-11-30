use super::gesture::pinch_target;
use super::state::PinchModel;
use crate::prelude::*;
use crate::ui::widgets::{ParagraphStyle, Text};

#[compose]
pub(super) fn build_widgets(model: model!(PinchModel)) {
    ui! {
        Column (
            style: StylePreset::EXPAND,
            padding: Padding::all(16),
            row_gap: 12,
            bg_color: ColorToken::Surface
        ) {
            View (
                frame: (Dimension::FULL, 32),
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 16
            ) {
                Text (
                    text: ${ format_args!("{}", model.status()) },
                    capacity: 64,
                    style: StylePreset::FILL,
                    font_size: 13,
                    text_color: ColorToken::OnSurface,
                    paragraph: ParagraphStyle::label(),
                    id: "pinch_status"
                )
            }
            Stack (style: (StylePreset::EXPAND, StylePreset::CENTER)) {
                pinch_target (model.clone())
            }
            Text (
                "Two-pointer gesture, live transform",
                frame: (Dimension::FULL, 20),
                font_size: 12,
                text_color: ColorToken::OnSurfaceVariant,
                paragraph: ParagraphStyle::label()
            )
        }
    };
}
