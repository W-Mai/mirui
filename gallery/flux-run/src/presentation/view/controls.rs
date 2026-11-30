use crate::{
    app::{Control, FluxRun, Hud},
    gameplay::{Mode, Session},
    presentation::{SceneTone, camera::Viewpoint},
};
use mirui::{
    prelude::*,
    ui::theme::ColorToken::{OnSurface, Surface, SurfaceVariant},
    ui::widgets::{Button, ButtonSize},
};

#[derive(Clone, Copy)]
pub(super) enum Action {
    Play,
    Autopilot,
    Pause,
    Camera,
    Resume,
    TogglePilot,
    Retry,
    End,
    Title,
}

impl Action {
    fn label(self, mode: Mode, compact: bool) -> &'static str {
        match self {
            Self::Play => "PLAY",
            Self::Autopilot => "AUTO",
            Self::Pause => "II",
            Self::Camera if compact => "V",
            Self::Camera => "VIEW",
            Self::Resume => "RESUME",
            Self::TogglePilot if mode == Mode::Manual => "AUTO",
            Self::TogglePilot if compact => "HAND",
            Self::TogglePilot => "MANUAL",
            Self::Retry if compact => "NEW",
            Self::Retry => "RETRY",
            Self::End => "END",
            Self::Title => "TITLE",
        }
    }
}

/// Cohesive translucent HUD colors harmonized with the Day / Night harbor scene.
#[derive(Clone, Copy)]
pub(super) struct HudColors {
    pub panel: Color,
    pub card: Color,
    pub button: Color,
    pub accent: Color,
    pub accent_ink: Color,
}

impl HudColors {
    pub(super) const INK: Color = Color::rgb(242, 248, 255);
    pub(super) const MUTED: Color = Color::rgb(164, 194, 220);
    pub(super) const GOLD: Color = Color::rgb(255, 208, 66);
    pub(super) const CYAN: Color = Color::rgb(68, 242, 236);
    pub(super) const DANGER: Color = Color::rgb(252, 82, 98);
    pub(super) const BORDER: Color = Color::rgba(156, 206, 242, 78);

    pub(super) const fn for_tone(tone: SceneTone) -> Self {
        match tone {
            SceneTone::Day => Self {
                panel: Color::rgba(14, 28, 46, 206),
                card: Color::rgba(16, 32, 52, 228),
                button: Color::rgba(36, 58, 84, 224),
                accent: Color::rgb(244, 102, 56),
                accent_ink: Color::rgb(255, 252, 246),
            },
            SceneTone::Night => Self {
                panel: Color::rgba(8, 15, 28, 214),
                card: Color::rgba(10, 18, 34, 234),
                button: Color::rgba(26, 40, 66, 228),
                accent: Color::rgb(56, 240, 232),
                accent_ink: Color::rgb(8, 18, 32),
            },
        }
    }
}

pub(super) fn status_text(hud: Hud, compact: bool) -> &'static str {
    if let Some(banner) = hud.banner
        && !compact
        && hud.session == Session::Running
    {
        return banner.label();
    }
    match hud.session {
        Session::Title if compact => "SALVAGE",
        Session::Title => "MAGNETIC SALVAGE",
        Session::Paused => "PAUSED",
        Session::Departed if compact => "WARP",
        Session::Departed => "WARP TRANSIT",
        Session::Results if compact => "DONE",
        Session::Results => "RUN COMPLETE",
        Session::Running if hud.life == 0 => "RESPAWN",
        Session::Running if hud.ready => "WARP ARCH OPEN",
        Session::Running if hud.mode == Mode::Auto => "AUTOPILOT",
        Session::Running if hud.tether && compact => "THROW",
        Session::Running if hud.tether => "RELEASE TO SLINGSHOT",
        Session::Running if hud.target && compact => "LOCK",
        Session::Running if hud.target => "HOLD SPACE TO TOW",
        Session::Running if compact => hud.district.compact_label(),
        Session::Running => hud.name,
    }
}

