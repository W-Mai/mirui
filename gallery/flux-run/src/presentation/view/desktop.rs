use super::controls::{
    Action, HudColors, action_button, boost_gauge, camera_menu, core_pip, life_pip, status_text,
    touch_control,
};
use crate::{
    app::{Control, FluxRun},
    gameplay::Session,
};
use alloc::format;
use mirui::{
    prelude::*,
    ui::theme::ColorToken::Surface,
    ui::widgets::{ParagraphStyle, Text, TextAlign, TextOverflow},
};
use mirui_sprite_stack::{Resolution, StackViewport, ViewportContent};

fn label_style(align: TextAlign) -> ParagraphStyle {
    ParagraphStyle {
        align,
        overflow: TextOverflow::Ellipsis,
        ..ParagraphStyle::label()
    }
}

#[mirui::compose]
fn top_telemetry(model: model!(FluxRun)) -> Entity {
    use Action::{Camera, Pause};
    let start = label_style(TextAlign::Start);
    ui! {
        Row (
            width: Dimension::percent(100),
            height: 36,
            padding: Padding {
                left: Dimension::px(12),
                right: Dimension::px(8),
                top: Dimension::px(4),
                bottom: Dimension::px(4),
            },
            gap: 10,
            bg_color: ${ HudColors::for_tone(model.tone()).panel },
            border_radius: 10,
            border_width: 1,
            border_color: HudColors::BORDER,
            align: AlignItems::Center
        ) {
            Text (
                text: ${
                    let hud = model.hud();
                    format!("{:02} {}", hud.level, hud.name)
                },
                font_size: 13,
                height: 18,
                min_width: 0,
                grow: 1.0,
                text_color: HudColors::INK,
                paragraph: start.clone()
            )
            Row (width: 66, height: 14, gap: 4, shrink: 0.0, align: AlignItems::Center) {
                core_pip (model.clone(), 0)
                core_pip (model.clone(), 1)
                core_pip (model.clone(), 2)
                core_pip (model.clone(), 3)
                core_pip (model.clone(), 4)
            }
            Row (width: 44, height: 14, gap: 4, shrink: 0.0, align: AlignItems::Center) {
                life_pip (model.clone(), 0)
                life_pip (model.clone(), 1)
                life_pip (model.clone(), 2)
            }
            Text (
                text: ${
                    let hud = model.hud();
                    if hud.combo >= 2 {
                        format!("{:06} x{}", hud.score, hud.combo)
                    } else {
                        format!("{:06}", hud.score)
                    }
                },
                font_size: 13,
                height: 18,
                shrink: 0.0,
                text_color: HudColors::GOLD,
                paragraph: start
            )
            View (width: 56, height: 26, shrink: 0.0) {
                action_button (model.clone(), Camera, 26, false)
            }
            View (width: 34, height: 26, shrink: 0.0) {
                if ${ model.hud().session == Session::Running } {
                    action_button (model.clone(), Pause, 26, false)
                }
            }
        }
    }
}

#[mirui::compose]
fn trick_banner(model: model!(FluxRun)) -> Entity {
    ui! {
        View (
            height: 24,
            padding: Padding {
                left: Dimension::px(12),
                right: Dimension::px(12),
                top: Dimension::px(3),
                bottom: Dimension::px(3),
            },
            bg_color: ${ HudColors::for_tone(model.tone()).card },
            border_radius: 12,
            border_width: 1,
            border_color: HudColors::GOLD
        ) {
            Text (
                text: ${ status_text(model.hud(), false) },
                font_size: 12,
                height: 16,
                text_color: HudColors::GOLD,
                paragraph: label_style(TextAlign::Center)
            )
        }
    }
}

#[mirui::compose]
fn session_card(model: model!(FluxRun)) -> Entity {
    use Action::{Autopilot, End, Play, Resume, Retry, Title, TogglePilot};
    let start = label_style(TextAlign::Start);
    ui! {
        Column (
            width: 440,
            max_width: Dimension::percent(100),
            height: 126,
            padding: Padding::all(12),
            gap: 8,
            bg_color: ${ HudColors::for_tone(model.tone()).card },
            border_radius: 12,
            border_width: 1,
            border_color: HudColors::BORDER
        ) {
            Row (height: 24, gap: 8, align: AlignItems::Center) {
                Text (
                    text: ${
                        match model.hud().session {
                            Session::Title => "FLUX RUN",
                            Session::Paused => "PAUSED",
                            Session::Results => "RUN COMPLETE",
                            _ => "",
                        }
                    },
                    font_size: 18,
                    height: 22,
                    grow: 1.0,
                    min_width: 0,
                    text_color: HudColors::INK,
                    paragraph: start.clone()
                )
                Text (
                    text: ${
                        let hud = model.hud();
                        if hud.session == Session::Title {
                            alloc::string::String::from("HARBOR SALVAGE")
                        } else {
                            format!("BEST {:06}", hud.best)
                        }
                    },
                    font_size: 12,
                    height: 16,
                    shrink: 0.0,
                    text_color: HudColors::CYAN,
                    paragraph: start
                )
            }
            Row (height: 36, gap: 8) {
                if ${ model.hud().session == Session::Title } {
                    action_button (model.clone(), Play, 36, false)
                    action_button (model.clone(), Autopilot, 36, false)
                }
                if ${ model.hud().session == Session::Paused } {
                    action_button (model.clone(), Resume, 36, false)
                    action_button (model.clone(), TogglePilot, 36, false)
                    action_button (model.clone(), Retry, 36, false)
                    action_button (model.clone(), End, 36, false)
                }
                if ${ model.hud().session == Session::Results } {
                    action_button (model.clone(), Play, 36, false)
                    action_button (model.clone(), Title, 36, false)
                }
            }
            Text (
                text: ${
                    let hud = model.hud();
                    if hud.session == Session::Title {
                        alloc::string::String::from("WASD  SPACE:TOW  SHIFT:JET  V:CAM")
                    } else {
                        format!(
                            "{:06} PTS  {}S  {} REV  LV {:02}",
                            hud.score, hud.seconds, hud.revivals, hud.level
                        )
                    }
                },
                width: Dimension::percent(100),
                height: 16,
                font_size: 11,
                text_color: HudColors::MUTED,
                paragraph: label_style(TextAlign::Center)
            )
        }
    }
}

