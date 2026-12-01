use super::render::RenderShowcase;
use crate::prelude::*;
use crate::ui::widgets::{ParagraphStyle, Text};

#[compose]
pub fn build_widgets() {
    ui! {
        Column (
            padding: 16,
            row_gap: 6,
            bg_color: ColorToken::Surface,
            align: AlignItems::Stretch
        ) {
            Text (
                "Render showcase",
                height: 28,
                font_size: 20,
                text_color: ColorToken::OnSurface,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                "Gradient, clip, blur, fill rule, stroke and transform",
                height: 18,
                font_size: 12,
                text_color: ColorToken::OnSurfaceVariant,
                paragraph: ParagraphStyle::label_start()
            )
            RenderShowcase (grow: 1.0)
        }
    };
}
