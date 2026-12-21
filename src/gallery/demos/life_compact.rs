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
            direction: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                super::compact_layout::shell_direction(
                    compact_life_shell.width,
                    compact_life_shell.height,
                )
            },
            padding: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                super::compact_layout::padding(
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
                width: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                    super::compact_layout::header_width(
                        compact_life_shell.width,
                        compact_life_shell.height,
                        36,
                    )
                },
                height: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                    super::compact_layout::header_height(
                        compact_life_shell.width,
                        compact_life_shell.height,
                    )
                },
                direction: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                    super::compact_layout::header_direction(
                        compact_life_shell.width,
                        compact_life_shell.height,
                    )
                },
                style: StylePreset::CENTER,
                row_gap: 3,
                column_gap: 4
            ) {
                View (
                    id: "compact_life_marker",
                    width: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                        super::compact_layout::marker_width(
                            compact_life_shell.width,
                            compact_life_shell.height,
                        )
                    },
                    height: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                        super::compact_layout::marker_height(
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
                    width: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                        super::compact_layout::title_width(
                            compact_life_shell.width,
                            compact_life_shell.height,
                        )
                    },
                    height: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                        super::compact_layout::title_height(
                            compact_life_shell.width,
                            compact_life_shell.height,
                        )
                    },
                    font: FontToken::Default,
                    font_size: 6,
                    text_color: ColorToken::OnSurface,
                    paragraph: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                        label(
                            super::compact_layout::text_align(
                                compact_life_shell.width,
                                compact_life_shell.height,
                            ),
                        )
                    }
                )
                Text (
                    id: "compact_life_mode",
                    "LOOP",
                    width: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                        super::compact_layout::mode_width(
                            compact_life_shell.width,
                            compact_life_shell.height,
                            28,
                        )
                    },
                    height: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                        super::compact_layout::mode_height(
                            compact_life_shell.width,
                            compact_life_shell.height,
                        )
                    },
                    font: FontToken::Default,
                    font_size: 6,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                        label(
                            super::compact_layout::mode_align(
                                compact_life_shell.width,
                                compact_life_shell.height,
                            ),
                        )
                    }
                )
            }
            View (
                id: "compact_life_stage",
                style: StylePreset::EXPAND,
                width: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                    super::compact_layout::content_width(
                        compact_life_shell.width,
                        compact_life_shell.height,
                    )
                },
                height: @(id(compact_life_shell).width, id(compact_life_shell).height) {
                    super::compact_layout::content_height(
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
