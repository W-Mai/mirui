use crate::app::ContinuumApp;
use alloc::format;
use mirui::{
    prelude::*,
    ui::theme::ColorToken::{OnSurface, Surface, SurfaceVariant},
    ui::widgets::{Button, ButtonSize, ParagraphStyle, Text, TextAlign, TextOverflow},
};
use mirui_sprite_stack::{Resolution, StackViewport, ViewportContent, ViewportOverlay};

fn label_style() -> ParagraphStyle {
    ParagraphStyle {
        align: TextAlign::Start,
        overflow: TextOverflow::Ellipsis,
        ..ParagraphStyle::label()
    }
}

#[mirui::compose]
pub(super) fn compact_shell(
    model: model!(ContinuumApp),
    resolution: Resolution,
    content: ViewportContent,
    overlay: ViewportOverlay,
) -> Entity {
    let label = label_style();
    ui! {
        Column (
            grow: 1.0,
            bg_color: Surface,
            clip_children: true,
            min_height: 0
        ) {
            StackViewport (
                stage: model.stage(),
                resolution: resolution,
                grow: 1.0,
                width: Dimension::percent(100),
                min_height: 0,
                clip_children: true
            ) [
                content,
                overlay,
            ]
            Row (
                width: Dimension::percent(100),
                height: 20,
                shrink: 0.0,
                padding: Padding::all(2),
                gap: 3,
                bg_color: SurfaceVariant,
                align: AlignItems::Center
            ) {
                Text (
                    text: ${
                        let hud = model.hud();
                        let tag = &hud.world.spec().slug[..3];
                        format!(
                            "K{}+{:02} {}",
                            hud.station_m / 1000,
                            (hud.station_m % 1000) / 10,
                            tag
                        )
                    },
                    font_size: 8,
                    height: 12,
                    min_width: 0,
                    grow: 1.0,
                    text_color: OnSurface,
                    paragraph: label
                )
                Button (
                    text: "V",
                    size: ButtonSize::Custom,
                    width: 18,
                    height: 16,
                    shrink: 0.0,
                    font_size: 8,
                    padding: Padding::all(1),
                    border_radius: 2,
                    normal_color: ThemedColor::from(SurfaceVariant),
                    text_color: ThemedColor::from(OnSurface),
                    pressed_color: ThemedColor::from(OnSurface),
                    pressed_text_color: ThemedColor::from(Surface)
                ) on Tap {
                    model.cycle_style();
                }
                Button (
                    text: "N",
                    size: ButtonSize::Custom,
                    width: 18,
                    height: 16,
                    shrink: 0.0,
                    font_size: 8,
                    padding: Padding::all(1),
                    border_radius: 2,
                    normal_color: ThemedColor::from(SurfaceVariant),
                    text_color: ThemedColor::from(OnSurface),
                    pressed_color: ThemedColor::from(OnSurface),
                    pressed_text_color: ThemedColor::from(Surface)
                ) on Tap {
                    model.next_world();
                }
            }
        }
    }
}
