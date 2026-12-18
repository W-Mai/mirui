//! Declarative Playground-Studio host UI decomposed into focused
//! `#[mirui::compose]` sub-views using `StylePreset`, semantic [`ColorToken`]s,
//! `NoWrap` labels, floating `[IgnoreHitTest]` overlays, and `SNAPPY` springs.

use std::cell::RefCell;
use std::rc::Rc;

use mirui::anim::SNAPPY;
use mirui::ecs::Entity;
use mirui::prelude::*;
use mirui::types::{Color, Dimension, Fixed};
use mirui::ui::IgnoreHitTest;
use mirui::ui::layout::{AlignItems, FlexDirection, JustifyContent, Padding, Position};
use mirui::ui::theme::ThemedColor;

use super::controls::{StudioButton, StudioButtonTone};
use super::icons::*;
use super::models::{ModelInspectorHud, compose_models_sidebar};
use super::stage::{GuestViewportView, STAGE_FRAME_MARGIN, StageBezelView, StageDotGridView};
use super::state::{HudAction, PreviewHud, SharedHostState};
use super::style::*;
use crate::preview::assets::AssetBackdrop;

type HostRef = Rc<RefCell<SharedHostState>>;

fn push_action(state: &HostRef, action: HudAction) {
    state.borrow_mut().pending_actions.push(action);
}

#[mirui::compose]
fn compose_divider() -> Entity {
    ui! {
        View (width: 1, height: 13, bg_color: BORDER, shrink: Fixed::ZERO)
    }
}

/// Floating top overlay bar for top-left hover/flash hints and top-right Asset
/// metadata + live eyedropper readout. Uses `Position::Absolute` + `[IgnoreHitTest]`
/// so it never shifts the bottom dock or intercepts clicks on the Guest canvas.
#[mirui::compose]
fn compose_floating_bar(hud: model!(PreviewHud)) -> Entity {
    ui! {
        Row (
            position: Position::Absolute,
            left: 0,
            top: 10,
            width: Dimension::FULL,
            height: 28,
            padding: Padding::hv_px(12, 0),
            align: AlignItems::Center,
            justify: JustifyContent::SpaceBetween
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
                        ThemedColor::Token(OK_BORDER)
                    } else if !hud.hover_label().is_empty() {
                        ThemedColor::Token(BORDER)
                    } else if !hud.stub_badge().is_empty() {
                        ThemedColor::Token(WARN_BORDER)
                    } else {
                        CLEAR
                    }
                },
                bg_color: ${
                    if !hud.flash_note().is_empty() {
                        ThemedColor::Token(OK_BG)
                    } else if !hud.hover_label().is_empty() {
                        ThemedColor::Token(ELEVATED)
                    } else if !hud.stub_badge().is_empty() {
                        ThemedColor::Token(WARN_BG)
                    } else {
                        CLEAR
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
                            OK
                        } else if !hud.hover_label().is_empty() {
                            INK
                        } else {
                            WARN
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
                            ThemedColor::Token(BORDER)
                        } else {
                            CLEAR
                        }
                    },
                    bg_color: ${
                        if hud.flash_note().is_empty() && !hud.hover_key().is_empty() {
                            ThemedColor::Token(KEYCAP)
                        } else {
                            CLEAR
                        }
                    },
                    align: AlignItems::Center
                ) [
                    IgnoreHitTest,
                ] {
                    Text (
                        ${ if hud.flash_note().is_empty() { hud.hover_key().clone() } else { String::new() } },
                        text_color: INK,
                        font_size: 9,
                        paragraph: label()
                    )
                }
            }
            if ${ hud.hud_visible() && hud.viewing_assets() } {
                Row (
                    height: 24,
                    padding: Padding::hv_px(8, 0),
                    gap: 6,
                    border_radius: 7,
                    border: (BORDER, 1),
                    bg_color: CHROME,
                    align: AlignItems::Center,
                    shrink: Fixed::ZERO
                ) [
                    IgnoreHitTest,
                ] {
                    if ${ hud.asset_spatial() && hud.eyedropper_active() } {
                        Row (gap: 5, align: AlignItems::Center, shrink: Fixed::ZERO) [
                            IgnoreHitTest,
                        ] {
                            View (
                                width: 10,
                                height: 10,
                                border_radius: 2,
                                border: (BORDER, 1),
                                shrink: Fixed::ZERO,
                                bg_color: ${
                                    ThemedColor::Raw(
                                        Color::rgb(hud.eyedropper_r(), hud.eyedropper_g(), hud.eyedropper_b()),
                                    )
                                }
                            )
                            Text (
                                ${ hud.eyedropper_label().clone() },
                                text_color: INK,
                                font_size: 10,
                                paragraph: label()
                            )
                            compose_divider ()
                        }
                    }
                    Row (
                        padding: Padding::hv_px(5, 1),
                        border_radius: 4,
                        border: (PRIMARY_BORDER, 1),
                        bg_color: PRIMARY_BG,
                        align: AlignItems::Center,
                        shrink: Fixed::ZERO
                    ) [
                        IgnoreHitTest,
                    ] {
                        Text (
                            ${ hud.asset_kind_badge().clone() },
                            text_color: PRIMARY_SOFT,
                            font_size: 9,
                            paragraph: label()
                        )
                    }
                    Text (
                        ${ hud.asset_spec_label().clone() },
                        text_color: INK_SOFT,
                        font_size: 10,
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
            Row (width: Dimension::FULL, height: 1, bg_color: ERR_BORDER)
            Row (
                width: Dimension::FULL,
                height: DIAG_BAR_HEIGHT - 1,
                padding: Padding::hv_px(12, 0),
                gap: 8,
                bg_color: ERR_BG,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                Row (gap: 7, align: AlignItems::Center) {
                    Icon (path: ICON_ALERT, color: ERR, size: Dimension::px(12))
                    Text (
                        ${ hud.diag_summary().clone() },
                        text_color: INK,
                        font_size: 11,
                        paragraph: label()
                    )
                }
                StudioButton (
                    tone: StudioButtonTone::Danger,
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
                        text_color: INK,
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
                    bg_color: ERR_SURFACE,
                    align: AlignItems::Stretch
                ) {
                    Text (${ hud.diag_details().clone() }, text_color: INK_SOFT, font_size: 11)
                }
            }
        }
    }
}