#[mirui::compose]
fn running_dock(model: model!(FluxRun)) -> Entity {
    use Control::{Boost, Down, Left, Magnet, Right, Up};
    ui! {
        Row (
            width: Dimension::percent(100),
            max_width: 520,
            height: 40,
            padding: Padding {
                left: Dimension::px(8),
                right: Dimension::px(8),
                top: Dimension::px(5),
                bottom: Dimension::px(5),
            },
            gap: 6,
            bg_color: ${ HudColors::for_tone(model.tone()).panel },
            border_radius: 10,
            border_width: 1,
            border_color: HudColors::BORDER,
            align: AlignItems::Center
        ) {
            touch_control (model.clone(), Left, "<", 28)
            touch_control (model.clone(), Up, "^", 28)
            touch_control (model.clone(), Down, "v", 28)
            touch_control (model.clone(), Right, ">", 28)
            touch_control (model.clone(), Magnet, "MAG", 28)
            touch_control (model.clone(), Boost, "JET", 28)
            boost_gauge (model.clone())
        }
    }
}

#[mirui::compose]
pub(super) fn desktop_shell(
    model: model!(FluxRun),
    resolution: Resolution,
    content: ViewportContent,
) -> Entity {
    ui! {
        Column (
            grow: 1.0,
            bg_color: Surface,
            clip_children: true,
            min_height: 0
        ) {
            StackViewport (
                stage: model.stage(),
                camera: ${
                    model.camera_frame().camera(model.camera_scale(), false, model.passage())
                },
                resolution: resolution,
                grow: 1.0,
                width: Dimension::percent(100),
                min_height: 0,
                clip_children: true
            ) [
                content,
            ] {
                Column (
                    position: Position::Absolute,
                    left: 0,
                    top: 0,
                    width: Dimension::percent(100),
                    height: Dimension::percent(100),
                    padding: Padding::all(10),
                    justify: JustifyContent::SpaceBetween
                ) [
                    mirui::ui::IgnoreHitTest,
                ] {
                    Column (
                        width: Dimension::percent(100),
                        gap: 6,
                        shrink: 0.0,
                        align: AlignItems::Center
                    ) [
                        mirui::ui::IgnoreHitTest,
                    ] {
                        top_telemetry (model.clone())
                        if ${ model.hud().session == Session::Running && (model.hud().banner.is_some() || model.hud().ready) } {
                            trick_banner (model.clone())
                        }
                    }
                    Row (
                        width: Dimension::percent(100),
                        justify: JustifyContent::Center,
                        align: AlignItems::FlexEnd,
                        shrink: 0.0
                    ) [
                        mirui::ui::IgnoreHitTest,
                    ] {
                        if ${ matches!(model.hud().session, Session::Title | Session::Paused | Session::Results) } {
                            session_card (model.clone())
                        }
                        if ${ model.hud().session == Session::Running } {
                            running_dock (model.clone())
                        }
                    }
                }
                if ${ model.camera_menu() } {
                    camera_menu (model.clone())
                }
                if ${ model.passage().is_some() } {
                    View (
                        position: Position::Absolute,
                        left: 0,
                        top: 0,
                        width: Dimension::percent(100),
                        height: Dimension::percent(100),
                        bg_color: ${ model.tone().passage_cover(model.passage().map_or(0, |passage| passage.cover)) }
                    )
                }
            } on SizeChanged {
                let pixels = resolution
                    .fit([
                        event.new.width.ceil().to_int().clamp(1, i32::from(u16::MAX)) as u16,
                        event.new.height.ceil().to_int().clamp(1, i32::from(u16::MAX)) as u16,
                    ])
                    .pixels();
                model.fit_camera(pixels);
            }
        }
    }
}
