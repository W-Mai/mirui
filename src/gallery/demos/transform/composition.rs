use super::motion::Spinner;
use crate::prelude::*;
use crate::types::Transform;
use crate::ui::widgets::{Image, ParagraphStyle, Text, TextAlign, WidgetTransform};

#[compose]
pub fn build_widgets() {
    ui! {
        Column (
            grow: 1,
            align: AlignItems::Center,
            padding: Padding::all(16),
            row_gap: 10,
            bg_color: ColorToken::Surface
        ) {
            Text (
                "Affine transforms",
                frame: (Dimension::FULL, 28),
                max_width: 440,
                font_size: 20,
                text_color: ColorToken::OnSurface,
                paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
            )
            Row (
                width: Dimension::FULL,
                max_width: 440,
                grow: 1,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceAround,
                padding: Padding::all(18),
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 18
            ) {
                Column (width: 120, align: AlignItems::Center, row_gap: 14) {
                    View (
                        frame: 76,
                        bg_color: ColorToken::Primary,
                        border_radius: 22
                    ) [
                        Spinner {
                            angle: Fixed::ZERO,
                            speed: Fixed::from_int(2),
                        },
                        WidgetTransform(Transform::IDENTITY),
                    ]
                    Text (
                        "View",
                        frame: (76, 22),
                        font_size: 13,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: ParagraphStyle::label()
                    )
                }
                Column (width: 120, align: AlignItems::Center, row_gap: 14) {
                    Image (
                        frame: 70,
                        src: "thumbs_up"
                    ) [
                        Spinner {
                            angle: Fixed::ZERO,
                            speed: Fixed::from_int(3),
                        },
                        WidgetTransform(Transform::IDENTITY),
                    ]
                    Text (
                        "Image",
                        frame: (76, 22),
                        font_size: 13,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: ParagraphStyle::label()
                    )
                }
            }
        }
    };
}
