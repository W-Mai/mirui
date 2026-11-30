use super::runtime::dims_from_px;
use super::runtime::install_runtime;
use super::state::seeded_board;
use crate::prelude::*;
use crate::ui::widgets::{ParagraphStyle, Text};

#[compose]
pub fn build_widgets(view_w: u16, view_h: u16) {
    let (cols, rows) = dims_from_px(view_w as i32, view_h as i32);
    let board = seeded_board(cols, rows);

    //~focus-start
    ui! {
        Column (
            id: "life_shell",
            bg_color: ColorToken::Surface,
            grow: 1,
            width: Dimension::FULL,
            padding: Padding::all(14),
            row_gap: 10,
            style: StylePreset::CENTER
        ) {
            Row (
                id: "life_header",
                frame: (Dimension::FULL, 44),
                max_width: 760,
                align: AlignItems::Center,
                column_gap: 10
            ) {
                Column (grow: 1, row_gap: 2) {
                    Text (
                        "Cellular field",
                        frame: (Dimension::FULL, 24),
                        font_size: 20,
                        text_color: ColorToken::OnSurface
                    )
                    Text (
                        "Toroidal life, seeded emitters",
                        frame: (Dimension::FULL, 16),
                        font_size: 12,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                }
                View (
                    frame: (76, 24),
                    padding: Padding::hv(8, 5),
                    direction: FlexDirection::Row,
                    align: AlignItems::Center,
                    column_gap: 5,
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 12
                ) {
                    View (
                        frame: 6,
                        bg_color: ColorToken::Success,
                        border_radius: 3
                    )
                    Text (
                        "Live",
                        grow: 1,
                        height: 14,
                        font_size: 12,
                        text_color: ColorToken::OnSurface,
                        paragraph: ParagraphStyle::label()
                    )
                }
            }
            View (
                id: "life_stage",
                width: Dimension::FULL,
                max_width: 760,
                min_height: 120,
                grow: 1,
                padding: Padding::all(8),
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 18
            ) {
                View (
                    id: "life_board",
                    width: Dimension::FULL,
                    grow: 1,
                    bg_color: ColorToken::Surface,
                    border_radius: 10,
                    clip_children: true
                ) [
                    board,
                ]
            }
            Text (
                "Gosper gun, acorn, glider feed",
                frame: (Dimension::FULL, 18),
                max_width: 760,
                font_size: 12,
                text_color: ColorToken::OnSurfaceVariant,
                paragraph: ParagraphStyle::label()
            )
        }
    };
    //~focus-end
}

pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    let info = app.backend.display_info();
    #[cfg(feature = "std")]
    crate::gallery::showcase_theme::install_sample(app);
    install_runtime(app);
    app.compose(parent, build_widgets(info.width, info.height));
}
