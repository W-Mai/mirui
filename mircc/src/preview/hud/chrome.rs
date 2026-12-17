//! Declarative Playground-Studio host UI decomposed into focused
//! `#[mirui::compose]` sub-views using `StylePreset`, `NoWrap` labels,
//! floating `[IgnoreHitTest]` overlays, and `SNAPPY` / `INTERACTIVE` springs.

use std::cell::RefCell;
use std::rc::Rc;

use mirui::anim::SNAPPY;
use mirui::ecs::Entity;
use mirui::prelude::*;
use mirui::types::{Color, Dimension, Fixed};
use mirui::ui::IgnoreHitTest;
use mirui::ui::layout::{AlignItems, FlexDirection, JustifyContent, Padding, Position};
use mirui::ui::theme::ColorToken;

use super::controls::{StudioBtn, StudioBtnTone};
use super::icons::*;
use super::stage::GuestStageView;
use super::state::{HudAction, PreviewHud, SharedHostState};
use super::style::*;

type HostRef = Rc<RefCell<SharedHostState>>;

fn push_action(state: &HostRef, action: HudAction) {
    state.borrow_mut().pending_actions.push(action);
}

#[mirui::compose]
fn compose_divider() -> Entity {
    ui! {
        View (width: 1, height: 13, bg_color: DIVIDER_COLOR, shrink: Fixed::ZERO)
    }
}

/// Floating top-left overlay for hover shortcut hints, flash toasts, and stub badges.
/// Uses `Position::Absolute` + `[IgnoreHitTest]` so it never shifts the bottom dock
/// or intercepts clicks on the Guest canvas.
#[mirui::compose]
fn compose_floating_pill(hud: model!(PreviewHud)) -> Entity {
    ui! {
        Row (
            position: Position::Absolute,
            left: 12,
            top: 12,
            width: Dimension::FULL,
            height: 28,
            align: AlignItems::Center
        ) [
            IgnoreHitTest,
        ] {
            Row (
                height: 24,
                padding: Padding::hv_px(9, 0),
                gap: 6,
                border_radius: 7,
                border_width: 1,
                shrink: Fixed::ZERO,
                border_color: ${
                    if !hud.flash_note().is_empty() {
                        Color::rgb(52, 124, 82)
                    } else if !hud.hover_label().is_empty() {
                        Color::rgb(64, 72, 94)
                    } else if !hud.stub_badge().is_empty() {
                        Color::rgb(120, 88, 34)
                    } else {
                        Color::rgba(0, 0, 0, 0)
                    }
                },
                bg_color: ${
                    if !hud.flash_note().is_empty() {
                        Color::rgb(18, 46, 31)
                    } else if !hud.hover_label().is_empty() {
                        Color::rgb(26, 30, 40)
                    } else if !hud.stub_badge().is_empty() {
                        Color::rgb(48, 35, 16)
                    } else {
                        Color::rgba(0, 0, 0, 0)
                    }
                },
                align: AlignItems::Center
            ) [
                IgnoreHitTest,
            ] {
                Text (
                    ${
                        if !hud.flash_note().is_empty() {
                            hud.flash_note().clone()
                        } else if !hud.hover_label().is_empty() {
                            hud.hover_label().clone()
                        } else {
                            hud.stub_badge().clone()
                        }
                    },
                    text_color: ${
                        if !hud.flash_note().is_empty() {
                            Color::rgb(138, 236, 170)
                        } else if !hud.hover_label().is_empty() {
                            Color::rgb(212, 218, 234)
                        } else {
                            AMBER_FG
                        }
                    },
                    font_size: 10,
                    paragraph: label()
                )
                Row (
                    height: 15,
                    padding: Padding::hv_px(5, 0),
                    border_radius: 4,
                    border_width: 1,
                    shrink: Fixed::ZERO,
                    border_color: ${
                        if hud.flash_note().is_empty() && !hud.hover_key().is_empty() {
                            Color::rgb(68, 76, 98)
                        } else {
                            Color::rgba(0, 0, 0, 0)
                        }
                    },
                    bg_color: ${
                        if hud.flash_note().is_empty() && !hud.hover_key().is_empty() {
                            Color::rgb(35, 40, 52)
                        } else {
                            Color::rgba(0, 0, 0, 0)
                        }
                    },
                    align: AlignItems::Center
                ) [
                    IgnoreHitTest,
                ] {
                    Text (
                        ${ if hud.flash_note().is_empty() { hud.hover_key().clone() } else { String::new() } },
                        text_color: Color::rgb(224, 230, 246),
                        font_size: 9,
                        paragraph: label()
                    )
                }
            }
        }
    }
}