#[mirui::compose]
pub(super) fn action_button(
    model: model!(FluxRun),
    input: Action,
    height: u16,
    compact: bool,
) -> Entity {
    let primary = matches!(input, Action::Play | Action::Resume);
    ui! {
        Button (
            text: ${
                let mode = if matches!(input, Action::TogglePilot) {
                    model.hud().mode
                } else {
                    Mode::Manual
                };
                input.label(mode, compact)
            },
            grow: 1.0,
            min_width: 0,
            height: height,
            size: ButtonSize::Custom,
            padding: Padding::all(if compact { 1 } else { 4 }),
            font_size: if compact { 8 } else { 13 },
            border_radius: if compact { 2 } else { 6 },
            normal_color: ${
                let c = HudColors::for_tone(model.tone());
                if compact {
                    ThemedColor::from(if primary { OnSurface } else { SurfaceVariant })
                } else if primary {
                    ThemedColor::from(c.accent)
                } else {
                    ThemedColor::from(c.button)
                }
            },
            text_color: ${
                let c = HudColors::for_tone(model.tone());
                if compact {
                    ThemedColor::from(if primary { Surface } else { OnSurface })
                } else if primary {
                    ThemedColor::from(c.accent_ink)
                } else {
                    ThemedColor::from(HudColors::INK)
                }
            },
            pressed_color: if compact {
                ThemedColor::from(OnSurface)
            } else {
                ThemedColor::from(HudColors::GOLD)
            },
            pressed_text_color: if compact {
                ThemedColor::from(Surface)
            } else {
                ThemedColor::from(Color::rgb(14, 22, 36))
            }
        ) on Tap {
            match input {
                Action::Play => model.start(Mode::Manual),
                Action::Autopilot => model.start(Mode::Auto),
                Action::Pause | Action::Resume => model.menu(),
                Action::Camera if compact => model.cycle_compact_camera(),
                Action::Camera => model.toggle_camera_menu(),
                Action::TogglePilot => model.set_pilot(model.hud().mode != Mode::Auto),
                Action::Retry => model.retry(),
                Action::End => model.finish(),
                Action::Title => model.title(),
            }
        }
    }
}

#[mirui::compose]
pub(super) fn touch_control(
    model: model!(FluxRun),
    input: Control,
    label: &'static str,
    height: u16,
) -> Entity {
    let compact = height <= 20;
    let magnet = matches!(input, Control::Magnet);
    let boost = matches!(input, Control::Boost);
    ui! {
        Button (
            text: label,
            grow: 1.0,
            height: height,
            min_width: if compact && magnet { 28 } else { 0 },
            size: ButtonSize::Custom,
            padding: Padding::all(if compact { 1 } else { 2 }),
            font_size: if compact { 8 } else { 13 },
            border_radius: if compact { 2 } else { 6 },
            normal_color: ${
                let c = HudColors::for_tone(model.tone());
                if compact {
                    ThemedColor::from(if magnet { OnSurface } else { SurfaceVariant })
                } else if magnet {
                    ThemedColor::from(c.accent)
                } else if boost {
                    ThemedColor::from(Color::rgba(36, 118, 152, 224))
                } else {
                    ThemedColor::from(c.button)
                }
            },
            text_color: ${
                let c = HudColors::for_tone(model.tone());
                if compact {
                    ThemedColor::from(if magnet { Surface } else { OnSurface })
                } else if magnet {
                    ThemedColor::from(c.accent_ink)
                } else {
                    ThemedColor::from(HudColors::INK)
                }
            },
            pressed_color: if compact {
                ThemedColor::from(OnSurface)
            } else {
                ThemedColor::from(HudColors::GOLD)
            },
            pressed_text_color: if compact {
                ThemedColor::from(Surface)
            } else {
                ThemedColor::from(Color::rgb(14, 22, 36))
            }
        ) on Pressed { model.button(input, true); } on Released { model.button(input, false); } on PressCancelled { model.cancel_touch(input); }
    }
}

