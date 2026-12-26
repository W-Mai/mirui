#![allow(clippy::needless_update)]

use crate::prelude::*;
use crate::ui::IgnoreHitTest;
use crate::ui::widgets::{ButtonSize, ParagraphStyle};

use super::view::{CornerReticle, Diamond, PALETTE};

#[compose]
fn diamond_tile(
    tile_id: &'static str,
    inner_id: &'static str,
    color: Color,
    stroke: i32,
    reticle_col: ColorToken,
    badge_col: ColorToken,
    use_outline: Signal<bool>,
) -> Entity {
    let border_mode = use_outline.clone();
    ui! {
        Diamond (
            id: tile_id,
            color: color,
            line_width: Fixed::from_int(stroke),
            width: 84,
            height: 84,
            padding: 14,
            bg_color: ColorToken::SurfaceVariant,
            border_radius: 22,
            outline_color: ColorToken::Focus,
            outline_width: ${ if use_outline.get() { Fixed::from_int(4) } else { Fixed::ZERO } },
            border_color: ColorToken::Primary,
            border_width: ${ if border_mode.get() { Fixed::ZERO } else { Fixed::from_int(4) } }
        ) [
            CornerReticle::new(reticle_col, badge_col),
        ] {
            View (
                id: inner_id,
                frame: Dimension::FULL,
                border_radius: 10,
                border: (ColorToken::Outline, 1)
            ) [
                IgnoreHitTest,
            ]
        } on Tap(|event: event!(Tap), rows: query!(Diamond), commands: commands!()| {
            let next = rows.get(event.target).copied().map(Diamond::next_color);
            if let Some(next) = next {
                commands.insert(event.target, next);
            }
        })
    }
}

#[compose]
pub fn build_widgets() {
    let use_outline = Signal::new(true);
    let hint_mode = use_outline.clone();
    let btn_fill = use_outline.clone();
    let btn_label = use_outline.clone();
    let btn_text = use_outline.clone();
    let btn_tap = use_outline.clone();

    let tiles = [
        (
            "custom_view_tile_0",
            "custom_view_inner_0",
            PALETTE[0],
            2,
            ColorToken::Primary,
            ColorToken::Success,
        ),
        (
            "custom_view_tile_1",
            "custom_view_inner_1",
            PALETTE[1],
            3,
            ColorToken::Focus,
            ColorToken::Primary,
        ),
        (
            "custom_view_tile_2",
            "custom_view_inner_2",
            PALETTE[2],
            4,
            ColorToken::Tertiary,
            ColorToken::Secondary,
        ),
    ];

    //~focus-start
    ui! {
        Column (
            style: StylePreset::CENTER,
            padding: 12,
            gap: 10,
            bg_color: ColorToken::Surface
        ) {
            Row (
                width: Dimension::FULL,
                max_width: 480,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween,
                gap: 8
            ) {
                Column (grow: 1, gap: 2) {
                    Text (
                        "Custom vector view",
                        frame: (Dimension::FULL, 24),
                        font_size: 18,
                        text_color: ColorToken::OnSurface,
                        paragraph: ParagraphStyle::label_start()
                    )
                    Text (
                        ${
                            if hint_mode.get() {
                                "AfterChildren reticle — Outline (0px layout shift)"
                            } else {
                                "AfterChildren reticle — Border (insets inner box)"
                            }
                        },
                        frame: (Dimension::FULL, 16),
                        font_size: 11,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: ParagraphStyle::label_start()
                    )
                }
                Button (
                    id: "custom_view_ring_toggle",
                    size: ButtonSize::Custom,
                    frame: (94, 26),
                    padding: (6, 0),
                    border_radius: 13,
                    border: (ColorToken::Outline, 1),
                    normal_color: ${ if btn_fill.get() { ColorToken::Primary } else { ColorToken::SurfaceVariant } },
                    pressed_color: ColorToken::Primary,
                    style: StylePreset::CENTER
                ) {
                    Text (
                        ${ if btn_label.get() { "Ring: Outline" } else { "Ring: Border" } },
                        grow: 1,
                        height: Dimension::FULL,
                        font_size: 11,
                        text_color: ${ if btn_text.get() { ColorToken::OnPrimary } else { ColorToken::OnSurface } },
                        paragraph: ParagraphStyle::label()
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap { btn_tap.update(|v| *v = !*v); }
            }
            Row (
                id: "custom_view_tiles",
                justify: JustifyContent::SpaceEvenly,
                align: AlignItems::Center,
                frame: (Dimension::FULL, 108),
                max_width: 480
            ) {
                walk tiles with tile {
                    diamond_tile (
                        tile.0,
                        tile.1,
                        tile.2,
                        tile.3,
                        tile.4,
                        tile.5,
                        use_outline.clone()
                    )
                }
            }
        }
    };
    //~focus-end
}