#[mirui::compose]
fn compose_diag_banner(hud: model!(PreviewHud), state: HostRef) -> Entity {
    ui! {
        Column (width: Dimension::FULL, align: AlignItems::Stretch) {
            Row (width: Dimension::FULL, height: 1, bg_color: Color::rgb(148, 48, 58))
            Row (
                width: Dimension::FULL,
                height: DIAG_BAR_HEIGHT - 1,
                padding: Padding::hv_px(12, 0),
                gap: 8,
                bg_color: Color::rgb(48, 18, 24),
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                Row (gap: 7, align: AlignItems::Center) {
                    Icon (
                        path: ICON_ALERT,
                        color: Color::rgb(248, 114, 122),
                        size: Dimension::px(12)
                    )
                    Text (
                        ${ hud.diag_summary().clone() },
                        text_color: Color::rgb(255, 224, 226),
                        font_size: 11,
                        paragraph: label()
                    )
                }
                StudioBtn (
                    tone: StudioBtnTone::Danger,
                    hint_label: "Diagnostics",
                    hint_key: "",
                    padding: Padding::hv_px(9, 3),
                    border_radius: 5,
                    direction: FlexDirection::Row,
                    align: AlignItems::Center,
                    shrink: Fixed::ZERO
                ) {
                    Text (
                        ${ if hud.diag_expanded() { "Hide" } else { "Details" } },
                        text_color: Color::rgb(255, 218, 222),
                        font_size: 10,
                        paragraph: label()
                    )
                } on Tap { push_action(&state, HudAction::ToggleDiagDetails); }
            }
            if ${ hud.diag_expanded() } {
                Column (
                    width: Dimension::FULL,
                    height: DIAG_DRAWER_EXTRA,
                    padding: Padding::hv_px(14, 8),
                    bg_color: Color::rgb(30, 12, 16),
                    align: AlignItems::Stretch
                ) {
                    Text (
                        ${ hud.diag_details().clone() },
                        text_color: Color::rgb(248, 198, 202),
                        font_size: 11
                    )
                }
            }
        }
    }
}

