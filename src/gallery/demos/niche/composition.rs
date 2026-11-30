use super::card::Card;
use crate::prelude::*;
use crate::ui::widgets::{ParagraphStyle, Text, TextAlign};

#[compose]
pub fn build_widgets() {
    ui! {
        Column (
            grow: 1,
            padding: Padding::all(12),
            direction: FlexDirection::Column,
            style: StylePreset::CENTER,
            row_gap: 8
        ) {
            Text (
                "Named slots",
                frame: (Dimension::FULL, 24),
                max_width: 420,
                font_size: 18,
                text_color: ColorToken::OnSurface
            )
            Card (width: Dimension::FULL, max_width: 420, height: 156) {
                @header {
                    Text (
                        "Alert",
                        grow: 1,
                        text_color: ColorToken::OnPrimary,
                        paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
                    )
                }
                @body {
                    Column (direction: FlexDirection::Column, grow: 1) {
                        Text (
                            "@header @body @footer",
                            text_color: ColorToken::OnSurface
                        )
                        Text (
                            "each pick their own slot.",
                            text_color: ColorToken::OnSurface
                        )
                    }
                }
                @footer {
                    Text (
                        "Footer slot",
                        font_size: 12,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                }
            }
            Card (width: Dimension::FULL, max_width: 420, height: 104) {
                @body {
                    Column (direction: FlexDirection::Column, grow: 1) {
                        Text (
                            "body only. header uses",
                            text_color: ColorToken::OnSurface
                        )
                        Text (
                            "its @@ fallback content.",
                            text_color: ColorToken::OnSurface
                        )
                    }
                }
            }
        }
    };
}
