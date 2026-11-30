#![allow(clippy::needless_update)]

use crate::prelude::*;
use crate::ui::widgets::{ParagraphStyle, Text, TextAlign};

use super::view::{Diamond, PALETTE};

#[compose]
pub fn build_widgets() {
    //~focus-start
    ui! {
        Column (
            style: StylePreset::CENTER,
            grow: 1,
            padding: Padding::all(16),
            row_gap: 16,
            bg_color: ColorToken::Surface
        ) {
            Text (
                "Custom vector view",
                frame: (Dimension::FULL, 28),
                max_width: 480,
                font_size: 20,
                text_color: ColorToken::OnSurface,
                paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
            )
            Text (
                "Static path, tap a tile to recolour",
                frame: (Dimension::FULL, 18),
                max_width: 480,
                font_size: 12,
                text_color: ColorToken::OnSurfaceVariant,
                paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
            )
            Row (
                id: "custom_view_tiles",
                justify: JustifyContent::SpaceEvenly,
                align: AlignItems::Center,
                frame: (Dimension::FULL, 120),
                max_width: 480
            ) {
                Diamond (
                    color: PALETTE[0],
                    line_width: Fixed::from_int(2),
                    width: 88,
                    height: 88,
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 28
                ) on Tap(|event: event!(Tap), rows: query!(Diamond), commands: commands!()| {
                    let next = rows.get(event.target).copied().map(Diamond::next_color);
                    if let Some(next) = next {
                        commands.insert(event.target, next);
                    }
                })
                Diamond (
                    color: PALETTE[1],
                    line_width: Fixed::from_int(3),
                    width: 88,
                    height: 88,
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 28
                ) on Tap(|event: event!(Tap), rows: query!(Diamond), commands: commands!()| {
                    let next = rows.get(event.target).copied().map(Diamond::next_color);
                    if let Some(next) = next {
                        commands.insert(event.target, next);
                    }
                })
                Diamond (
                    color: PALETTE[2],
                    line_width: Fixed::from_int(4),
                    width: 88,
                    height: 88,
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 28
                ) on Tap(|event: event!(Tap), rows: query!(Diamond), commands: commands!()| {
                    let next = rows.get(event.target).copied().map(Diamond::next_color);
                    if let Some(next) = next {
                        commands.insert(event.target, next);
                    }
                })
            }
        }
    };
    //~focus-end
}
