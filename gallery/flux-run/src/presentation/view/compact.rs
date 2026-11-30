use super::controls::{Action, HudColors, action_button, status_text, touch_control};
use crate::{
    app::{Control, FluxRun},
    gameplay::Session,
    world::CORES,
};
use alloc::format;
use mirui::{
    prelude::*,
    ui::theme::ColorToken::{OnSurface, Surface, SurfaceVariant},
    ui::widgets::{ParagraphStyle, Text, TextAlign, TextOverflow},
};
use mirui_sprite_stack::{Resolution, StackViewport, ViewportContent};

fn label_style() -> ParagraphStyle {
    ParagraphStyle {
        align: TextAlign::Start,
        overflow: TextOverflow::Ellipsis,
        ..ParagraphStyle::label()
    }
}

#[mirui::compose]
fn compact_header(model: model!(FluxRun)) -> Entity {
    use Action::{Camera, Pause};
    let label = label_style();
    ui! {
        Row (
            frame: (Dimension::FULL, 22),
            shrink: 0,
            padding: Padding::all(2),
            gap: 2,
            bg_color: SurfaceVariant,
            align: AlignItems::Center
        ) {
            Text (
                text: "FLUX",
                font_size: 8,
                height: 12,
                min_width: 0,
                grow: 1,
                text_color: OnSurface,
                paragraph: label.clone()
            )
            Text (
                text: ${
                    let hud = model.hud();
                    format!("{:02} {}/{}", hud.level, hud.cores, CORES)
                },
                font_size: 8,
                height: 12,
                shrink: 0,
                text_color: OnSurface,
                paragraph: label
            )
            View (frame: 18, shrink: 0) {
                action_button (model.clone(), Camera, 18, true)
            }
            View (frame: 18, shrink: 0) {
                if ${ model.hud().session == Session::Running } {
                    action_button (model.clone(), Pause, 18, true)
                }
            }
        }
    }
}

#[mirui::compose]
fn compact_footer(model: model!(FluxRun)) -> Entity {
    use Action::{Autopilot, End, Play, Resume, Retry, Title, TogglePilot};
    use Control::{Down, Left, Magnet, Right, Up};
    let label = label_style();
    ui! {
        Column (
            frame: (Dimension::FULL, 38),
            shrink: 0,
            bg_color: Surface,
            padding: Padding::all(2),
            gap: 2
        ) {
            Row (height: 12, gap: 2, align: AlignItems::Center) {
                Text (
                    text: ${ status_text(model.hud(), true) },
                    font_size: 8,
                    height: 12,
                    text_color: OnSurface,
                    min_width: 0,
                    grow: 1,
                    paragraph: label.clone()
                )
                Text (
                    text: ${
                        let hud = model.hud();
                        match hud.session {
                            Session::Running => format!("{}HP", hud.life),
                            Session::Departed | Session::Results => format!("{}P", hud.score),
                            _ => alloc::string::String::new(),
                        }
                    },
                    font_size: 8,
                    height: 12,
                    text_color: OnSurface,
                    paragraph: label
                )
            }
            Row (height: 20, gap: 2) {
                if ${ model.hud().session == Session::Title } {
                    action_button (model.clone(), Play, 20, true)
                    action_button (model.clone(), Autopilot, 20, true)
                }
                if ${ model.hud().session == Session::Running } {
                    touch_control (model.clone(), Left, "<", 20)
                    touch_control (model.clone(), Up, "^", 20)
                    touch_control (model.clone(), Down, "v", 20)
                    touch_control (model.clone(), Right, ">", 20)
                    touch_control (model.clone(), Magnet, "MAG", 20)
                }
                if ${ model.hud().session == Session::Paused } {
                    action_button (model.clone(), Resume, 20, true)
                    action_button (model.clone(), TogglePilot, 20, true)
                    action_button (model.clone(), Retry, 20, true)
                    action_button (model.clone(), End, 20, true)
                }
                if ${ model.hud().session == Session::Results } {
                    action_button (model.clone(), Title, 20, true)
                }
            }
        }
    }
}

#[mirui::compose]
pub(super) fn compact_shell(
    model: model!(FluxRun),
    resolution: Resolution,
    exhibition_resolution: Resolution,
    content: ViewportContent,
) -> Entity {
    ui! {
        Column (
            grow: 1,
            bg_color: Surface,
            clip_children: true,
            min_height: 0,
            align: AlignItems::Center
        ) {
            if ${ !model.exhibition() } {
                compact_header (model.clone())
            }
            StackViewport (
                stage: model.stage(),
                camera: ${
                    let scale = if model.exhibition() {
                        Fixed::from_ratio(3, 5)
                    } else {
                        Fixed::from_ratio(3, 4)
                    };
                    model.camera_frame().camera(scale, true, model.passage())
                },
                resolution: ${ if model.exhibition() { exhibition_resolution } else { resolution } },
                grow: 0,
                width: Dimension::FULL,
                height: ${ if model.exhibition() { Dimension::FULL } else { Dimension::px(68) } },
                min_height: 0,
                bg_color: Surface,
                clip_children: true
            ) [
                content,
            ] {
                if ${ model.exhibition() } {
                    Text (
                        position: Position::Absolute,
                        left: 4,
                        top: 4,
                        frame: (44, 12),
                        font_size: 8,
                        padding: Padding::all(1),
                        text_color: HudColors::INK,
                        bg_color: ${ HudColors::for_tone(model.tone()).panel },
                        text: ${
                            let hud = model.hud();
                            format!("{:02} {}/{}", hud.level, hud.cores, CORES)
                        },
                        paragraph: ParagraphStyle::label()
                    )
                }
                if ${ model.passage().is_some() } {
                    View (
                        style: StylePreset::OVERLAY,
                        bg_color: ${ model.tone().passage_cover(model.passage().map_or(0, |passage| passage.cover)) }
                    )
                }
            }
            if ${ !model.exhibition() } {
                compact_footer (model.clone())
            }
        }
    }
}