#[mirui::compose]
pub(super) fn core_pip(model: model!(FluxRun), index: u8) -> Entity {
    ui! {
        View (
            width: 10,
            height: 10,
            border_radius: 5,
            bg_color: ${
                let hud = model.hud();
                if hud.cores > index {
                    if hud.ready { HudColors::GOLD } else { HudColors::CYAN }
                } else {
                    Color::rgba(148, 176, 204, 72)
                }
            }
        )
    }
}

#[mirui::compose]
pub(super) fn life_pip(model: model!(FluxRun), index: u8) -> Entity {
    ui! {
        View (
            width: 12,
            height: 6,
            border_radius: 2,
            bg_color: ${
                if model.hud().life > index {
                    HudColors::DANGER
                } else {
                    Color::rgba(148, 176, 204, 52)
                }
            }
        )
    }
}

#[mirui::compose]
pub(super) fn boost_gauge(model: model!(FluxRun)) -> Entity {
    ui! {
        View (
            width: 52,
            height: 10,
            shrink: 0.0,
            bg_color: Color::rgba(148, 176, 204, 48),
            border_radius: 5,
            clip_children: true
        ) {
            View (
                width: ${ Dimension::px(i32::from(model.hud().boost) * 52 / 100) },
                height: 10,
                border_radius: 5,
                bg_color: ${ if model.hud().boost >= 45 { HudColors::CYAN } else { HudColors::GOLD } }
            )
        }
    }
}

#[mirui::compose]
fn camera_option(model: model!(FluxRun), viewpoint: Viewpoint, height: u16) -> Entity {
    ui! {
        Button (
            text: viewpoint.label(),
            grow: 1.0,
            min_width: 0,
            height: height,
            size: ButtonSize::Custom,
            font_size: 11,
            padding: Padding::all(0),
            border_radius: 4,
            normal_color: ${
                let c = HudColors::for_tone(model.tone());
                if model.viewpoint() == viewpoint { c.accent } else { c.button }
            },
            text_color: ${
                let c = HudColors::for_tone(model.tone());
                if model.viewpoint() == viewpoint { c.accent_ink } else { HudColors::INK }
            },
            pressed_color: HudColors::GOLD,
            pressed_text_color: Color::rgb(14, 22, 36)
        ) on Tap { model.select_camera(viewpoint); }
    }
}

#[mirui::compose]
fn camera_row(model: model!(FluxRun), row: [Viewpoint; 3], height: u16) -> Entity {
    ui! {
        Row (height: height, gap: 4) {
            camera_option (model.clone(), row[0], height)
            camera_option (model.clone(), row[1], height)
            camera_option (model.clone(), row[2], height)
        }
    }
}

#[mirui::compose]
pub(super) fn camera_menu(model: model!(FluxRun)) -> Entity {
    let height = 24;
    let [north, middle, south] = Viewpoint::COMPASS;
    let follow = Viewpoint::Follow;
    ui! {
        Row (
            position: Position::Absolute,
            top: 50,
            left: 0,
            width: Dimension::percent(100),
            height: 132,
            justify: JustifyContent::FlexEnd,
            padding: Padding { right: Dimension::px(12), ..Padding::all(0) }
        ) {
            Column (
                width: 168,
                height: 122,
                padding: Padding::all(6),
                gap: 4,
                bg_color: ${ HudColors::for_tone(model.tone()).card },
                border_radius: 8,
                border_width: 1,
                border_color: HudColors::BORDER
            ) {
                camera_row (model.clone(), north, height)
                camera_row (model.clone(), middle, height)
                camera_row (model.clone(), south, height)
                Row (height: height) {
                    camera_option (model.clone(), follow, height)
                }
            }
        }
    }
}