#[mirui::compose]
fn compose_shortcuts_card() -> Entity {
    ui! {
        Column (width: Dimension::FULL, align: AlignItems::Stretch) {
            Row (width: Dimension::FULL, height: 1, bg_color: Color::rgb(46, 52, 68))
            Row (
                width: Dimension::FULL,
                height: HELP_CARD_HEIGHT - 1,
                padding: Padding::hv_px(14, 10),
                gap: 20,
                bg_color: Color::rgb(17, 19, 25),
                align: AlignItems::FlexStart,
                justify: JustifyContent::SpaceBetween
            ) {
                Column (gap: 5, align: AlignItems::FlexStart) {
                    Text (
                        "VIEWPORT & SCALE",
                        text_color: Color::rgb(122, 134, 166),
                        font_size: 9,
                        paragraph: label()
                    )
                    Text (
                        "L  Lock / Free   ·   O  Rotate W↔H",
                        text_color: TEXT_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                    Text (
                        "+ / -  Zoom 1×–6×   ·   G  Pixel Grid",
                        text_color: TEXT_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                    Text (
                        "F  RGBA8888 ↔ RGB565 Quantize",
                        text_color: TEXT_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                }
                Column (gap: 5, align: AlignItems::FlexStart) {
                    Text (
                        "PLAYBACK & LIVE",
                        text_color: Color::rgb(122, 134, 166),
                        font_size: 9,
                        paragraph: label()
                    )
                    Text (
                        "Space  Play / Pause   ·   .  Step +16ms",
                        text_color: TEXT_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                    Text (
                        "R  Force Reload   ·   [ / ]  Variants",
                        text_color: TEXT_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                    Text (
                        "T  Dark / Light   ·   M  Audio Mute",
                        text_color: TEXT_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                }
                Column (gap: 5, align: AlignItems::FlexStart) {
                    Text (
                        "STUDIO TOOLS",
                        text_color: Color::rgb(122, 134, 166),
                        font_size: 9,
                        paragraph: label()
                    )
                    Text (
                        "I  Inspector & Presets   ·   ?  Keys",
                        text_color: TEXT_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                    Text (
                        "F2  Bundle Assets   ·   Tab  Toggle HUD",
                        text_color: TEXT_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                    Text (
                        "Cmd/Ctrl+S  Save PNG Snapshot",
                        text_color: TEXT_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                }
            }
        }
    }
}

#[mirui::compose]
fn compose_preset_btn(
    hud: model!(PreviewHud),
    state: HostRef,
    w: u16,
    h: u16,
    size_tag: &'static str,
    hint: &'static str,
) -> Entity {
    ui! {
        StudioBtn (
            style: COMPACT_BTN_STYLE,
            tone: ${
                if hud.size_label() == size_tag {
                    StudioBtnTone::IndigoActive
                } else {
                    StudioBtnTone::Ghost
                }
            },
            hint_label: hint,
            hint_key: size_tag
        ) {
            Text (
                size_tag,
                text_color: Color::rgb(184, 192, 212),
                font_size: 9,
                paragraph: label()
            )
        } on Tap { push_action(&state, HudAction::ApplyPreset(w, h)); }
    }
}

#[mirui::compose]
fn compose_inspector_strip(hud: model!(PreviewHud), state: HostRef) -> Entity {
    let act_rot = Rc::clone(&state);
    let act_grid = Rc::clone(&state);
    let act_help = Rc::clone(&state);
    ui! {
        Column (width: Dimension::FULL, align: AlignItems::Stretch) {
            Row (width: Dimension::FULL, height: 1, bg_color: DIVIDER_COLOR)
            Row (
                width: Dimension::FULL,
                height: INSPECTOR_HEIGHT - 1,
                padding: Padding::hv_px(10, 0),
                gap: 8,
                bg_color: INSPECTOR_BG,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                Row (gap: 6, align: AlignItems::Center, shrink: Fixed::ZERO) {
                    Row (style: TELEMETRY_CHIP) {
                        Text ("FRAME", text_color: TEXT_DIM, font_size: 9, paragraph: label())
                        Text (
                            ${ hud.render_time_label().clone() },
                            text_color: Color::rgb(122, 222, 162),
                            font_size: 10,
                            paragraph: label()
                        )
                    }
                    Row (style: TELEMETRY_CHIP) {
                        Text ("RAM", text_color: TEXT_DIM, font_size: 9, paragraph: label())
                        Text (
                            ${ hud.fb_ram_label().clone() },
                            text_color: Color::rgb(158, 198, 255),
                            font_size: 10,
                            paragraph: label()
                        )
                    }
                    Row (style: TELEMETRY_CHIP, gap: 5) {
                        View (
                            width: 10,
                            height: 10,
                            border_radius: 2,
                            border: (Color::rgb(64, 70, 88), 1),
                            shrink: Fixed::ZERO,
                            bg_color: ${
                                if hud.eyedropper_active() {
                                    Color::rgb(hud.eyedropper_r(), hud.eyedropper_g(), hud.eyedropper_b())
                                } else {
                                    Color::rgb(28, 31, 40)
                                }
                            }
                        )
                        Text (
                            ${ hud.eyedropper_label().clone() },
                            text_color: ${ if hud.eyedropper_active() { Color::rgb(218, 224, 240) } else { TEXT_DIM } },
                            font_size: 10,
                            paragraph: label()
                        )
                    }
                }
                Row (gap: 5, align: AlignItems::Center, shrink: Fixed::ZERO) {
                    Row (style: INSPECTOR_WELL) {
                        compose_preset_btn (
                            hud.clone(),
                            Rc::clone(&state),
                            160,
                            80,
                            "160×80",
                            "Compact"
                        )
                        compose_preset_btn (
                            hud.clone(),
                            Rc::clone(&state),
                            240,
                            240,
                            "240×240",
                            "Square"
                        )
                        compose_preset_btn (
                            hud.clone(),
                            Rc::clone(&state),
                            320,
                            240,
                            "320×240",
                            "QVGA"
                        )
                        compose_preset_btn (
                            hud.clone(),
                            Rc::clone(&state),
                            480,
                            320,
                            "480×320",
                            "HVGA"
                        )
                    }
                    Row (style: INSPECTOR_WELL, gap: 2) {
                        StudioBtn (
                            style: COMPACT_BTN_STYLE,
                            padding: Padding::hv_px(5, 3),
                            tone: StudioBtnTone::Ghost,
                            hint_label: "Rotate W↔H",
                            hint_key: "O"
                        ) {
                            Icon (path: ICON_ROTATE, color: ICON_MUTED, size: Dimension::px(11))
                        } on Tap { push_action(&act_rot, HudAction::RotateOrientation); }
                        StudioBtn (
                            style: COMPACT_BTN_STYLE,
                            padding: Padding::hv_px(5, 3),
                            tone: ${ if hud.pixel_grid() { StudioBtnTone::CyanActive } else { StudioBtnTone::Ghost } },
                            hint_label: "Pixel Grid",
                            hint_key: "G"
                        ) {
                            Icon (
                                path: ICON_GRID,
                                color: ${ if hud.pixel_grid() { CYAN_FG } else { ICON_MUTED } },
                                size: Dimension::px(11)
                            )
                        } on Tap { push_action(&act_grid, HudAction::TogglePixelGrid); }
                        StudioBtn (
                            style: COMPACT_BTN_STYLE,
                            padding: Padding::hv_px(6, 2),
                            tone: ${ if hud.help_open() { StudioBtnTone::IndigoActive } else { StudioBtnTone::Ghost } },
                            hint_label: "Shortcuts",
                            hint_key: "?"
                        ) {
                            Text (
                                "?",
                                text_color: ${ if hud.help_open() { Color::rgb(198, 208, 255) } else { ICON_MUTED } },
                                font_size: 10,
                                paragraph: label()
                            )
                        } on Tap { push_action(&act_help, HudAction::ToggleHelp); }
                    }
                }
            }
        }
    }
}

#[mirui::compose]
fn compose_left_cluster(hud: model!(PreviewHud), state: HostRef) -> Entity {
    let act_prev = Rc::clone(&state);
    let act_next = Rc::clone(&state);
    ui! {
        Row (gap: 6, align: AlignItems::Center, shrink: Fixed::ZERO) {
            Row (
                width: 14,
                height: 14,
                border_radius: 7,
                align: AlignItems::Center,
                justify: JustifyContent::Center,
                shrink: Fixed::ZERO,
                bg_color: ${
                    if !hud.diag_summary().is_empty() {
                        Color::rgb(64, 24, 30)
                    } else if hud.paused() {
                        Color::rgb(62, 48, 20)
                    } else {
                        Color::rgb(20, 56, 36)
                    }
                }
            ) {
                View (
                    width: 6,
                    height: 6,
                    border_radius: 3,
                    shrink: Fixed::ZERO,
                    bg_color: ${
                        if !hud.diag_summary().is_empty() {
                            Color::rgb(244, 92, 100)
                        } else if hud.paused() {
                            Color::rgb(244, 186, 76)
                        } else {
                            Color::rgb(72, 214, 124)
                        }
                    }
                )
            }
            if ${ hud.has_multiple_entries() } {
                Row (style: WELL) {
                    StudioBtn (
                        style: ICON_BTN_STYLE,
                        padding: Padding::hv_px(3, 4),
                        tone: StudioBtnTone::Ghost,
                        hint_label: "Prev Variant",
                        hint_key: "["
                    ) {
                        Icon (path: ICON_CHEVRON_LEFT, color: ICON_MUTED, size: Dimension::px(10))
                    } on Tap { push_action(&act_prev, HudAction::PrevEntry); }
                    Row (
                        padding: Padding::hv_px(3, 0),
                        gap: 4,
                        align: AlignItems::Center,
                        shrink: Fixed::ZERO
                    ) {
                        Text (
                            ${ hud.entry_label().clone() },
                            text_color: ColorToken::OnSurface,
                            font_size: 11,
                            paragraph: label()
                        )
                        Row (
                            padding: Padding::hv_px(4, 1),
                            border_radius: 4,
                            bg_color: Color::rgb(28, 31, 40),
                            align: AlignItems::Center,
                            shrink: Fixed::ZERO
                        ) {
                            Text (
                                ${ hud.entry_index_badge().clone() },
                                text_color: ColorToken::OnSurfaceVariant,
                                font_size: 9,
                                paragraph: label()
                            )
                        }
                    }
                    StudioBtn (
                        style: ICON_BTN_STYLE,
                        padding: Padding::hv_px(3, 4),
                        tone: StudioBtnTone::Ghost,
                        hint_label: "Next Variant",
                        hint_key: "]"
                    ) {
                        Icon (
                            path: ICON_CHEVRON_RIGHT,
                            color: ICON_MUTED,
                            size: Dimension::px(10)
                        )
                    } on Tap { push_action(&act_next, HudAction::NextEntry); }
                }
            } else {
                Row (
                    padding: Padding::hv_px(8, 4),
                    border_radius: 7,
                    border: (CHIP_BORDER, 1),
                    bg_color: INSPECTOR_BG,
                    align: AlignItems::Center,
                    shrink: Fixed::ZERO
                ) {
                    Text (
                        ${ hud.entry_label().clone() },
                        text_color: ColorToken::OnSurface,
                        font_size: 11,
                        paragraph: label()
                    )
                }
            }
        }
    }
}

#[mirui::compose]
fn compose_viewport_capsule(hud: model!(PreviewHud), state: HostRef) -> Entity {
    let act_lock = Rc::clone(&state);
    let act_zout = Rc::clone(&state);
    let act_zin = Rc::clone(&state);
    let act_fmt = Rc::clone(&state);
    ui! {
        Row (style: WELL) {
            StudioBtn (
                style: ICON_BTN_STYLE,
                padding: Padding::hv_px(6, 4),
                gap: 4,
                tone: ${ if hud.locked() { StudioBtnTone::IndigoActive } else { StudioBtnTone::Ghost } },
                hint_label: "Lock / Free Size",
                hint_key: "L"
            ) {
                Icon (
                    path: ${ if hud.locked() { ICON_LOCK } else { ICON_UNLOCK } },
                    color: ${ if hud.locked() { Color::rgb(164, 178, 255) } else { ICON_SUBTLE } },
                    size: Dimension::px(11)
                )
                Text (
                    ${ hud.size_label().clone() },
                    text_color: ${ if hud.locked() { Color::rgb(206, 214, 255) } else { Color::rgb(190, 196, 210) } },
                    font_size: 10,
                    paragraph: label()
                )
            } on Tap { push_action(&act_lock, HudAction::ToggleLock); }
            if ${ hud.locked() } {
                compose_divider ()
                StudioBtn (
                    style: ICON_BTN_STYLE,
                    padding: Padding::hv_px(3, 4),
                    tone: StudioBtnTone::Ghost,
                    hint_label: "Zoom Out",
                    hint_key: "-"
                ) {
                    Icon (path: ICON_MINUS, color: ICON_SUBTLE, size: Dimension::px(10))
                } on Tap { push_action(&act_zout, HudAction::ZoomOut); }
                Text (
                    ${ hud.scale_label().clone() },
                    text_color: Color::rgb(212, 218, 232),
                    font_size: 10,
                    paragraph: label()
                )
                StudioBtn (
                    style: ICON_BTN_STYLE,
                    padding: Padding::hv_px(3, 4),
                    tone: StudioBtnTone::Ghost,
                    hint_label: "Zoom In",
                    hint_key: "+"
                ) {
                    Icon (path: ICON_PLUS, color: ICON_SUBTLE, size: Dimension::px(10))
                } on Tap { push_action(&act_zin, HudAction::ZoomIn); }
            }
            compose_divider ()
            StudioBtn (
                style: ICON_BTN_STYLE,
                padding: Padding::hv_px(6, 4),
                tone: ${ if hud.is_rgb565() { StudioBtnTone::CyanActive } else { StudioBtnTone::Ghost } },
                hint_label: "Color Format",
                hint_key: "F"
            ) {
                Text (
                    ${ if hud.is_rgb565() { "565" } else { "RGBA" } },
                    text_color: ${ if hud.is_rgb565() { CYAN_FG } else { ICON_SUBTLE } },
                    font_size: 10,
                    paragraph: label()
                )
            } on Tap { push_action(&act_fmt, HudAction::ToggleFormat); }
        }
    }
}

#[mirui::compose]
fn compose_tools_capsule(hud: model!(PreviewHud), state: HostRef) -> Entity {
    let act_pause = Rc::clone(&state);
    let act_step = Rc::clone(&state);
    let act_reload = Rc::clone(&state);
    let act_theme = Rc::clone(&state);
    let act_audio = Rc::clone(&state);
    let act_insp = Rc::clone(&state);
    ui! {
        Row (style: WELL, gap: 1) {
            StudioBtn (
                style: ICON_BTN_STYLE,
                tone: ${ if hud.paused() { StudioBtnTone::AmberActive } else { StudioBtnTone::Ghost } },
                hint_label: "Play / Pause",
                hint_key: "Space"
            ) {
                Icon (
                    path: ${ if hud.paused() { ICON_PLAY } else { ICON_PAUSE } },
                    color: ${ if hud.paused() { AMBER_FG } else { EMERALD_FG } },
                    size: Dimension::px(11)
                )
            } on Tap { push_action(&act_pause, HudAction::TogglePause); }
            StudioBtn (
                style: ICON_BTN_STYLE,
                tone: StudioBtnTone::Ghost,
                hint_label: "Step +16ms",
                hint_key: "."
            ) {
                Icon (path: ICON_STEP, color: ICON_MUTED, size: Dimension::px(11))
            } on Tap { push_action(&act_step, HudAction::StepFrame); }
            compose_divider ()
            StudioBtn (
                style: ICON_BTN_STYLE,
                tone: StudioBtnTone::Ghost,
                hint_label: "Reload",
                hint_key: "R"
            ) {
                Icon (path: ICON_REFRESH, color: ICON_MUTED, size: Dimension::px(11))
            } on Tap { push_action(&act_reload, HudAction::Reload); }
            compose_divider ()
            StudioBtn (
                style: ICON_BTN_STYLE,
                tone: ${ if hud.theme_dark() { StudioBtnTone::Ghost } else { StudioBtnTone::AmberActive } },
                hint_label: "Guest Theme",
                hint_key: "T"
            ) {
                Icon (
                    path: ${ if hud.theme_dark() { ICON_MOON } else { ICON_SUN } },
                    color: ${ if hud.theme_dark() { ICON_MUTED } else { AMBER_FG } },
                    size: Dimension::px(11)
                )
            } on Tap { push_action(&act_theme, HudAction::ToggleTheme); }
            StudioBtn (
                style: ICON_BTN_STYLE,
                tone: ${ if hud.audio_muted() { StudioBtnTone::CoralActive } else { StudioBtnTone::Ghost } },
                hint_label: "Audio Mute",
                hint_key: "M"
            ) {
                Icon (
                    path: ${ if hud.audio_muted() { ICON_VOLUME_OFF } else { ICON_VOLUME_ON } },
                    color: ${ if hud.audio_muted() { CORAL_FG } else { ICON_MUTED } },
                    size: Dimension::px(11)
                )
            } on Tap { push_action(&act_audio, HudAction::ToggleAudioMute); }
            compose_divider ()
            StudioBtn (
                style: ICON_BTN_STYLE,
                tone: ${ if hud.inspector_open() { StudioBtnTone::IndigoActive } else { StudioBtnTone::Ghost } },
                hint_label: "Inspector",
                hint_key: "I"
            ) {
                Icon (
                    path: ICON_INSPECTOR,
                    color: ${ if hud.inspector_open() { INDIGO_FG } else { ICON_MUTED } },
                    size: Dimension::px(11)
                )
            } on Tap { push_action(&act_insp, HudAction::ToggleInspector); }
        }
    }
}

#[mirui::compose]
fn compose_dock(hud: model!(PreviewHud), state: HostRef) -> Entity {
    let act_assets = Rc::clone(&state);
    let act_snap = Rc::clone(&state);
    ui! {
        Column (width: Dimension::FULL, align: AlignItems::Stretch) {
            Row (width: Dimension::FULL, height: 1, bg_color: Color::rgb(9, 10, 14))
            Row (width: Dimension::FULL, height: 1, bg_color: Color::rgb(44, 48, 62))
            Row (
                width: Dimension::FULL,
                height: HUD_HEIGHT - 2,
                padding: Padding::hv_px(10, 0),
                gap: 6,
                bg_color: DOCK_BG,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                compose_left_cluster (hud.clone(), Rc::clone(&state))
                Row (gap: 5, align: AlignItems::Center, shrink: Fixed::ZERO) {
                    compose_viewport_capsule (hud.clone(), Rc::clone(&state))
                    compose_tools_capsule (hud.clone(), Rc::clone(&state))
                    if ${ hud.has_assets() } {
                        StudioBtn (
                            tone: ${ if hud.viewing_assets() { StudioBtnTone::IndigoActive } else { StudioBtnTone::Ghost } },
                            hint_label: "Bundle Assets",
                            hint_key: "F2",
                            padding: Padding::hv_px(7, 5),
                            gap: 4,
                            border_radius: 7,
                            border: (Color::rgb(42, 46, 58), 1),
                            direction: FlexDirection::Row,
                            align: AlignItems::Center,
                            shrink: Fixed::ZERO
                        ) {
                            Icon (
                                path: ICON_LAYERS,
                                color: ${ if hud.viewing_assets() { INDIGO_FG } else { ICON_MUTED } },
                                size: Dimension::px(11)
                            )
                            Text (
                                "Assets",
                                text_color: Color::rgb(218, 222, 234),
                                font_size: 10,
                                paragraph: label()
                            )
                        } on Tap { push_action(&act_assets, HudAction::ToggleAssets); }
                    }
                    StudioBtn (
                        tone: StudioBtnTone::Accent,
                        hint_label: "Save PNG",
                        hint_key: "Cmd+S",
                        padding: Padding::hv_px(9, 5),
                        gap: 4,
                        border_radius: 7,
                        direction: FlexDirection::Row,
                        align: AlignItems::Center,
                        shrink: Fixed::ZERO
                    ) {
                        Icon (
                            path: ICON_CAMERA,
                            color: Color::rgb(212, 220, 255),
                            size: Dimension::px(11)
                        )
                        Text (
                            "Snap",
                            text_color: Color::rgb(232, 236, 255),
                            font_size: 10,
                            paragraph: label()
                        )
                    } on Tap { push_action(&act_snap, HudAction::SaveSnapshot); }
                }
            }
        }
    }
}

/// Top-level Playground-Studio host composition.
#[mirui::compose]
pub(crate) fn preview_host_ui(hud: model!(PreviewHud), state: HostRef) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            bg_color: ColorToken::Surface,
            align: AlignItems::Stretch
        ) {
            GuestStageView (
                state: Some(Rc::clone(&state)),
                rev: ${ hud.frame_rev() },
                vis_w: ${ hud.stage_vis_w() },
                vis_h: ${ hud.stage_vis_h() },
                bezel_alpha: ${ hud.stage_bezel_alpha() },
                animate: (vis_w = SNAPPY, vis_h = SNAPPY, bezel_alpha = SNAPPY),
                width: Dimension::FULL,
                grow: Fixed::ONE
            )
            compose_floating_pill (hud.clone())
            if ${ !hud.diag_summary().is_empty() } {
                compose_diag_banner (hud.clone(), Rc::clone(&state))
            }
            if ${ hud.hud_visible() } {
                Column (width: Dimension::FULL, align: AlignItems::Stretch) {
                    if ${ hud.help_open() } {
                        compose_shortcuts_card ()
                    }
                    if ${ hud.inspector_open() } {
                        compose_inspector_strip (hud.clone(), Rc::clone(&state))
                    }
                    compose_dock (hud.clone(), Rc::clone(&state))
                }
            }
        }
    }
}
