use crate::gallery::demos::life::{self, LifeBoard};
use crate::prelude::*;
use crate::render::font::FontToken;
use crate::ui::widgets::{ParagraphStyle, TextAlign, TextVerticalAlign, TextWrap};

pub const VIEWPORT: (u16, u16) = (128, 128);

fn label(align: TextAlign) -> ParagraphStyle {
    ParagraphStyle {
        wrap: TextWrap::NoWrap,
        align,
        vertical_align: TextVerticalAlign::Center,
        max_lines: Some(1),
        ..ParagraphStyle::default()
    }
}

#[compose]
pub fn build_widgets(view_w: u16, view_h: u16) {
    let (cols, rows) = life::dims_from_px(i32::from(view_w), i32::from(view_h));
    let board: LifeBoard = life::seeded_board(cols, rows);

    ui! {
        View (
            id: "compact_life_shell",
            style: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                super::compact_layout::shell_style(
                    compact_life_shell.width,
                    compact_life_shell.height,
                    3,
                    4,
                )
            },
            row_gap: 4,
            column_gap: 4,
            bg_color: ColorToken::Surface
        ) {
            View (
                id: "compact_life_header",
                style: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                    super::compact_layout::header_style(
                        compact_life_shell.width,
                        compact_life_shell.height,
                        36,
                    )
                },
                row_gap: 3,
                column_gap: 4
            ) {
                View (
                    id: "compact_life_marker",
                    frame: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                        super::compact_layout::marker_frame(
                            compact_life_shell.width,
                            compact_life_shell.height,
                        )
                    },
                    bg_color: ColorToken::Success,
                    border_radius: 2
                )
                Text (
                    id: "compact_life_title",
                    "LIFE",
                    grow: 1,
                    style: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                        super::compact_layout::title_style(
                            compact_life_shell.width,
                            compact_life_shell.height,
                            label,
                        )
                    },
                    font: FontToken::Default,
                    font_size: 6,
                    text_color: ColorToken::OnSurface
                )
                Text (
                    id: "compact_life_mode",
                    "LOOP",
                    style: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                        super::compact_layout::mode_style(
                            compact_life_shell.width,
                            compact_life_shell.height,
                            28,
                            label,
                        )
                    },
                    font: FontToken::Default,
                    font_size: 6,
                    text_color: ColorToken::OnSurfaceVariant
                )
            }
            View (
                id: "compact_life_stage",
                style: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                    super::compact_layout::content_style(
                        compact_life_shell.width,
                        compact_life_shell.height,
                    )
                },
                padding: 2,
                bg_color: ColorToken::SurfaceVariant,
                border: (ColorToken::Outline, 1),
                border_radius: 8
            ) {
                View (
                    id: "compact_life_board",
                    grow: 1,
                    style: StylePreset::FILL,
                    bg_color: ColorToken::Surface,
                    border_radius: 5,
                    clip_children: true
                ) [
                    board,
                ]
            }
        }
    };
}

pub fn install<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    let info = app.backend.display_info();
    app.compose(parent, build_widgets(info.width, info.height));
}

#[cfg(feature = "std")]
pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    life::install_runtime(app);
    install(app, parent);
}

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::fixed(128, 128);

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/life_compact.rs"]
mod tests;
