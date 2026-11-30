use super::render::Field;
use super::state::Swarm;
use crate::prelude::*;
use crate::ui::widgets::{ParagraphStyle, Text, TextAlign};

#[compose]
pub fn build_widgets(swarm: model!(Swarm)) {
    //~focus-start
    ui! {
        Column (
            grow: 1,
            padding: Padding::all(12),
            bg_color: ColorToken::Surface
        ) {
            Row (
                frame: (Dimension::FULL, 34),
                padding: Padding {
                    left: Dimension::px(6),
                    right: Dimension::px(6),
                    ..Default::default()
                },
                align: AlignItems::Center
            ) {
                Text (
                    "Kinetic field",
                    grow: 1,
                    font_size: 16,
                    text_color: ColorToken::OnSurface,
                    paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
                )
                Text (
                    "12 nodes",
                    frame: (80, 24),
                    font_size: 12,
                    bg_color: ColorToken::SurfaceVariant,
                    text_color: ColorToken::OnSurfaceVariant,
                    border_radius: 12,
                    paragraph: ParagraphStyle::label()
                )
            }
            View (grow: 1, width: Dimension::FULL) [
                Field { swarm: swarm.clone() },
            ]
        }
    };
    //~focus-end
}
