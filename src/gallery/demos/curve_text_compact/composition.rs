use super::geometry::text_path;
use super::state::CompactCurveMotion;
use super::style::{BACKGROUND, BORDER, MUTED, PANEL, TEXT, bitmap_line};
use crate::gallery::brand::MiruiMark;
use crate::prelude::*;
use crate::render::font::FontToken;
use crate::ui::IgnoreHitTest;
use crate::ui::widgets::{Text, TextAlign};

#[compose]
pub fn build_widgets(path: PathId) {
    ui! {
        Column (
            id: "compact_curve_text_shell",
            grow: 1,
            padding: Padding::all(6),
            row_gap: 4,
            bg_color: BACKGROUND
        ) {
            Row (height: 14, align: AlignItems::Center, column_gap: 4) {
                View (frame: 12) [
                    MiruiMark,
                ]
                Text (
                    "Curve text",
                    grow: 1,
                    height: 14,
                    font: FontToken::Default,
                    font_size: 6,
                    text_color: TEXT,
                    paragraph: bitmap_line(TextAlign::Start)
                )
            }
            View (id: "compact_curve_text_stage", grow: 1, clip_children: true) {
                Text (
                    id: "compact_curve_text_primary",
                    "mirui rides the wave    mirui rides the wave    ",
                    path: text_path(path, Fixed::ZERO),
                    style: StylePreset::OVERLAY,
                    font: FontToken::Default,
                    font_size: 8,
                    text_color: TEXT,
                    paragraph: bitmap_line(TextAlign::Start)
                ) [
                    IgnoreHitTest,
                    CompactCurveMotion::default(),
                ]
            }
            View (
                id: "compact_curve_text_footer",
                frame: (Dimension::FULL, 18),
                padding: Padding::hv(10, 3),
                bg_color: PANEL,
                border_color: BORDER,
                border_width: 1,
                border_radius: 8
            ) [
                IgnoreHitTest,
            ] {
                Text (
                    id: "compact_curve_text_footer_label",
                    "Auto loop",
                    grow: 1,
                    font: FontToken::Default,
                    font_size: 6,
                    text_color: MUTED,
                    paragraph: bitmap_line(TextAlign::Center)
                ) [
                    IgnoreHitTest,
                ]
            }
        }
    };
}
