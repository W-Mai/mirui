use super::motion::{AnimateTweenY, SpringBall};
use crate::anim::{BOUNCY, PlayMode, SMOOTH, Spring, Tween, ease};
use crate::prelude::*;
use crate::ui::widgets::{ParagraphStyle, Text};

#[compose]
pub fn build_widgets() {
    //~focus-start
    ui! {
        Column (
            style: StylePreset::CENTER,
            padding: 10
        ) {
            View (
                id: "spatial_animation_stage",
                frame: (Dimension::FULL, 280),
                max_width: 400,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 18,
                clip_children: true
            ) {
                Row (
                    id: "spatial_animation_header",
                    left: 12,
                    top: 12,
                    frame: (Dimension::percent(92), 24),
                    gap: 10
                ) {
                    Text (
                        "Tween",
                        grow: 1,
                        height: 24,
                        font_size: 12,
                        bg_color: ColorToken::Surface,
                        text_color: ColorToken::Error,
                        border_radius: 12,
                        paragraph: ParagraphStyle::label()
                    )
                    Text (
                        "Spring",
                        grow: 1,
                        height: 24,
                        font_size: 12,
                        bg_color: ColorToken::Surface,
                        text_color: ColorToken::Success,
                        border_radius: 12,
                        paragraph: ParagraphStyle::label()
                    )
                    Text (
                        "Elastic",
                        grow: 1,
                        height: 24,
                        font_size: 12,
                        bg_color: ColorToken::Surface,
                        text_color: ColorToken::Primary,
                        border_radius: 12,
                        paragraph: ParagraphStyle::label()
                    )
                }
                walk [58, 170, 282] with x {
                    View (
                        left: x,
                        top: 52,
                        frame: (2, 190),
                        bg_color: ColorToken::Outline,
                        border_radius: 1
                    )
                }
                View (
                    bg_color: ColorToken::Error,
                    left: 48,
                    top: 48,
                    frame: 22,
                    border_radius: 11
                ) [
                    AnimateTweenY(
                        Tween::new(
                                Fixed::from_int(48),
                                Fixed::from_int(220),
                                800,
                                &ease::IN_OUT_CUBIC,
                                PlayMode::PingPong,
                            )
                            .into(),
                    ),
                ]
                View (
                    bg_color: ColorToken::Success,
                    left: 160,
                    top: 48,
                    frame: 22,
                    border_radius: 11
                ) [
                    SpringBall {
                        spring: Spring::preset(
                                Fixed::from_int(48),
                                Fixed::from_int(220),
                                SMOOTH.as_spring().unwrap(),
                            )
                            .repeat(),
                        x: Fixed::from_int(160),
                    },
                ]
                View (
                    bg_color: ColorToken::Primary,
                    left: 272,
                    top: 48,
                    frame: 22,
                    border_radius: 11
                ) [
                    SpringBall {
                        spring: Spring::preset(
                                Fixed::from_int(48),
                                Fixed::from_int(220),
                                BOUNCY.as_spring().unwrap(),
                            )
                            .repeat(),
                        x: Fixed::from_int(272),
                    },
                ]
            }
        }
    };
    //~focus-end
}