#[mirui::compose]
fn compose_shortcuts_card() -> Entity {
    ui! {
        Column (width: Dimension::FULL, align: AlignItems::Stretch) {
            Row (width: Dimension::FULL, height: 1, bg_color: BORDER)
            Row (
                width: Dimension::FULL,
                height: HELP_CARD_HEIGHT - 1,
                padding: Padding::hv_px(14, 10),
                gap: 20,
                bg_color: PANEL,
                align: AlignItems::FlexStart,
                justify: JustifyContent::SpaceBetween
            ) {
                Column (gap: 5, align: AlignItems::FlexStart) {
                    Text ("VIEWPORT & SCALE", text_color: MUTED, font_size: 9, paragraph: label())
                    Text (
                        "L  Lock / Free   ·   O  Rotate W↔H",
                        text_color: INK_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                    Text (
                        "Pinch / Cmd+Wheel  Zoom   ·   0 / 1  Fit / 1:1",
                        text_color: INK_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                    Text (
                        "2-Finger / Drag  Pan   ·   G  Pixel Grid   ·   B  Backdrop",
                        text_color: INK_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                }
                Column (gap: 5, align: AlignItems::FlexStart) {
                    Text (
                        "PLAYBACK & ASSETS",
                        text_color: MUTED,
                        font_size: 9,
                        paragraph: label()
                    )
                    Text (
                        "Space  Play / Pause   ·   , / .  Step Frame",
                        text_color: INK_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                    Text (
                        "← / →  or  [ / ]  Switch   ·   A  Grid Overview",
                        text_color: INK_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                    Text (
                        "T  Dark / Light   ·   F  RGBA ↔ 565   ·   R  Reload",
                        text_color: INK_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                }
                Column (gap: 5, align: AlignItems::FlexStart) {
                    Text ("STUDIO TOOLS", text_color: MUTED, font_size: 9, paragraph: label())
                    Text (
                        "S  Live Models   ·   I  Inspector   ·   ?  Keys",
                        text_color: INK_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                    Text (
                        "F2  Bundle Assets   ·   Tab  Toggle HUD",
                        text_color: INK_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                    Text (
                        "Cmd/Ctrl+S  Save PNG Snapshot",
                        text_color: INK_SOFT,
                        font_size: 10,
                        paragraph: label()
                    )
                }
            }
        }
    }
}

#[mirui::compose]
fn compose_preset_button(
    hud: model!(PreviewHud),
    state: HostRef,
    w: u16,
    h: u16,
    size_tag: &'static str,
    hint: &'static str,
) -> Entity {
    ui! {
        StudioButton (
            style: COMPACT_BUTTON_STYLE,
            tone: ${
                if hud.size_label() == size_tag {
                    StudioButtonTone::PrimaryActive
                } else {
                    StudioButtonTone::Ghost
                }
            },
            hint_label: hint,
            hint_key: size_tag
        ) {
            Text (size_tag, text_color: INK_SOFT, font_size: 9, paragraph: label())
        } on Tap { push_action(&state, HudAction::ApplyPreset(w, h)); }
    }
}

#[mirui::compose]
fn compose_inspector_strip(hud: model!(PreviewHud), state: HostRef) -> Entity {
    let act_rot = Rc::clone(&state);
    let act_grid = Rc::clone(&state);
    let act_help = Rc::clone(&state);
    let act_bg_chk = Rc::clone(&state);
    let act_bg_dark = Rc::clone(&state);
    let act_bg_light = Rc::clone(&state);
    let act_z_fit = Rc::clone(&state);
    let act_z_1 = Rc::clone(&state);
    let act_z_4 = Rc::clone(&state);
    let act_z_8 = Rc::clone(&state);
    ui! {
        Column (width: Dimension::FULL, align: AlignItems::Stretch) {
            Row (width: Dimension::FULL, height: 1, bg_color: BORDER)
            Row (
                width: Dimension::FULL,
                height: INSPECTOR_HEIGHT - 1,
                padding: Padding::hv_px(10, 0),
                gap: 8,
                bg_color: PANEL,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                Row (gap: 6, align: AlignItems::Center, shrink: Fixed::ZERO) {
                    if ${ !hud.viewing_assets() } {
                        Row (style: TELEMETRY_CHIP_STYLE) {
                            Text ("FRAME", text_color: MUTED, font_size: 9, paragraph: label())
                            Text (
                                ${ hud.render_time_label().clone() },
                                text_color: OK,
                                font_size: 10,
                                paragraph: label()
                            )
                        }
                        Row (style: TELEMETRY_CHIP_STYLE) {
                            Text ("RAM", text_color: MUTED, font_size: 9, paragraph: label())
                            Text (
                                ${ hud.fb_ram_label().clone() },
                                text_color: INFO_SOFT,
                                font_size: 10,
                                paragraph: label()
                            )
                        }
                    } else {
                        Row (style: TELEMETRY_CHIP_STYLE) {
                            Text (
                                ${ hud.asset_kind_badge().clone() },
                                text_color: PRIMARY_SOFT,
                                font_size: 9,
                                paragraph: label()
                            )
                            Text (
                                ${ hud.asset_spec_label().clone() },
                                text_color: INK,
                                font_size: 10,
                                paragraph: label()
                            )
                        }
                    }
                    if ${ !hud.viewing_assets() || hud.asset_spatial() } {
                        Row (style: TELEMETRY_CHIP_STYLE, gap: 5) {
                            View (
                                width: 10,
                                height: 10,
                                border_radius: 2,
                                border: (BORDER, 1),
                                shrink: Fixed::ZERO,
                                bg_color: ${
                                    if hud.eyedropper_active() {
                                        ThemedColor::Raw(
                                            Color::rgb(hud.eyedropper_r(), hud.eyedropper_g(), hud.eyedropper_b()),
                                        )
                                    } else {
                                        ThemedColor::Token(ELEVATED)
                                    }
                                }
                            )
                            Text (
                                ${ hud.eyedropper_label().clone() },
                                text_color: ${ if hud.eyedropper_active() { INK } else { MUTED } },
                                font_size: 10,
                                paragraph: label()
                            )
                        }
                    }
                }
                Row (gap: 5, align: AlignItems::Center, shrink: Fixed::ZERO) {
                    if ${ !hud.viewing_assets() } {
                        Row (style: INSPECTOR_WELL_STYLE) {
                            compose_preset_button (
                                hud.clone(),
                                Rc::clone(&state),
                                160,
                                80,
                                "160×80",
                                "Compact"
                            )
                            compose_preset_button (
                                hud.clone(),
                                Rc::clone(&state),
                                240,
                                240,
                                "240×240",
                                "Square"
                            )
                            compose_preset_button (
                                hud.clone(),
                                Rc::clone(&state),
                                320,
                                240,
                                "320×240",
                                "QVGA"
                            )
                            compose_preset_button (
                                hud.clone(),
                                Rc::clone(&state),
                                480,
                                320,
                                "480×320",
                                "HVGA"
                            )
                        }
                    } else {
                        Row (gap: 5, align: AlignItems::Center, shrink: Fixed::ZERO) {
                            if ${ hud.asset_spatial() || hud.asset_overview() } {
                                Row (style: INSPECTOR_WELL_STYLE) {
                                    StudioButton (
                                        style: COMPACT_BUTTON_STYLE,
                                        tone: ${
                                            if hud.backdrop_label() == "Checker" {
                                                StudioButtonTone::PrimaryActive
                                            } else {
                                                StudioButtonTone::Ghost
                                            }
                                        },
                                        hint_label: "Checker Backdrop",
                                        hint_key: "B"
                                    ) {
                                        Text (
                                            "Checker",
                                            text_color: INK_SOFT,
                                            font_size: 9,
                                            paragraph: label()
                                        )
                                    } on Tap { push_action(&act_bg_chk, HudAction::SetBackdrop(AssetBackdrop::Checker)); }
                                    StudioButton (
                                        style: COMPACT_BUTTON_STYLE,
                                        tone: ${
                                            if hud.backdrop_label() == "Dark" {
                                                StudioButtonTone::PrimaryActive
                                            } else {
                                                StudioButtonTone::Ghost
                                            }
                                        },
                                        hint_label: "Dark Backdrop",
                                        hint_key: "B"
                                    ) {
                                        Text (
                                            "Dark",
                                            text_color: INK_SOFT,
                                            font_size: 9,
                                            paragraph: label()
                                        )
                                    } on Tap { push_action(&act_bg_dark, HudAction::SetBackdrop(AssetBackdrop::Dark)); }
                                    StudioButton (
                                        style: COMPACT_BUTTON_STYLE,
                                        tone: ${
                                            if hud.backdrop_label() == "Light" {
                                                StudioButtonTone::PrimaryActive
                                            } else {
                                                StudioButtonTone::Ghost
                                            }
                                        },
                                        hint_label: "Light Backdrop",
                                        hint_key: "B"
                                    ) {
                                        Text (
                                            "Light",
                                            text_color: INK_SOFT,
                                            font_size: 9,
                                            paragraph: label()
                                        )
                                    } on Tap { push_action(&act_bg_light, HudAction::SetBackdrop(AssetBackdrop::Light)); }
                                }
                            }
                            if ${ hud.asset_spatial() } {
                                Row (style: INSPECTOR_WELL_STYLE) {
                                    StudioButton (
                                        style: COMPACT_BUTTON_STYLE,
                                        tone: ${
                                            if hud.asset_zoom_label().starts_with("Fit") {
                                                StudioButtonTone::PrimaryActive
                                            } else {
                                                StudioButtonTone::Ghost
                                            }
                                        },
                                        hint_label: "Fit to Window",
                                        hint_key: "0"
                                    ) {
                                        Text (
                                            "Fit",
                                            text_color: INK_SOFT,
                                            font_size: 9,
                                            paragraph: label()
                                        )
                                    } on Tap { push_action(&act_z_fit, HudAction::ZoomResetFit); }
                                    StudioButton (
                                        style: COMPACT_BUTTON_STYLE,
                                        tone: ${
                                            if hud.asset_zoom_label() == "1×" {
                                                StudioButtonTone::PrimaryActive
                                            } else {
                                                StudioButtonTone::Ghost
                                            }
                                        },
                                        hint_label: "Actual Size 1:1",
                                        hint_key: "1"
                                    ) {
                                        Text (
                                            "1×",
                                            text_color: INK_SOFT,
                                            font_size: 9,
                                            paragraph: label()
                                        )
                                    } on Tap { push_action(&act_z_1, HudAction::ZoomActualSize); }
                                    StudioButton (
                                        style: COMPACT_BUTTON_STYLE,
                                        tone: ${
                                            if hud.asset_zoom_label() == "4×" {
                                                StudioButtonTone::PrimaryActive
                                            } else {
                                                StudioButtonTone::Ghost
                                            }
                                        },
                                        hint_label: "Zoom 4×",
                                        hint_key: ""
                                    ) {
                                        Text (
                                            "4×",
                                            text_color: INK_SOFT,
                                            font_size: 9,
                                            paragraph: label()
                                        )
                                    } on Tap { push_action(&act_z_4, HudAction::SetAssetZoom(4)); }
                                    StudioButton (
                                        style: COMPACT_BUTTON_STYLE,
                                        tone: ${
                                            if hud.asset_zoom_label() == "8×" {
                                                StudioButtonTone::PrimaryActive
                                            } else {
                                                StudioButtonTone::Ghost
                                            }
                                        },
                                        hint_label: "Zoom 8×",
                                        hint_key: ""
                                    ) {
                                        Text (
                                            "8×",
                                            text_color: INK_SOFT,
                                            font_size: 9,
                                            paragraph: label()
                                        )
                                    } on Tap { push_action(&act_z_8, HudAction::SetAssetZoom(8)); }
                                }
                            }
                        }
                    }
                    Row (style: INSPECTOR_WELL_STYLE, gap: 2) {
                        if ${ !hud.viewing_assets() } {
                            StudioButton (
                                style: COMPACT_BUTTON_STYLE,
                                padding: Padding::hv_px(5, 3),
                                tone: StudioButtonTone::Ghost,
                                hint_label: "Rotate W↔H",
                                hint_key: "O"
                            ) {
                                Icon (path: ICON_ROTATE, color: INK_SOFT, size: Dimension::px(11))
                            } on Tap { push_action(&act_rot, HudAction::RotateOrientation); }
                        }
                        if ${ !hud.viewing_assets() || hud.asset_spatial() } {
                            StudioButton (
                                style: COMPACT_BUTTON_STYLE,
                                padding: Padding::hv_px(5, 3),
                                tone: ${ if hud.pixel_grid() { StudioButtonTone::InfoActive } else { StudioButtonTone::Ghost } },
                                hint_label: "Pixel Grid",
                                hint_key: "G"
                            ) {
                                Icon (
                                    path: ICON_GRID,
                                    color: ${ if hud.pixel_grid() { INFO_SOFT } else { INK_SOFT } },
                                    size: Dimension::px(11)
                                )
                            } on Tap { push_action(&act_grid, HudAction::TogglePixelGrid); }
                        }
                        StudioButton (
                            style: COMPACT_BUTTON_STYLE,
                            padding: Padding::hv_px(6, 2),
                            tone: ${
                                if hud.help_open() {
                                    StudioButtonTone::PrimaryActive
                                } else {
                                    StudioButtonTone::Ghost
                                }
                            },
                            hint_label: "Shortcuts",
                            hint_key: "?"
                        ) {
                            Text (
                                "?",
                                text_color: ${ if hud.help_open() { PRIMARY_SOFT } else { INK_SOFT } },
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
    let act_overview = Rc::clone(&state);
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
                        ERR_BG
                    } else if hud.is_animated() && hud.paused() {
                        WARN_BG
                    } else {
                        OK_BG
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
                            ERR
                        } else if hud.is_animated() && hud.paused() {
                            WARN
                        } else {
                            OK
                        }
                    }
                )
            }
            if ${ hud.has_multiple_entries() } {
                Row (style: WELL_STYLE) {
                    if ${ hud.can_overview() } {
                        StudioButton (
                            style: ICON_BUTTON_STYLE,
                            padding: Padding::hv_px(5, 4),
                            tone: ${
                                if hud.asset_overview() {
                                    StudioButtonTone::PrimaryActive
                                } else {
                                    StudioButtonTone::Ghost
                                }
                            },
                            hint_label: "All Assets Grid",
                            hint_key: "A"
                        ) {
                            Icon (
                                path: ICON_OVERVIEW,
                                color: ${ if hud.asset_overview() { PRIMARY_SOFT } else { INK_SOFT } },
                                size: Dimension::px(11)
                            )
                        } on Tap { push_action(&act_overview, HudAction::ToggleAssetOverview); }
                        compose_divider ()
                    }
                    StudioButton (
                        style: ICON_BUTTON_STYLE,
                        padding: Padding::hv_px(3, 4),
                        tone: StudioButtonTone::Ghost,
                        hint_label: "Previous",
                        hint_key: "←"
                    ) {
                        Icon (path: ICON_CHEVRON_LEFT, color: INK_SOFT, size: Dimension::px(10))
                    } on Tap { push_action(&act_prev, HudAction::PrevEntry); }
                    Row (
                        padding: Padding::hv_px(3, 0),
                        gap: 4,
                        align: AlignItems::Center,
                        shrink: Fixed::ZERO
                    ) {
                        Text (
                            ${ hud.entry_label().clone() },
                            text_color: INK,
                            font_size: 11,
                            paragraph: label()
                        )
                        Row (
                            padding: Padding::hv_px(4, 1),
                            border_radius: 4,
                            bg_color: ELEVATED,
                            align: AlignItems::Center,
                            shrink: Fixed::ZERO
                        ) {
                            Text (
                                ${ hud.entry_index_badge().clone() },
                                text_color: MUTED,
                                font_size: 9,
                                paragraph: label()
                            )
                        }
                    }
                    StudioButton (
                        style: ICON_BUTTON_STYLE,
                        padding: Padding::hv_px(3, 4),
                        tone: StudioButtonTone::Ghost,
                        hint_label: "Next",
                        hint_key: "→"
                    ) {
                        Icon (
                            path: ICON_CHEVRON_RIGHT,
                            color: INK_SOFT,
                            size: Dimension::px(10)
                        )
                    } on Tap { push_action(&act_next, HudAction::NextEntry); }
                }
            } else {
                Row (
                    padding: Padding::hv_px(8, 4),
                    border_radius: 7,
                    border: (BORDER, 1),
                    bg_color: PANEL,
                    align: AlignItems::Center,
                    shrink: Fixed::ZERO
                ) {
                    Text (
                        ${ hud.entry_label().clone() },
                        text_color: INK,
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
    let act_azout = Rc::clone(&state);
    let act_azin = Rc::clone(&state);
    let act_ztoggle = Rc::clone(&state);
    let act_fmt = Rc::clone(&state);
    ui! {
        Row (style: WELL_STYLE) {
            if ${ !hud.viewing_assets() } {
                Row (gap: 2, align: AlignItems::Center, shrink: Fixed::ZERO) {
                    StudioButton (
                        style: ICON_BUTTON_STYLE,
                        padding: Padding::hv_px(6, 4),
                        gap: 4,
                        tone: ${ if hud.locked() { StudioButtonTone::PrimaryActive } else { StudioButtonTone::Ghost } },
                        hint_label: "Lock / Free Size",
                        hint_key: "L"
                    ) {
                        Icon (
                            path: ${ if hud.locked() { ICON_LOCK } else { ICON_UNLOCK } },
                            color: ${ if hud.locked() { PRIMARY_SOFT } else { MUTED } },
                            size: Dimension::px(11)
                        )
                        Text (
                            ${ hud.size_label().clone() },
                            text_color: ${ if hud.locked() { PRIMARY_SOFT } else { INK_SOFT } },
                            font_size: 10,
                            paragraph: label()
                        )
                    } on Tap { push_action(&act_lock, HudAction::ToggleLock); }
                    if ${ hud.locked() } {
                        Row (gap: 2, align: AlignItems::Center, shrink: Fixed::ZERO) {
                            compose_divider ()
                            StudioButton (
                                style: ICON_BUTTON_STYLE,
                                padding: Padding::hv_px(3, 4),
                                tone: StudioButtonTone::Ghost,
                                hint_label: "Zoom Out",
                                hint_key: "-"
                            ) {
                                Icon (path: ICON_MINUS, color: MUTED, size: Dimension::px(10))
                            } on Tap { push_action(&act_zout, HudAction::ZoomOut); }
                            Text (
                                ${ hud.scale_label().clone() },
                                text_color: INK,
                                font_size: 10,
                                paragraph: label()
                            )
                            StudioButton (
                                style: ICON_BUTTON_STYLE,
                                padding: Padding::hv_px(3, 4),
                                tone: StudioButtonTone::Ghost,
                                hint_label: "Zoom In",
                                hint_key: "+"
                            ) {
                                Icon (path: ICON_PLUS, color: MUTED, size: Dimension::px(10))
                            } on Tap { push_action(&act_zin, HudAction::ZoomIn); }
                        }
                    }
                }
            } else {
                Row (gap: 2, align: AlignItems::Center, shrink: Fixed::ZERO) {
                    if ${ hud.asset_spatial() } {
                        Row (gap: 2, align: AlignItems::Center, shrink: Fixed::ZERO) {
                            StudioButton (
                                style: ICON_BUTTON_STYLE,
                                padding: Padding::hv_px(3, 4),
                                tone: StudioButtonTone::Ghost,
                                hint_label: "Zoom Out",
                                hint_key: "-"
                            ) {
                                Icon (path: ICON_MINUS, color: MUTED, size: Dimension::px(10))
                            } on Tap { push_action(&act_azout, HudAction::ZoomOut); }
                            StudioButton (
                                style: ICON_BUTTON_STYLE,
                                padding: Padding::hv_px(6, 4),
                                tone: ${
                                    if hud.asset_zoom_label().starts_with("Fit") {
                                        StudioButtonTone::Ghost
                                    } else {
                                        StudioButtonTone::PrimaryActive
                                    }
                                },
                                hint_label: "Toggle Fit / 1:1",
                                hint_key: "0 / 1"
                            ) {
                                Text (
                                    ${ hud.asset_zoom_label().clone() },
                                    text_color: ${ if hud.asset_zoom_label().starts_with("Fit") { INK } else { PRIMARY_SOFT } },
                                    font_size: 10,
                                    paragraph: label()
                                )
                            } on Tap { push_action(&act_ztoggle, HudAction::ZoomToggleFitActual); }
                            StudioButton (
                                style: ICON_BUTTON_STYLE,
                                padding: Padding::hv_px(3, 4),
                                tone: StudioButtonTone::Ghost,
                                hint_label: "Zoom In",
                                hint_key: "+"
                            ) {
                                Icon (path: ICON_PLUS, color: MUTED, size: Dimension::px(10))
                            } on Tap { push_action(&act_azin, HudAction::ZoomIn); }
                        }
                    }
                }
            }
            if ${ !hud.viewing_assets() || hud.asset_spatial() } {
                compose_divider ()
            }
            StudioButton (
                style: ICON_BUTTON_STYLE,
                padding: Padding::hv_px(6, 4),
                tone: ${ if hud.is_rgb565() { StudioButtonTone::InfoActive } else { StudioButtonTone::Ghost } },
                hint_label: "Color Format",
                hint_key: "F"
            ) {
                Text (
                    ${ if hud.is_rgb565() { "565" } else { "RGBA" } },
                    text_color: ${ if hud.is_rgb565() { INFO_SOFT } else { MUTED } },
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
    let act_bg = Rc::clone(&state);
    let act_grid = Rc::clone(&state);
    let act_theme = Rc::clone(&state);
    let act_audio = Rc::clone(&state);
    let act_models = Rc::clone(&state);
    let act_insp = Rc::clone(&state);
    ui! {
        Row (style: WELL_STYLE, gap: 1) {
            if ${ hud.is_animated() } {
                StudioButton (
                    style: ICON_BUTTON_STYLE,
                    tone: ${ if hud.paused() { StudioButtonTone::WarnActive } else { StudioButtonTone::Ghost } },
                    hint_label: "Play / Pause",
                    hint_key: "Space"
                ) {
                    Icon (
                        path: ${ if hud.paused() { ICON_PLAY } else { ICON_PAUSE } },
                        color: ${ if hud.paused() { WARN } else { OK } },
                        size: Dimension::px(11)
                    )
                } on Tap { push_action(&act_pause, HudAction::TogglePause); }
                StudioButton (
                    style: ICON_BUTTON_STYLE,
                    tone: StudioButtonTone::Ghost,
                    hint_label: "Step Frame",
                    hint_key: "."
                ) {
                    Icon (path: ICON_STEP, color: INK_SOFT, size: Dimension::px(11))
                } on Tap { push_action(&act_step, HudAction::StepFrame); }
                compose_divider ()
            }
            StudioButton (
                style: ICON_BUTTON_STYLE,
                tone: StudioButtonTone::Ghost,
                hint_label: "Reload",
                hint_key: "R"
            ) {
                Icon (path: ICON_REFRESH, color: INK_SOFT, size: Dimension::px(11))
            } on Tap { push_action(&act_reload, HudAction::Reload); }
            compose_divider ()
            if ${ hud.asset_spatial() || hud.asset_overview() } {
                Row (gap: 1, align: AlignItems::Center, shrink: Fixed::ZERO) {
                    StudioButton (
                        style: ICON_BUTTON_STYLE,
                        tone: ${
                            if hud.backdrop_label() != "Checker" {
                                StudioButtonTone::PrimaryActive
                            } else {
                                StudioButtonTone::Ghost
                            }
                        },
                        hint_label: "Cycle Backdrop",
                        hint_key: "B"
                    ) {
                        Icon (
                            path: ICON_BACKDROP,
                            color: ${ if hud.backdrop_label() != "Checker" { PRIMARY_SOFT } else { INK_SOFT } },
                            size: Dimension::px(11)
                        )
                    } on Tap { push_action(&act_bg, HudAction::CycleBackdrop); }
                    if ${ hud.asset_spatial() } {
                        StudioButton (
                            style: ICON_BUTTON_STYLE,
                            tone: ${ if hud.pixel_grid() { StudioButtonTone::InfoActive } else { StudioButtonTone::Ghost } },
                            hint_label: "Pixel Grid",
                            hint_key: "G"
                        ) {
                            Icon (
                                path: ICON_GRID,
                                color: ${ if hud.pixel_grid() { INFO_SOFT } else { INK_SOFT } },
                                size: Dimension::px(11)
                            )
                        } on Tap { push_action(&act_grid, HudAction::TogglePixelGrid); }
                    }
                }
            }
            StudioButton (
                style: ICON_BUTTON_STYLE,
                tone: ${ if hud.theme_dark() { StudioButtonTone::Ghost } else { StudioButtonTone::WarnActive } },
                hint_label: "Theme",
                hint_key: "T"
            ) {
                Icon (
                    path: ${ if hud.theme_dark() { ICON_MOON } else { ICON_SUN } },
                    color: ${ if hud.theme_dark() { INK_SOFT } else { WARN } },
                    size: Dimension::px(11)
                )
            } on Tap { push_action(&act_theme, HudAction::ToggleTheme); }
            if ${ !hud.viewing_assets() } {
                StudioButton (
                    style: ICON_BUTTON_STYLE,
                    tone: ${
                        if hud.audio_muted() {
                            StudioButtonTone::ErrorActive
                        } else {
                            StudioButtonTone::Ghost
                        }
                    },
                    hint_label: "Audio Mute",
                    hint_key: "M"
                ) {
                    Icon (
                        path: ${ if hud.audio_muted() { ICON_VOLUME_OFF } else { ICON_VOLUME_ON } },
                        color: ${ if hud.audio_muted() { ERR } else { INK_SOFT } },
                        size: Dimension::px(11)
                    )
                } on Tap { push_action(&act_audio, HudAction::ToggleAudioMute); }
                compose_divider ()
                StudioButton (
                    style: ICON_BUTTON_STYLE,
                    tone: ${
                        if hud.models_open() {
                            StudioButtonTone::PrimaryActive
                        } else {
                            StudioButtonTone::Ghost
                        }
                    },
                    hint_label: "Live Models",
                    hint_key: "S"
                ) {
                    Icon (
                        path: ICON_MODELS,
                        color: ${ if hud.models_open() { PRIMARY_SOFT } else { INK_SOFT } },
                        size: Dimension::px(11)
                    )
                } on Tap { push_action(&act_models, HudAction::ToggleModels); }
            }
            StudioButton (
                style: ICON_BUTTON_STYLE,
                tone: ${
                    if hud.inspector_open() {
                        StudioButtonTone::PrimaryActive
                    } else {
                        StudioButtonTone::Ghost
                    }
                },
                hint_label: "Inspector",
                hint_key: "I"
            ) {
                Icon (
                    path: ICON_INSPECTOR,
                    color: ${ if hud.inspector_open() { PRIMARY_SOFT } else { INK_SOFT } },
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
            Row (width: Dimension::FULL, height: 1, bg_color: SHADOW)
            Row (width: Dimension::FULL, height: 1, bg_color: BORDER)
            Row (
                width: Dimension::FULL,
                height: HUD_HEIGHT - 2,
                padding: Padding::hv_px(10, 0),
                gap: 6,
                bg_color: CHROME,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                compose_left_cluster (hud.clone(), Rc::clone(&state))
                Row (gap: 5, align: AlignItems::Center, shrink: Fixed::ZERO) {
                    compose_viewport_capsule (hud.clone(), Rc::clone(&state))
                    compose_tools_capsule (hud.clone(), Rc::clone(&state))
                    if ${ hud.has_assets() } {
                        StudioButton (
                            tone: ${
                                if hud.viewing_assets() {
                                    StudioButtonTone::PrimaryActive
                                } else {
                                    StudioButtonTone::Ghost
                                }
                            },
                            hint_label: "Bundle Assets",
                            hint_key: "F2",
                            padding: Padding::hv_px(7, 5),
                            gap: 4,
                            border_radius: 7,
                            border: (BORDER, 1),
                            direction: FlexDirection::Row,
                            align: AlignItems::Center,
                            shrink: Fixed::ZERO
                        ) {
                            Icon (
                                path: ICON_LAYERS,
                                color: ${ if hud.viewing_assets() { PRIMARY_SOFT } else { INK_SOFT } },
                                size: Dimension::px(11)
                            )
                            Text ("Assets", text_color: INK, font_size: 10, paragraph: label())
                        } on Tap { push_action(&act_assets, HudAction::ToggleAssets); }
                    }
                    StudioButton (
                        tone: StudioButtonTone::Accent,
                        hint_label: "Save PNG",
                        hint_key: "Cmd+S",
                        padding: Padding::hv_px(9, 5),
                        gap: 4,
                        border_radius: 7,
                        direction: FlexDirection::Row,
                        align: AlignItems::Center,
                        shrink: Fixed::ZERO
                    ) {
                        Icon (path: ICON_CAMERA, color: ON_PRIMARY, size: Dimension::px(11))
                        Text ("Snap", text_color: ON_PRIMARY, font_size: 10, paragraph: label())
                    } on Tap { push_action(&act_snap, HudAction::SaveSnapshot); }
                }
            }
        }
    }
}

/// Top-level Playground-Studio host composition.
#[mirui::compose]
pub(crate) fn preview_host_ui(
    hud: model!(PreviewHud),
    models: model!(ModelInspectorHud),
    state: HostRef,
) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            bg_color: CANVAS,
            align: AlignItems::Stretch
        ) {
            Row (
                width: Dimension::FULL,
                grow: Fixed::ONE,
                align: AlignItems::Stretch
            ) {
                StageDotGridView (
                    state: Some(Rc::clone(&state)),
                    bezel_alpha: ${ hud.stage_bezel_alpha() },
                    animate: (bezel_alpha = SNAPPY),
                    grow: Fixed::ONE,
                    height: Dimension::FULL,
                    clip_children: true
                ) {
                    StageBezelView (
                        state: Some(Rc::clone(&state)),
                        bezel_alpha: ${ hud.stage_bezel_alpha() },
                        position: Position::Absolute,
                        left: ${ hud.stage_vis_x() - Fixed::from_int(STAGE_FRAME_MARGIN) },
                        top: ${ hud.stage_vis_y() - Fixed::from_int(STAGE_FRAME_MARGIN) },
                        width: ${ hud.stage_vis_w() + Fixed::from_int(STAGE_FRAME_MARGIN * 2) },
                        height: ${ hud.stage_vis_h() + Fixed::from_int(STAGE_FRAME_MARGIN * 2) },
                        animate: (left = SNAPPY, top = SNAPPY, width = SNAPPY, height = SNAPPY, bezel_alpha = SNAPPY)
                    )
                    GuestViewportView (
                        id: "studio_guest_viewport",
                        state: Some(Rc::clone(&state)),
                        rev: ${ hud.frame_rev() },
                        pixel_grid: ${ hud.pixel_grid() },
                        position: Position::Absolute,
                        left: ${ hud.stage_vis_x() },
                        top: ${ hud.stage_vis_y() },
                        width: ${ hud.stage_vis_w() },
                        height: ${ hud.stage_vis_h() },
                        animate: (left = SNAPPY, top = SNAPPY, width = SNAPPY, height = SNAPPY)
                    )
                }
                if ${ hud.hud_visible() && hud.models_open() } {
                    compose_models_sidebar (models.clone(), Rc::clone(&state))
                }
            }
            compose_floating_bar (hud.clone())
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
