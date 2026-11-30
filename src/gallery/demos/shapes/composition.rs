use super::view::Shapes;
use crate::prelude::*;
use crate::ui::widgets::{ParagraphStyle, Text, TextAlign};

#[compose]
pub fn build_widgets() {
    let now_ms = res!(optional MonoClock).with(|clock| clock.map_or(0, |clock| clock.now_ms()));

    //~focus-start
    ui! {
        Column (
            grow: 1,
            style: StylePreset::CENTER,
            padding: Padding::all(12),
            bg_color: ColorToken::Surface
        ) {
            View (
                grow: 1,
                width: Dimension::FULL,
                max_width: 440,
                max_height: 296
            ) {
                Row (
                    position: Position::Absolute,
                    left: 0,
                    top: 0,
                    frame: (Dimension::FULL, 38),
                    padding: Padding {
                        left: Dimension::px(14),
                        right: Dimension::px(14),
                        ..Default::default()
                    },
                    align: AlignItems::Center
                ) {
                    Text (
                        "Chronograph",
                        grow: 1,
                        font_size: 16,
                        text_color: ColorToken::OnSurface,
                        paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
                    )
                    Text (
                        "Tap to change the dial",
                        frame: (142, 24),
                        font_size: 12,
                        bg_color: ColorToken::SurfaceVariant,
                        text_color: ColorToken::OnSurfaceVariant,
                        border_radius: 12,
                        paragraph: ParagraphStyle::label()
                    )
                }
                Shapes (
                    start_ms: now_ms,
                    grow: 1.0,
                    width: Dimension::FULL,
                    height: Dimension::FULL
                ) on Tap(|event: event!(Tap), rows: query!(Shapes), commands: commands!()| {
                    let next = rows.get(event.target).copied().map(Shapes::next_dial);
                    if let Some(next) = next {
                        commands.insert(event.target, next);
                    }
                })
            }
        }
    };
    //~focus-end
}
