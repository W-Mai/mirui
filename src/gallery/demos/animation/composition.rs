use super::motion::AnimateX;
use crate::anim::{PlayMode, Tween, ease};
use crate::prelude::*;
use crate::ui::widgets::{ParagraphStyle, Text, TextAlign};

#[compose]
pub fn build_widgets() {
    //~focus-start
    ui! {
        Column (
            grow: 1,
            style: StylePreset::CENTER,
            padding: Padding::all(12)
        ) {
            View (
                id: "animation_stage",
                frame: (Dimension::FULL, 144),
                max_width: 320,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 24,
                clip_children: true
            ) {
                Row (
                    id: "animation_header",
                    frame: (Dimension::FULL, 52),
                    align: AlignItems::Center,
                    column_gap: 8,
                    padding: Padding::hv(16, 12)
                ) {
                    Text (
                        "Tween motion",
                        grow: 1,
                        font_size: 13,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
                    )
                    Text (
                        "Ping-pong",
                        frame: (84, 24),
                        font_size: 11,
                        bg_color: ColorToken::Outline,
                        text_color: ColorToken::OnSurface,
                        border_radius: 12,
                        paragraph: ParagraphStyle::label()
                    )
                }
                View (
                    position: Position::Absolute,
                    left: 18,
                    top: 85,
                    frame: (264, 4),
                    bg_color: ColorToken::Outline,
                    border_radius: 2
                )
                View (
                    bg_color: ColorToken::Primary,
                    border_radius: 18,
                    position: Position::Absolute,
                    left: 18,
                    top: 70,
                    frame: 36
                ) [
                    AnimateX(
                        Tween::new(
                                Fixed::from_int(18),
                                Fixed::from_int(246),
                                1200,
                                &ease::IN_OUT_CUBIC,
                                PlayMode::PingPong,
                            )
                            .into(),
                    ),
                ]
            }
        }
    };
    //~focus-end
}
