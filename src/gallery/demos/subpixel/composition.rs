use super::state::{BAR_H, BAR_MARGIN, BAR_W, BarState, START_Y};
use crate::prelude::*;
use crate::ui::widgets::{ParagraphStyle, Text, TextAlign};

#[compose]
pub fn build_widgets() {
    ui! {
        Column (
            grow: 1,
            padding: Padding::all(12),
            style: StylePreset::CENTER,
            bg_color: ColorToken::Surface
        ) {
            View (
                id: "subpixel_stage",
                width: Dimension::FULL,
                max_width: 480,
                min_height: 140,
                grow: 1,
                max_height: 360,
                padding: Padding::all(12),
                direction: FlexDirection::Column,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 18,
                clip_children: true
            ) {
                Row (
                    frame: (Dimension::FULL, 32),
                    align: AlignItems::Center,
                    padding: Padding::horizontal(4)
                ) {
                    Text (
                        "Pixel-snapped",
                        grow: 1,
                        font_size: 13,
                        text_color: ColorToken::Error,
                        paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
                    )
                    Text (
                        "Q24.8 subpixel",
                        grow: 1,
                        font_size: 13,
                        text_color: ColorToken::Secondary,
                        paragraph: ParagraphStyle::label().with_align(TextAlign::End)
                    )
                }
                View (
                    id: "subpixel_arena",
                    width: Dimension::FULL,
                    grow: 1,
                    bg_color: ColorToken::Surface,
                    border_radius: 12,
                    clip_children: true
                ) {
                    View (
                        id: "subpixel_snapped_bar",
                        bg_color: ColorToken::Error,
                        position: Position::Absolute,
                        left: BAR_MARGIN,
                        top: START_Y,
                        frame: (BAR_W, BAR_H),
                        border_radius: 4
                    ) [
                        BarState {
                            y: Fixed::from_int(START_Y),
                            speed_per_second: Fixed::from_ratio(135, 64),
                            snap: true,
                            x: Fixed::from_int(BAR_MARGIN),
                            right_anchored: false,
                        },
                    ]
                    View (
                        id: "subpixel_smooth_bar",
                        bg_color: ColorToken::Secondary,
                        position: Position::Absolute,
                        left: 0,
                        top: START_Y,
                        frame: (BAR_W, BAR_H),
                        border_radius: 4
                    ) [
                        BarState {
                            y: Fixed::from_int(START_Y),
                            speed_per_second: Fixed::from_ratio(135, 64),
                            snap: false,
                            x: Fixed::ZERO,
                            right_anchored: true,
                        },
                    ]
                }
            }
        }
    };
}
