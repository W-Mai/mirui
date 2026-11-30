use super::state::FlipCard;
use crate::prelude::*;
use crate::types::Transform3D;
use crate::ui::widgets::{ParagraphStyle, Text, WidgetTransform3D};

#[compose]
pub fn build_widgets() {
    let root = cx.parent();
    ui! {
        View (grow: 1, bg_color: ColorToken::Surface) {
            Text (
                "Projective flip, front and back",
                position: Position::Absolute,
                left: 16,
                top: 12,
                frame: (Dimension::FULL, 26),
                max_width: 360,
                font_size: 16,
                text_color: ColorToken::OnSurface
            )
            Column (
                position: Position::Absolute,
                bg_color: ColorToken::Primary,
                border_radius: 24,
                style: StylePreset::CENTER,
                row_gap: 8,
                clip_children: true
            ) [
                FlipCard {
                    angle_deg: super::PROJECTIVE_SPIN_PHASE,
                    speed_deg_per_second: Fixed::from_int(60),
                    front_color: ColorToken::Primary,
                    back_color: ColorToken::Error,
                    root,
                },
                WidgetTransform3D(Transform3D::IDENTITY),
            ] {
                Text (
                    "mirui",
                    frame: (Dimension::FULL, 34),
                    font_size: 22,
                    text_color: ColorToken::OnPrimary,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    "2.5D card",
                    frame: (Dimension::FULL, 22),
                    font_size: 12,
                    text_color: ColorToken::OnPrimary,
                    paragraph: ParagraphStyle::label()
                )
            }
        }
    };
}
