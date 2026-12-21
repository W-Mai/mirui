//! Declarative Web-Playground-parity Studio host UI decomposed into focused
//! `#[mirui::compose]` sub-views using `StylePreset`, semantic [`ColorToken`]s,
//! native `BackgroundBlur` frosted pills, choreographed `STAGE_MORPH` /
//! `FITTINGS_FADE` / `DOCK_SLIDE` / `SIDEBAR_SLIDE` transitions, and
//! `[IgnoreHitTest]` floating overlays.

use std::cell::RefCell;
use std::rc::Rc;

use mirui::core::model::ModelHandle;
use mirui::ecs::Entity;
use mirui::input::event::focus::FocusState;
use mirui::input::event::input::InputEvent;
use mirui::input::event::scroll::{ScrollAxis, ScrollConfig};
use mirui::prelude::*;
use mirui::types::{Color, Dimension, Fixed};
use mirui::ui::IgnoreHitTest;
use mirui::ui::layout::{AlignItems, FlexDirection, FlexWrap, JustifyContent, Padding, Position};
use mirui::ui::theme::ThemedColor;
use mirui::ui::widgets::{BackgroundBlur, TextInput};

use super::controls::{StudioButton, StudioButtonTone, StudioElevation, StudioHoverTracker};
use super::icons::*;
use super::models::{ModelInspectorHud, compose_models_sidebar};
use super::stage::{
    GuestViewportView, PreviewTileThumbView, StageBezelView, StageDotGridView, StageFrameKind,
};
use super::state::{HudAction, PreviewHud, PreviewMatrixTileItem, PreviewTabItem, SharedHostState};
use super::style::*;
use crate::preview::assets::AssetBackdrop;

type HostRef = Rc<RefCell<SharedHostState>>;

fn push_action(state: &HostRef, action: HudAction) {
    state.borrow_mut().pending_actions.push(action);
}

#[mirui::event]
fn guest_viewport_size_changed(ev: event!(SizeChanged), tracker: res!(StudioHoverTracker)) {
    tracker.0.borrow_mut().viewport_size = (ev.new.width, ev.new.height);
}

#[mirui::event]
fn guest_viewport_pointer_down(
    ev: event!(PointerDown),
    tracker: res!(StudioHoverTracker),
    focus: res!(mut FocusState),
    inputs: query!(TextInput),
) -> bool {
    let mut st = tracker.0.borrow_mut();
    let Some((gx, gy)) = st.map_local_pointer_to_guest(ev.local_x, ev.local_y, true) else {
        return false;
    };
    if focus.focused.is_some_and(|e| inputs.get(e).is_some()) {
        focus.focused = None;
    }
    st.session.queue_input(InputEvent::PointerDown {
        kind: ev.kind,
        id: ev.id,
        button: ev.button,
        x: gx,
        y: gy,
    });
    st.guest_input_pending = true;
    if st.session.is_asset_spatial() {
        st.eyedropper_dirty = true;
    }
    st.models_dirty = true;
    true
}

#[mirui::event]
fn guest_viewport_pointer_move(ev: event!(PointerMove), tracker: res!(StudioHoverTracker)) -> bool {
    let mut st = tracker.0.borrow_mut();
    let inside = st.is_local_point_inside_viewport(ev.local_x, ev.local_y);
    let mapped = st.map_local_pointer_to_guest(ev.local_x, ev.local_y, true);
    st.update_eyedropper(if inside { mapped } else { None });
    if let Some((gx, gy)) = mapped {
        st.session.queue_input(InputEvent::PointerMove {
            kind: ev.kind,
            id: ev.id,
            x: gx,
            y: gy,
        });
        st.guest_input_pending = true;
    }
    false
}

#[mirui::event]
fn guest_viewport_pointer_up(ev: event!(PointerUp), tracker: res!(StudioHoverTracker)) -> bool {
    let mut st = tracker.0.borrow_mut();
    if let Some((gx, gy)) = st.map_local_pointer_to_guest(ev.local_x, ev.local_y, true) {
        st.session.queue_input(InputEvent::PointerUp {
            kind: ev.kind,
            id: ev.id,
            button: ev.button,
            x: gx,
            y: gy,
        });
        st.guest_input_pending = true;
        st.models_dirty = true;
    }
    false
}

#[mirui::event]
fn guest_viewport_pointer_cancel(
    ev: event!(PointerCancel),
    tracker: res!(StudioHoverTracker),
) -> bool {
    let mut st = tracker.0.borrow_mut();
    if let Some((gx, gy)) = st.map_local_pointer_to_guest(ev.local_x, ev.local_y, true) {
        st.session.queue_input(InputEvent::PointerCancel {
            kind: ev.kind,
            id: ev.id,
            x: gx,
            y: gy,
        });
        st.guest_input_pending = true;
    }
    false
}

#[mirui::event]
fn guest_viewport_hover_changed(ev: event!(HoverChanged), tracker: res!(StudioHoverTracker)) {
    if !ev.hovered {
        let mut st = tracker.0.borrow_mut();
        st.update_eyedropper(None);
        if st.session.is_asset_spatial() && !st.session.guest_wants_pointer() {
            st.session.queue_input(InputEvent::PointerLeave {
                kind: PointerKind::Mouse,
                id: 0,
            });
            st.guest_input_pending = true;
        }
    }
}

#[mirui::event]
fn guest_viewport_wheel(ev: event!(Wheel), tracker: res!(StudioHoverTracker)) -> bool {
    let mut st = tracker.0.borrow_mut();
    let Some((gx, gy)) = st.map_local_pointer_to_guest(ev.local_x, ev.local_y, false) else {
        return false;
    };
    st.session.queue_input(InputEvent::Wheel {
        dx: ev.dx,
        dy: ev.dy,
        x: gx,
        y: gy,
    });
    st.guest_input_pending = true;
    if st.session.is_asset_spatial() {
        st.eyedropper_dirty = true;
    }
    true
}

#[mirui::event]
fn guest_viewport_magnify(ev: event!(Magnify), tracker: res!(StudioHoverTracker)) -> bool {
    let mut st = tracker.0.borrow_mut();
    let Some((gx, gy)) = st.map_local_pointer_to_guest(ev.local_x, ev.local_y, false) else {
        return false;
    };
    st.session.queue_input(InputEvent::Magnify {
        delta: ev.delta,
        x: gx,
        y: gy,
    });
    st.guest_input_pending = true;
    if st.session.is_asset_spatial() {
        st.eyedropper_dirty = true;
    }
    true
}

#[mirui::compose]
fn compose_dock_sep() -> Entity {
    ui! {
        View (width: 1, height: 14, bg_color: BORDER, shrink: Fixed::ZERO)
    }
}

#[mirui::compose]
fn compose_top_sep() -> Entity {
    ui! {
        View (width: 1, height: 14, bg_color: RULE, shrink: Fixed::ZERO)
    }
}

/// One clickable `#[preview]` tab inside the top 36px strip matching Web
/// Playground's `.mv-preview-tab` (active text tint, inline monospace size,
/// and flush 2px brand-blue bottom underline).
#[mirui::compose]
fn compose_preview_tab(tab: model!(PreviewTabItem), state: HostRef) -> Entity {
    let tab_tap = tab.clone();
    ui! {
        Column (
            height: TOP_STRIP_HEIGHT - 1,
            align: AlignItems::Stretch,
            justify: JustifyContent::SpaceBetween,
            shrink: Fixed::ZERO
        ) {
            StudioButton (
                tone: StudioButtonTone::Tab,
                hint_label: "Switch Preview",
                hint_key: "[ / ]",
                height: TOP_STRIP_HEIGHT - 3,
                padding: Padding::hv_px(8, 0),
                gap: 5,
                border_radius: 5,
                direction: FlexDirection::Row,
                align: AlignItems::Center,
                shrink: Fixed::ZERO
            ) {
                Text (
                    ${ tab.name().clone() },
                    text_color: ${ if tab.active() { PRIMARY_SOFT } else { MUTED } },
                    font_size: 11,
                    paragraph: label()
                )
                if ${ tab.active() } {
                    Text (
                        ${ tab.dim_label().clone() },
                        text_color: FAINT,
                        font_size: 9,
                        paragraph: label()
                    )
                }
            } on Tap {
                let idx = tab_tap.read(|t| t.index);
                push_action(&state, HudAction::SelectEntry(idx));
            }
            Row (
                width: Dimension::FULL,
                height: 2,
                padding: Padding::hv_px(4, 0),
                align: AlignItems::Stretch,
                shrink: Fixed::ZERO
            ) {
                View (
                    grow: Fixed::ONE,
                    height: 2,
                    border_radius: 1,
                    bg_color: ${ if tab.active() { ThemedColor::Token(PRIMARY) } else { CLEAR } }
                )
            }
        }
    }
}

/// Edge-to-edge 36px top preview strip (`.mv-preview-strip`) showing clickable
/// `#[preview]` tabs (or multi-asset pager + spec pill) on the left and status,
/// format, State sidebar toggle, and Snap CTA on the right.
#[mirui::compose]
fn compose_top_strip(hud: model!(PreviewHud), state: HostRef) -> Entity {
    let act_overview = Rc::clone(&state);
    let act_matrix = Rc::clone(&state);
    let act_prev = Rc::clone(&state);
    let act_next = Rc::clone(&state);
    let act_assets = Rc::clone(&state);
    let act_fmt = Rc::clone(&state);
    let act_models = Rc::clone(&state);
    let act_snap = Rc::clone(&state);
    ui! {
        Column (
            width: Dimension::FULL,
            height: TOP_STRIP_HEIGHT,
            align: AlignItems::Stretch,
            shrink: Fixed::ZERO
        ) {
            Row (
                width: Dimension::FULL,
                height: TOP_STRIP_HEIGHT - 1,
                padding: Padding::hv_px(10, 0),
                gap: 8,
                bg_color: CHROME,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                // Left: live status dot + clickable preview tabs (or asset navigator).
                Row (gap: 6, align: AlignItems::Center, grow: Fixed::ONE, clip_children: true) {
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
                    if ${ hud.use_inline_tabs() } {
                        Row (gap: 2, align: AlignItems::Center, shrink: Fixed::ZERO) {
                            walk ${ hud.preview_tabs().entries() } with entry by entry.0 {
                                compose_preview_tab (entry.1, Rc::clone(&state))
                            }
                        }
                    } else {
                        Row (gap: 4, align: AlignItems::Center, shrink: Fixed::ZERO) {
                            if ${ hud.can_overview() } {
                                StudioButton (
                                    style: TOP_ACTION_BUTTON_STYLE,
                                    padding: Padding::hv_px(6, 0),
                                    tone: ${
                                        if hud.asset_overview() {
                                            StudioButtonTone::PrimaryActive
                                        } else {
                                            StudioButtonTone::Control
                                        }
                                    },
                                    hint_label: "All Assets Grid",
                                    hint_key: "A"
                                ) {
                                    Icon (
                                        path: ICON_OVERVIEW,
                                        color: ${ if hud.asset_overview() { PRIMARY_SOFT } else { MUTED } },
                                        size: Dimension::px(11)
                                    )
                                } on Tap { push_action(&act_overview, HudAction::ToggleAssetOverview); }
                            }
                            if ${ hud.has_multiple_entries() } {
                                Row (
                                    height: 24,
                                    padding: Padding::hv_px(2, 0),
                                    gap: 2,
                                    border_radius: 6,
                                    border: (RULE, 1),
                                    bg_color: PANEL,
                                    align: AlignItems::Center,
                                    shrink: Fixed::ZERO
                                ) {
                                    StudioButton (
                                        width: 20,
                                        height: 20,
                                        border_radius: 4,
                                        tone: StudioButtonTone::Ghost,
                                        hint_label: "Previous",
                                        hint_key: "←",
                                        direction: FlexDirection::Row,
                                        align: AlignItems::Center,
                                        justify: JustifyContent::Center,
                                        shrink: Fixed::ZERO
                                    ) {
                                        Icon (
                                            path: ICON_CHEVRON_LEFT,
                                            color: MUTED,
                                            size: Dimension::px(10)
                                        )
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
                                        Text (
                                            ${ hud.entry_index_badge().clone() },
                                            text_color: FAINT,
                                            font_size: 9,
                                            paragraph: label()
                                        )
                                    }
                                    StudioButton (
                                        width: 20,
                                        height: 20,
                                        border_radius: 4,
                                        tone: StudioButtonTone::Ghost,
                                        hint_label: "Next",
                                        hint_key: "→",
                                        direction: FlexDirection::Row,
                                        align: AlignItems::Center,
                                        justify: JustifyContent::Center,
                                        shrink: Fixed::ZERO
                                    ) {
                                        Icon (
                                            path: ICON_CHEVRON_RIGHT,
                                            color: MUTED,
                                            size: Dimension::px(10)
                                        )
                                    } on Tap { push_action(&act_next, HudAction::NextEntry); }
                                }
                            } else {
                                Text (
                                    ${ hud.entry_label().clone() },
                                    text_color: INK,
                                    font_size: 11,
                                    paragraph: label()
                                )
                            }
                            if ${ hud.viewing_assets() && !hud.asset_kind_badge().is_empty() } {
                                Row (
                                    height: 18,
                                    padding: Padding::hv_px(5, 0),
                                    border_radius: 4,
                                    border: (PRIMARY_BORDER, 1),
                                    bg_color: PRIMARY_BG,
                                    align: AlignItems::Center,
                                    shrink: Fixed::ZERO
                                ) {
                                    Text (
                                        ${ hud.asset_kind_badge().clone() },
                                        text_color: PRIMARY_SOFT,
                                        font_size: 8,
                                        paragraph: label()
                                    )
                                }
                                Text (
                                    ${ hud.asset_spec_label().clone() },
                                    text_color: MUTED,
                                    font_size: 10,
                                    paragraph: label()
                                )
                            }
                            if ${ !hud.viewing_assets() && !hud.size_label().is_empty() } {
                                Row (
                                    height: 20,
                                    padding: Padding::hv_px(6, 0),
                                    border_radius: 5,
                                    border: (RULE, 1),
                                    bg_color: PANEL,
                                    align: AlignItems::Center,
                                    shrink: Fixed::ZERO
                                ) {
                                    Text (
                                        ${ hud.size_label().clone() },
                                        text_color: MUTED,
                                        font_size: 9,
                                        paragraph: label()
                                    )
                                }
                            }
                        }
                    }
                    if ${ !hud.viewing_assets() && hud.has_multiple_entries() } {
                        StudioButton (
                            style: TOP_ACTION_BUTTON_STYLE,
                            padding: Padding::hv_px(6, 0),
                            tone: ${
                                if hud.preview_matrix_open() {
                                    StudioButtonTone::PrimaryActive
                                } else {
                                    StudioButtonTone::Control
                                }
                            },
                            hint_label: "Preview Matrix",
                            hint_key: "A"
                        ) {
                            Icon (
                                path: ICON_OVERVIEW,
                                color: ${ if hud.preview_matrix_open() { PRIMARY_SOFT } else { MUTED } },
                                size: Dimension::px(11)
                            )
                            Text (
                                ${ hud.preview_count_label().clone() },
                                text_color: ${ if hud.preview_matrix_open() { PRIMARY_SOFT } else { MUTED } },
                                font_size: 10,
                                paragraph: label()
                            )
                        } on Tap { push_action(&act_matrix, HudAction::TogglePreviewMatrix); }
                    }
                }

                // Right: eyedropper chip (when telemetry popover closed), Assets, Format, State sidebar, Snap CTA.
                Row (gap: 5, align: AlignItems::Center, shrink: Fixed::ZERO) {
                    if ${ hud.eyedropper_active() && !hud.inspector_open() } {
                        Row (style: TELEMETRY_CHIP_STYLE) {
                            View (
                                width: 9,
                                height: 9,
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
                                text_color: INK_SOFT,
                                font_size: 9,
                                paragraph: label()
                            )
                        }
                    }
                    if ${ hud.has_assets() } {
                        StudioButton (
                            style: TOP_ACTION_BUTTON_STYLE,
                            tone: ${
                                if hud.viewing_assets() {
                                    StudioButtonTone::PrimaryActive
                                } else {
                                    StudioButtonTone::Control
                                }
                            },
                            hint_label: "Bundle Assets",
                            hint_key: "F2"
                        ) {
                            Icon (
                                path: ICON_LAYERS,
                                color: ${ if hud.viewing_assets() { PRIMARY_SOFT } else { MUTED } },
                                size: Dimension::px(11)
                            )
                            Text (
                                "Assets",
                                text_color: ${ if hud.viewing_assets() { PRIMARY_SOFT } else { INK_SOFT } },
                                font_size: 10,
                                paragraph: label()
                            )
                        } on Tap { push_action(&act_assets, HudAction::ToggleAssets); }
                    }
                    StudioButton (
                        style: TOP_ACTION_BUTTON_STYLE,
                        tone: ${
                            if hud.is_rgb565() {
                                StudioButtonTone::InfoActive
                            } else {
                                StudioButtonTone::Control
                            }
                        },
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
                    if ${ !hud.viewing_assets() } {
                        StudioButton (
                            style: TOP_ACTION_BUTTON_STYLE,
                            tone: ${
                                if hud.models_open() {
                                    StudioButtonTone::PrimaryActive
                                } else {
                                    StudioButtonTone::Control
                                }
                            },
                            hint_label: "Live State",
                            hint_key: "S"
                        ) {
                            Icon (
                                path: ICON_MODELS,
                                color: ${ if hud.models_open() { PRIMARY_SOFT } else { MUTED } },
                                size: Dimension::px(11)
                            )
                            Text (
                                "State",
                                text_color: ${ if hud.models_open() { PRIMARY_SOFT } else { INK_SOFT } },
                                font_size: 10,
                                paragraph: label()
                            )
                            if ${ !hud.model_count_badge().is_empty() } {
                                Row (
                                    height: 15,
                                    padding: Padding::hv_px(4, 0),
                                    border_radius: 8,
                                    bg_color: PRIMARY_BG,
                                    align: AlignItems::Center,
                                    shrink: Fixed::ZERO
                                ) {
                                    Text (
                                        ${ hud.model_count_badge().clone() },
                                        text_color: PRIMARY_SOFT,
                                        font_size: 9,
                                        paragraph: label()
                                    )
                                }
                            }
                        } on Tap { push_action(&act_models, HudAction::ToggleModels); }
                    }
                    compose_top_sep ()
                    StudioButton (
                        style: TOP_ACTION_BUTTON_STYLE,
                        padding: Padding::hv_px(8, 0),
                        tone: StudioButtonTone::Accent,
                        hint_label: "Save PNG",
                        hint_key: "Cmd+S"
                    ) {
                        Icon (path: ICON_CAMERA, color: ON_PRIMARY, size: Dimension::px(11))
                        Text ("Snap", text_color: ON_PRIMARY, font_size: 10, paragraph: label())
                    } on Tap { push_action(&act_snap, HudAction::SaveSnapshot); }
                }
            }
            Row (width: Dimension::FULL, height: 1, bg_color: BORDER, shrink: Fixed::ZERO)
        }
    }
}

/// Top-left floating frosted hint / toast pill (`[IgnoreHitTest]`), mounted
/// only when a hover hint, flash notification, or extension stub notice exists.
#[mirui::compose]
fn compose_floating_hint(hud: model!(PreviewHud)) -> Entity {
    ui! {
        Row (
            id: "studio_floating_hint_bar",
            position: Position::Absolute,
            left: 0,
            top: 10,
            width: Dimension::FULL,
            height: 24,
            padding: Padding::hv_px(10, 0),
            align: AlignItems::Center
        ) [
            IgnoreHitTest,
        ] {
            if ${
                !hud.flash_note().is_empty() || !hud.hover_label().is_empty()
                    || !hud.stub_badge().is_empty()
            } {
                Row (
                    id: "studio_floating_hint_pill",
                    height: 24,
                    padding: Padding::hv_px(4, 0),
                    gap: 0,
                    border_radius: 8,
                    border_width: 1,
                    border_color: ${
                        if !hud.flash_note().is_empty() {
                            ThemedColor::Token(OK_BORDER)
                        } else if !hud.hover_label().is_empty() {
                            ThemedColor::Token(BORDER)
                        } else {
                            ThemedColor::Token(WARN_BORDER)
                        }
                    },
                    bg_color: ${
                        if !hud.flash_note().is_empty() {
                            ThemedColor::Token(OK_BG)
                        } else if !hud.hover_label().is_empty() {
                            ThemedColor::Token(DOCK_GLASS)
                        } else {
                            ThemedColor::Token(WARN_BG)
                        }
                    },
                    align: AlignItems::Center,
                    shrink: Fixed::ZERO
                ) [
                    IgnoreHitTest,
                    StudioElevation { strength: 1 },
                    BackgroundBlur::new(6),
                ] {
                    Row (
                        padding: Padding::hv_px(5, 0),
                        align: AlignItems::Center,
                        shrink: Fixed::ZERO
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
                    }
                    if ${ hud.flash_note().is_empty() && !hud.hover_key().is_empty() } {
                        Row (
                            height: 16,
                            min_width: 16,
                            padding: Padding::hv_px(4, 0),
                            border_radius: 4,
                            border: (BORDER, 1),
                            bg_color: KEYCAP,
                            align: AlignItems::Center,
                            justify: JustifyContent::Center,
                            shrink: Fixed::ZERO
                        ) [
                            IgnoreHitTest,
                        ] {
                            Text (
                                ${ hud.hover_key().clone() },
                                text_color: INK_SOFT,
                                font_size: 9,
                                paragraph: label()
                            )
                        }
                    }
                }
            }
        }
    }
}

/// Five-icon abstract form-factor picker matching Web `MirvmDevicePicker.vue`,
/// with a `DOCK_SLIDE` animated sliding active pill underneath the icons.
#[mirui::compose]
fn compose_device_picker(hud: model!(PreviewHud), state: HostRef) -> Entity {
    let act_free = Rc::clone(&state);
    let act_compact = Rc::clone(&state);
    let act_watch = Rc::clone(&state);
    let act_handheld = Rc::clone(&state);
    let act_bar = Rc::clone(&state);
    ui! {
        Row (style: SEG_GROUP_STYLE) {
            if ${ hud.picker_slider_visible() } {
                View (
                    position: Position::Absolute,
                    left: ${ hud.picker_slider_x() },
                    top: 2,
                    width: DOCK_KEY_WIDTH,
                    height: DOCK_KEY_HEIGHT,
                    border_radius: 5,
                    bg_color: ELEVATED,
                    border: (BORDER, 1),
                    animate: (left = DOCK_SLIDE)
                ) [
                    IgnoreHitTest,
                ]
            }
            StudioButton (
                style: DOCK_ICON_BUTTON_STYLE,
                tone: StudioButtonTone::DockItem,
                hint_label: "Free Size",
                hint_key: "L"
            ) {
                Icon (
                    path: ICON_FRAME_FREE,
                    color: ${ if hud.frame_kind() == StageFrameKind::Free { INK } else { MUTED } },
                    size: Dimension::px(13)
                )
            } on Tap { push_action(&act_free, HudAction::SelectFrame(StageFrameKind::Free)); }
            StudioButton (
                style: DOCK_ICON_BUTTON_STYLE,
                tone: StudioButtonTone::DockItem,
                hint_label: "Dev Module 128×128",
                hint_key: ""
            ) {
                Icon (
                    path: ICON_FRAME_COMPACT,
                    color: ${ if hud.frame_kind() == StageFrameKind::Compact { INK } else { MUTED } },
                    size: Dimension::px(13)
                )
            } on Tap { push_action(&act_compact, HudAction::SelectFrame(StageFrameKind::Compact)); }
            StudioButton (
                style: DOCK_ICON_BUTTON_STYLE,
                tone: StudioButtonTone::DockItem,
                hint_label: "Round Dial 240×240",
                hint_key: ""
            ) {
                Icon (
                    path: ICON_FRAME_WATCH,
                    color: ${ if hud.frame_kind() == StageFrameKind::Watch { INK } else { MUTED } },
                    size: Dimension::px(13)
                )
            } on Tap { push_action(&act_watch, HudAction::SelectFrame(StageFrameKind::Watch)); }
            StudioButton (
                style: DOCK_ICON_BUTTON_STYLE,
                tone: StudioButtonTone::DockItem,
                hint_label: "Handheld 320×240",
                hint_key: ""
            ) {
                Icon (
                    path: ICON_FRAME_HANDHELD,
                    color: ${ if hud.frame_kind() == StageFrameKind::Handheld { INK } else { MUTED } },
                    size: Dimension::px(13)
                )
            } on Tap { push_action(&act_handheld, HudAction::SelectFrame(StageFrameKind::Handheld)); }
            StudioButton (
                style: DOCK_ICON_BUTTON_STYLE,
                tone: StudioButtonTone::DockItem,
                hint_label: "Wide Bar 480×160",
                hint_key: ""
            ) {
                Icon (
                    path: ICON_FRAME_BAR,
                    color: ${ if hud.frame_kind() == StageFrameKind::Bar { INK } else { MUTED } },
                    size: Dimension::px(13)
                )
            } on Tap { push_action(&act_bar, HudAction::SelectFrame(StageFrameKind::Bar)); }
        }
    }
}

/// Floating frosted inspector/telemetry strip perched above the stage dock
/// when `I` is toggled (`id: "studio_inspector_popover"`).
#[mirui::compose]
fn compose_inspector_popover(hud: model!(PreviewHud), state: HostRef) -> Entity {
    let act_rot = Rc::clone(&state);
    let act_zout = Rc::clone(&state);
    let act_zin = Rc::clone(&state);
    let act_bg_chk = Rc::clone(&state);
    let act_bg_dark = Rc::clone(&state);
    let act_bg_light = Rc::clone(&state);
    let act_z_fit = Rc::clone(&state);
    let act_z_1 = Rc::clone(&state);
    let act_z_4 = Rc::clone(&state);
    let act_z_8 = Rc::clone(&state);
    ui! {
        Row (
            id: "studio_inspector_popover",
            height: 32,
            padding: Padding::hv_px(7, 4),
            gap: 5,
            border_radius: 10,
            border: (BORDER, 1),
            bg_color: DOCK_GLASS,
            align: AlignItems::Center,
            shrink: Fixed::ZERO
        ) [
            HitTarget,
            StudioElevation { strength: 1 },
            BackgroundBlur::new(8),
        ] {
            if ${ !hud.viewing_assets() } {
                Row (gap: 6, align: AlignItems::Center, shrink: Fixed::ZERO) {
                    Row (style: TELEMETRY_CHIP_STYLE) {
                        Text ("FRAME", text_color: FAINT, font_size: 8, paragraph: label())
                        Text (
                            ${ hud.render_time_label().clone() },
                            text_color: OK,
                            font_size: 10,
                            paragraph: label()
                        )
                    }
                    Row (style: TELEMETRY_CHIP_STYLE) {
                        Text ("RAM", text_color: FAINT, font_size: 8, paragraph: label())
                        Text (
                            ${ hud.fb_ram_label().clone() },
                            text_color: INFO_SOFT,
                            font_size: 10,
                            paragraph: label()
                        )
                    }
                    Row (style: TELEMETRY_CHIP_STYLE) {
                        View (
                            width: 9,
                            height: 9,
                            border_radius: 2,
                            border: (BORDER, 1),
                            shrink: Fixed::ZERO,
                            bg_color: ${
                                if hud.eyedropper_active() {
                                    ThemedColor::Raw(
                                        Color::rgb(hud.eyedropper_r(), hud.eyedropper_g(), hud.eyedropper_b()),
                                    )
                                } else {
                                    ThemedColor::Token(WELL)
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
                    if ${ hud.locked() } {
                        Row (gap: 6, align: AlignItems::Center, shrink: Fixed::ZERO) {
                            compose_dock_sep ()
                            Row (style: SEG_GROUP_STYLE) {
                                StudioButton (
                                    style: DOCK_ICON_BUTTON_STYLE,
                                    width: 22,
                                    height: 20,
                                    tone: StudioButtonTone::DockItem,
                                    hint_label: "Zoom Out",
                                    hint_key: "-"
                                ) {
                                    Icon (path: ICON_MINUS, color: MUTED, size: Dimension::px(10))
                                } on Tap { push_action(&act_zout, HudAction::ZoomOut); }
                                Row (
                                    min_width: 24,
                                    padding: Padding::hv_px(4, 0),
                                    align: AlignItems::Center,
                                    justify: JustifyContent::Center,
                                    shrink: Fixed::ZERO
                                ) {
                                    Text (
                                        ${ hud.scale_label().clone() },
                                        text_color: INK,
                                        font_size: 10,
                                        paragraph: label()
                                    )
                                }
                                StudioButton (
                                    style: DOCK_ICON_BUTTON_STYLE,
                                    width: 22,
                                    height: 20,
                                    tone: StudioButtonTone::DockItem,
                                    hint_label: "Zoom In",
                                    hint_key: "+"
                                ) {
                                    Icon (path: ICON_PLUS, color: MUTED, size: Dimension::px(10))
                                } on Tap { push_action(&act_zin, HudAction::ZoomIn); }
                            }
                            StudioButton (
                                style: COMPACT_BUTTON_STYLE,
                                padding: Padding::hv_px(6, 0),
                                tone: StudioButtonTone::Control,
                                hint_label: "Rotate W↔H",
                                hint_key: "O"
                            ) {
                                Icon (path: ICON_ROTATE, color: INK_SOFT, size: Dimension::px(11))
                            } on Tap { push_action(&act_rot, HudAction::RotateOrientation); }
                        }
                    }
                }
            } else {
                Row (gap: 6, align: AlignItems::Center, shrink: Fixed::ZERO) {
                    if ${ hud.asset_spatial() || hud.asset_overview() } {
                        Row (style: SEG_GROUP_STYLE) {
                            StudioButton (
                                style: COMPACT_BUTTON_STYLE,
                                height: 20,
                                tone: ${
                                    if hud.backdrop_label() == "Checker" {
                                        StudioButtonTone::DockActive
                                    } else {
                                        StudioButtonTone::DockItem
                                    }
                                },
                                hint_label: "Checker Backdrop",
                                hint_key: "B"
                            ) {
                                Text (
                                    "Checker",
                                    text_color: ${ if hud.backdrop_label() == "Checker" { INK } else { MUTED } },
                                    font_size: 9,
                                    paragraph: label()
                                )
                            } on Tap { push_action(&act_bg_chk, HudAction::SetBackdrop(AssetBackdrop::Checker)); }
                            StudioButton (
                                style: COMPACT_BUTTON_STYLE,
                                height: 20,
                                tone: ${
                                    if hud.backdrop_label() == "Dark" {
                                        StudioButtonTone::DockActive
                                    } else {
                                        StudioButtonTone::DockItem
                                    }
                                },
                                hint_label: "Dark Backdrop",
                                hint_key: "B"
                            ) {
                                Text (
                                    "Dark",
                                    text_color: ${ if hud.backdrop_label() == "Dark" { INK } else { MUTED } },
                                    font_size: 9,
                                    paragraph: label()
                                )
                            } on Tap { push_action(&act_bg_dark, HudAction::SetBackdrop(AssetBackdrop::Dark)); }
                            StudioButton (
                                style: COMPACT_BUTTON_STYLE,
                                height: 20,
                                tone: ${
                                    if hud.backdrop_label() == "Light" {
                                        StudioButtonTone::DockActive
                                    } else {
                                        StudioButtonTone::DockItem
                                    }
                                },
                                hint_label: "Light Backdrop",
                                hint_key: "B"
                            ) {
                                Text (
                                    "Light",
                                    text_color: ${ if hud.backdrop_label() == "Light" { INK } else { MUTED } },
                                    font_size: 9,
                                    paragraph: label()
                                )
                            } on Tap { push_action(&act_bg_light, HudAction::SetBackdrop(AssetBackdrop::Light)); }
                        }
                    }
                    if ${ hud.asset_spatial() } {
                        Row (style: SEG_GROUP_STYLE) {
                            StudioButton (
                                style: COMPACT_BUTTON_STYLE,
                                height: 20,
                                tone: ${
                                    if hud.asset_zoom_label().starts_with("Fit") {
                                        StudioButtonTone::DockActive
                                    } else {
                                        StudioButtonTone::DockItem
                                    }
                                },
                                hint_label: "Fit to Window",
                                hint_key: "0"
                            ) {
                                Text (
                                    "Fit",
                                    text_color: ${ if hud.asset_zoom_label().starts_with("Fit") { INK } else { MUTED } },
                                    font_size: 9,
                                    paragraph: label()
                                )
                            } on Tap { push_action(&act_z_fit, HudAction::ZoomResetFit); }
                            StudioButton (
                                style: COMPACT_BUTTON_STYLE,
                                height: 20,
                                tone: ${
                                    if hud.asset_zoom_label() == "1×" {
                                        StudioButtonTone::DockActive
                                    } else {
                                        StudioButtonTone::DockItem
                                    }
                                },
                                hint_label: "Actual Size 1:1",
                                hint_key: "1"
                            ) {
                                Text (
                                    "1×",
                                    text_color: ${ if hud.asset_zoom_label() == "1×" { INK } else { MUTED } },
                                    font_size: 9,
                                    paragraph: label()
                                )
                            } on Tap { push_action(&act_z_1, HudAction::ZoomActualSize); }
                            StudioButton (
                                style: COMPACT_BUTTON_STYLE,
                                height: 20,
                                tone: ${
                                    if hud.asset_zoom_label() == "4×" {
                                        StudioButtonTone::DockActive
                                    } else {
                                        StudioButtonTone::DockItem
                                    }
                                },
                                hint_label: "Zoom 4×",
                                hint_key: ""
                            ) {
                                Text (
                                    "4×",
                                    text_color: ${ if hud.asset_zoom_label() == "4×" { INK } else { MUTED } },
                                    font_size: 9,
                                    paragraph: label()
                                )
                            } on Tap { push_action(&act_z_4, HudAction::SetAssetZoom(4)); }
                            StudioButton (
                                style: COMPACT_BUTTON_STYLE,
                                height: 20,
                                tone: ${
                                    if hud.asset_zoom_label() == "8×" {
                                        StudioButtonTone::DockActive
                                    } else {
                                        StudioButtonTone::DockItem
                                    }
                                },
                                hint_label: "Zoom 8×",
                                hint_key: ""
                            ) {
                                Text (
                                    "8×",
                                    text_color: ${ if hud.asset_zoom_label() == "8×" { INK } else { MUTED } },
                                    font_size: 9,
                                    paragraph: label()
                                )
                            } on Tap { push_action(&act_z_8, HudAction::SetAssetZoom(8)); }
                        }
                    }
                }
            }
        }
    }
}

/// Floating frosted keyboard shortcuts cheatsheet (`id: "studio_help_popover"`),
/// hovering cleanly above the dock without shrinking or shifting the Guest canvas.
#[mirui::compose]
fn compose_shortcuts_popover() -> Entity {
    ui! {
        Row (
            id: "studio_help_popover",
            padding: Padding::hv_px(14, 10),
            gap: 20,
            border_radius: 11,
            border: (BORDER, 1),
            bg_color: DOCK_GLASS,
            align: AlignItems::FlexStart,
            shrink: Fixed::ZERO
        ) [
            HitTarget,
            StudioElevation { strength: 1 },
            BackgroundBlur::new(8),
        ] {
            Column (gap: 4, align: AlignItems::FlexStart, shrink: Fixed::ZERO) {
                Text ("VIEWPORT", text_color: FAINT, font_size: 9, paragraph: label())
                Text (
                    "L  Free / Lock   ·   O  Rotate",
                    text_color: INK_SOFT,
                    font_size: 10,
                    paragraph: label()
                )
                Text (
                    "Pinch / Wheel  Zoom   ·   0 / 1  Fit",
                    text_color: INK_SOFT,
                    font_size: 10,
                    paragraph: label()
                )
                Text (
                    "G  Pixel Grid   ·   B  Backdrop",
                    text_color: INK_SOFT,
                    font_size: 10,
                    paragraph: label()
                )
            }
            Column (gap: 4, align: AlignItems::FlexStart, shrink: Fixed::ZERO) {
                Text ("PLAYBACK", text_color: FAINT, font_size: 9, paragraph: label())
                Text (
                    "Space  Pause   ·   , / .  Step",
                    text_color: INK_SOFT,
                    font_size: 10,
                    paragraph: label()
                )
                Text (
                    "[ / ]  Switch   ·   A  Matrix / Grid",
                    text_color: INK_SOFT,
                    font_size: 10,
                    paragraph: label()
                )
                Text (
                    "T  Theme   ·   F  Format   ·   R  Reload",
                    text_color: INK_SOFT,
                    font_size: 10,
                    paragraph: label()
                )
            }
            Column (gap: 4, align: AlignItems::FlexStart, shrink: Fixed::ZERO) {
                Text ("STUDIO", text_color: FAINT, font_size: 9, paragraph: label())
                Text (
                    "S  State   ·   I  Telemetry   ·   ?  Keys",
                    text_color: INK_SOFT,
                    font_size: 10,
                    paragraph: label()
                )
                Text (
                    "F2  Assets   ·   Tab  Hide HUD",
                    text_color: INK_SOFT,
                    font_size: 10,
                    paragraph: label()
                )
                Text (
                    "Cmd/Ctrl+S  Save PNG",
                    text_color: INK_SOFT,
                    font_size: 10,
                    paragraph: label()
                )
            }
        }
    }
}

/// Icon-first floating frosted stage dock matching Web Playground's
/// `.mv-stage-dock` (`BackgroundBlur::new(8)`, `11px` radius, fixed-width
/// `26×24` segmented icon keys with zero layout shift).
#[mirui::compose]
fn compose_floating_stage_dock(hud: model!(PreviewHud), state: HostRef) -> Entity {
    let act_theme = Rc::clone(&state);
    let act_grid = Rc::clone(&state);
    let act_insp = Rc::clone(&state);
    let act_help = Rc::clone(&state);
    let act_pause = Rc::clone(&state);
    let act_step = Rc::clone(&state);
    let act_reload = Rc::clone(&state);
    let act_audio = Rc::clone(&state);
    let act_azout = Rc::clone(&state);
    let act_ztoggle = Rc::clone(&state);
    let act_azin = Rc::clone(&state);
    let act_bg = Rc::clone(&state);
    ui! {
        Row (
            id: "studio_stage_dock",
            height: DOCK_HEIGHT,
            padding: Padding::hv_px(5, 4),
            gap: 4,
            border_radius: 11,
            border: (BORDER, 1),
            bg_color: DOCK_GLASS,
            align: AlignItems::Center,
            shrink: Fixed::ZERO
        ) [
            HitTarget,
            StudioElevation { strength: 1 },
            BackgroundBlur::new(8),
        ] {
            if ${ !hud.viewing_assets() } {
                Row (gap: 5, align: AlignItems::Center, shrink: Fixed::ZERO) {
                    compose_device_picker (hud.clone(), Rc::clone(&state))
                    compose_dock_sep ()
                }
            } else {
                Row (gap: 5, align: AlignItems::Center, shrink: Fixed::ZERO) {
                    if ${ hud.asset_spatial() } {
                        Row (gap: 5, align: AlignItems::Center, shrink: Fixed::ZERO) {
                            Row (style: SEG_GROUP_STYLE) {
                                StudioButton (
                                    style: DOCK_ICON_BUTTON_STYLE,
                                    width: 22,
                                    tone: StudioButtonTone::DockItem,
                                    hint_label: "Zoom Out",
                                    hint_key: "-"
                                ) {
                                    Icon (path: ICON_MINUS, color: MUTED, size: Dimension::px(10))
                                } on Tap { push_action(&act_azout, HudAction::ZoomOut); }
                                StudioButton (
                                    height: DOCK_KEY_HEIGHT,
                                    padding: Padding::hv_px(6, 0),
                                    border_radius: 5,
                                    tone: ${
                                        if hud.asset_zoom_label().starts_with("Fit") {
                                            StudioButtonTone::DockItem
                                        } else {
                                            StudioButtonTone::DockActive
                                        }
                                    },
                                    hint_label: "Toggle Fit / 1:1",
                                    hint_key: "0 / 1",
                                    direction: FlexDirection::Row,
                                    align: AlignItems::Center,
                                    shrink: Fixed::ZERO
                                ) {
                                    Text (
                                        ${ hud.asset_zoom_label().clone() },
                                        text_color: ${ if hud.asset_zoom_label().starts_with("Fit") { INK_SOFT } else { INK } },
                                        font_size: 10,
                                        paragraph: label()
                                    )
                                } on Tap { push_action(&act_ztoggle, HudAction::ZoomToggleFitActual); }
                                StudioButton (
                                    style: DOCK_ICON_BUTTON_STYLE,
                                    width: 22,
                                    tone: StudioButtonTone::DockItem,
                                    hint_label: "Zoom In",
                                    hint_key: "+"
                                ) {
                                    Icon (path: ICON_PLUS, color: MUTED, size: Dimension::px(10))
                                } on Tap { push_action(&act_azin, HudAction::ZoomIn); }
                            }
                            compose_dock_sep ()
                        }
                    }
                }
            }

            // Standalone Preview Theme toggle (Moon / Sun, matches Web `.mv-dock-icon.standalone`).
            StudioButton (
                style: DOCK_ICON_BUTTON_STYLE,
                border_radius: 6,
                tone: ${
                    if hud.theme_dark() {
                        StudioButtonTone::DockItem
                    } else {
                        StudioButtonTone::WarnActive
                    }
                },
                hint_label: "Preview Theme",
                hint_key: "T"
            ) {
                Icon (
                    path: ${ if hud.theme_dark() { ICON_MOON } else { ICON_SUN } },
                    color: ${ if hud.theme_dark() { MUTED } else { WARN } },
                    size: Dimension::px(13)
                )
            } on Tap { push_action(&act_theme, HudAction::ToggleTheme); }
            compose_dock_sep ()

            // Inspect tools segmented group (Backdrop / Pixel Grid / Telemetry / Keys).
            Row (style: SEG_GROUP_STYLE) {
                if ${ hud.asset_spatial() || hud.asset_overview() } {
                    StudioButton (
                        style: DOCK_ICON_BUTTON_STYLE,
                        tone: ${
                            if hud.backdrop_label() != "Checker" {
                                StudioButtonTone::PrimaryActive
                            } else {
                                StudioButtonTone::DockItem
                            }
                        },
                        hint_label: "Cycle Backdrop",
                        hint_key: "B"
                    ) {
                        Icon (
                            path: ICON_BACKDROP,
                            color: ${ if hud.backdrop_label() != "Checker" { PRIMARY_SOFT } else { MUTED } },
                            size: Dimension::px(12)
                        )
                    } on Tap { push_action(&act_bg, HudAction::CycleBackdrop); }
                }
                if ${ !hud.viewing_assets() || hud.asset_spatial() } {
                    StudioButton (
                        style: DOCK_ICON_BUTTON_STYLE,
                        tone: ${
                            if hud.pixel_grid() {
                                StudioButtonTone::InfoActive
                            } else {
                                StudioButtonTone::DockItem
                            }
                        },
                        hint_label: "Pixel Grid",
                        hint_key: "G"
                    ) {
                        Icon (
                            path: ICON_GRID,
                            color: ${ if hud.pixel_grid() { INFO } else { MUTED } },
                            size: Dimension::px(12)
                        )
                    } on Tap { push_action(&act_grid, HudAction::TogglePixelGrid); }
                }
                StudioButton (
                    style: DOCK_ICON_BUTTON_STYLE,
                    tone: ${
                        if hud.inspector_open() {
                            StudioButtonTone::InfoActive
                        } else {
                            StudioButtonTone::DockItem
                        }
                    },
                    hint_label: "Telemetry & Options",
                    hint_key: "I"
                ) {
                    Icon (
                        path: ICON_INSPECTOR,
                        color: ${ if hud.inspector_open() { INFO } else { MUTED } },
                        size: Dimension::px(12)
                    )
                } on Tap { push_action(&act_insp, HudAction::ToggleInspector); }
                StudioButton (
                    style: DOCK_ICON_BUTTON_STYLE,
                    tone: ${
                        if hud.help_open() {
                            StudioButtonTone::PrimaryActive
                        } else {
                            StudioButtonTone::DockItem
                        }
                    },
                    hint_label: "Shortcuts",
                    hint_key: "?"
                ) {
                    Text (
                        "?",
                        text_color: ${ if hud.help_open() { PRIMARY_SOFT } else { MUTED } },
                        font_size: 11,
                        paragraph: label()
                    )
                } on Tap { push_action(&act_help, HudAction::ToggleHelp); }
            }
            compose_dock_sep ()

            // Playback, Reload & Audio segmented group.
            Row (style: SEG_GROUP_STYLE) {
                if ${ hud.is_animated() } {
                    StudioButton (
                        style: DOCK_ICON_BUTTON_STYLE,
                        tone: ${ if hud.paused() { StudioButtonTone::WarnActive } else { StudioButtonTone::DockItem } },
                        hint_label: "Play / Pause",
                        hint_key: "Space"
                    ) {
                        Icon (
                            path: ${ if hud.paused() { ICON_PLAY } else { ICON_PAUSE } },
                            color: ${ if hud.paused() { WARN } else { MUTED } },
                            size: Dimension::px(12)
                        )
                    } on Tap { push_action(&act_pause, HudAction::TogglePause); }
                    StudioButton (
                        style: DOCK_ICON_BUTTON_STYLE,
                        tone: StudioButtonTone::DockItem,
                        hint_label: "Step Frame",
                        hint_key: "."
                    ) {
                        Icon (path: ICON_STEP, color: MUTED, size: Dimension::px(12))
                    } on Tap { push_action(&act_step, HudAction::StepFrame); }
                }
                StudioButton (
                    style: DOCK_ICON_BUTTON_STYLE,
                    tone: StudioButtonTone::DockItem,
                    hint_label: "Reload",
                    hint_key: "R"
                ) {
                    Icon (path: ICON_REFRESH, color: MUTED, size: Dimension::px(12))
                } on Tap { push_action(&act_reload, HudAction::Reload); }
                if ${ !hud.viewing_assets() } {
                    StudioButton (
                        style: DOCK_ICON_BUTTON_STYLE,
                        tone: ${
                            if hud.audio_muted() {
                                StudioButtonTone::ErrorActive
                            } else {
                                StudioButtonTone::DockItem
                            }
                        },
                        hint_label: "Audio Mute",
                        hint_key: "M"
                    ) {
                        Icon (
                            path: ${ if hud.audio_muted() { ICON_VOLUME_OFF } else { ICON_VOLUME_ON } },
                            color: ${ if hud.audio_muted() { ERR } else { MUTED } },
                            size: Dimension::px(12)
                        )
                    } on Tap { push_action(&act_audio, HudAction::ToggleAudioMute); }
                }
            }
        }
    }
}

#[mirui::compose]
fn compose_diag_banner(hud: model!(PreviewHud), state: HostRef) -> Entity {
    ui! {
        Column (width: Dimension::FULL, align: AlignItems::Stretch, shrink: Fixed::ZERO) {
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
                Row (gap: 7, align: AlignItems::Center, grow: Fixed::ONE) {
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
                    height: 21,
                    padding: Padding::hv_px(8, 0),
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

/// One clickable `#[preview]` card inside the Preview Matrix overlay, matching
/// Web Playground's `.mv-matrix-card` (header with title + size/theme meta,
/// aspect-preserving offscreen thumbnail well, active primary accent border).
#[mirui::compose]
fn compose_preview_matrix_card(
    tile: model!(PreviewMatrixTileItem),
    hud: model!(PreviewHud),
    state: HostRef,
) -> Entity {
    let tile_tap = tile.clone();
    let thumb_state = Rc::clone(&state);
    ui! {
        StudioButton (
            width: ${ hud.matrix_card_width() },
            height: 192,
            padding: Padding::hv_px(10, 9),
            gap: 8,
            border_radius: 10,
            tone: ${ if tile.active() { StudioButtonTone::PrimaryActive } else { StudioButtonTone::Card } },
            hint_label: "Open Preview",
            hint_key: "Click",
            direction: FlexDirection::Column,
            align: AlignItems::Stretch,
            shrink: Fixed::ZERO
        ) {
            Row (
                width: Dimension::FULL,
                gap: 6,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween,
                shrink: Fixed::ZERO
            ) {
                Text (
                    ${ tile.name().clone() },
                    text_color: ${ if tile.active() { PRIMARY_SOFT } else { INK } },
                    font_size: 11,
                    grow: Fixed::ONE,
                    paragraph: label()
                )
                Text (
                    ${ tile.meta_label().clone() },
                    text_color: FAINT,
                    font_size: 9,
                    paragraph: label()
                )
            }
            PreviewTileThumbView (
                state: Some(thumb_state),
                index: ${ tile.index() },
                rev: ${ hud.matrix_rev() },
                width: Dimension::FULL,
                grow: Fixed::ONE
            )
        } on Tap {
            let idx = tile_tap.read(|t| t.index);
            push_action(&state, HudAction::SelectEntry(idx));
        }
    }
}

/// Multi-variant `#[preview]` Matrix panel (`id: "studio_preview_matrix"`)
/// laid directly over the drafting dot-grid stage, matching Web Playground's
/// `.mv-matrix-overlay`.
#[mirui::compose]
fn compose_preview_matrix(hud: model!(PreviewHud), state: HostRef) -> Entity {
    let act_close = Rc::clone(&state);
    ui! {
        Column (
            id: "studio_preview_matrix",
            position: Position::Absolute,
            left: 0,
            top: 0,
            width: Dimension::FULL,
            height: Dimension::FULL,
            align: AlignItems::Stretch
        ) [
            HitTarget,
        ] {
            Row (
                width: Dimension::FULL,
                height: 30,
                padding: Padding::hv_px(14, 0),
                gap: 8,
                bg_color: CHROME,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween,
                shrink: Fixed::ZERO
            ) {
                Row (gap: 7, align: AlignItems::Center, grow: Fixed::ONE) {
                    View (
                        width: 6,
                        height: 6,
                        border_radius: 3,
                        bg_color: PRIMARY,
                        shrink: Fixed::ZERO
                    )
                    Text (
                        ${ hud.matrix_basis_label().clone() },
                        text_color: MUTED,
                        font_size: 10,
                        paragraph: label()
                    )
                }
                StudioButton (
                    width: 22,
                    height: 22,
                    border_radius: 5,
                    tone: StudioButtonTone::Ghost,
                    hint_label: "Close Matrix",
                    hint_key: "Esc",
                    direction: FlexDirection::Row,
                    align: AlignItems::Center,
                    justify: JustifyContent::Center,
                    shrink: Fixed::ZERO
                ) {
                    Icon (path: ICON_CLOSE_MINI, color: MUTED, size: Dimension::px(9))
                } on Tap { push_action(&act_close, HudAction::TogglePreviewMatrix); }
            }
            Row (width: Dimension::FULL, height: 1, bg_color: RULE, shrink: Fixed::ZERO)
            Scroll (width: Dimension::FULL, grow: Fixed::ONE, clip_children: true) [
                ScrollConfig {
                    direction: ScrollAxis::Vertical,
                    ..Default::default()
                },
            ] {
                Row (
                    width: Dimension::FULL,
                    padding: Padding::px(14),
                    row_gap: 12,
                    column_gap: 12,
                    wrap: FlexWrap::Wrap,
                    align: AlignItems::FlexStart
                ) {
                    walk ${ hud.matrix_tiles().entries() } with entry by entry.0 {
                        compose_preview_matrix_card (entry.1, hud.clone(), Rc::clone(&state))
                    }
                }
            }
        }
    }
}

/// Top-level Web-Playground-parity Studio host composition:
/// full-width `36px` top preview strip over a full-width drafting dot-grid
/// stage, with the floating frosted dock/popovers and right-docked `SNAPPY`
/// Live State drawer layered cleanly in an overlay row so toggling `State`
/// never reflows the top strip or invalidates the full stage canvas.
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
            align: AlignItems::Stretch
        ) {
            if ${ hud.hud_visible() } {
                compose_top_strip (hud.clone(), Rc::clone(&state))
            }
            StageDotGridView (
                state: Some(Rc::clone(&state)),
                bezel_alpha: ${ hud.stage_grid_alpha() },
                animate: (bezel_alpha = STAGE_MORPH),
                width: Dimension::FULL,
                grow: Fixed::ONE,
                clip_children: true
            ) {
                Row (
                    width: Dimension::FULL,
                    height: Dimension::FULL,
                    align: AlignItems::Stretch
                ) {
                    Column (
                        grow: Fixed::ONE,
                        height: Dimension::FULL,
                        clip_children: true,
                        align: AlignItems::Stretch
                    ) {
                        if ${ !hud.preview_matrix_open() } {
                            StageBezelView (
                                id: "studio_stage_bezel",
                                state: Some(Rc::clone(&state)),
                                frame_kind: ${ hud.frame_kind() },
                                bezel_alpha: ${ hud.stage_bezel_alpha() },
                                pad_l: ${ hud.stage_pad_l() },
                                pad_t: ${ hud.stage_pad_t() },
                                pad_r: ${ hud.stage_pad_r() },
                                pad_b: ${ hud.stage_pad_b() },
                                inset_l: ${ hud.stage_inset_l() },
                                inset_t: ${ hud.stage_inset_t() },
                                inset_r: ${ hud.stage_inset_r() },
                                inset_b: ${ hud.stage_inset_b() },
                                shell_radius: ${ hud.stage_shell_radius() },
                                screen_radius: ${ hud.stage_screen_radius() },
                                ring_w: ${ hud.stage_ring_w() },
                                shell_alpha: ${ hud.stage_shell_alpha() },
                                free_alpha: ${ hud.stage_free_alpha() },
                                custom_ticks_alpha: ${ hud.stage_custom_ticks_alpha() },
                                pcb_t: ${ hud.stage_pcb_t() },
                                lip_alpha: ${ hud.stage_lip_alpha() },
                                compact_alpha: ${ hud.stage_compact_alpha() },
                                watch_alpha: ${ hud.stage_watch_alpha() },
                                handheld_alpha: ${ hud.stage_handheld_alpha() },
                                bar_alpha: ${ hud.stage_bar_alpha() },
                                position: Position::Absolute,
                                left: ${ hud.stage_vis_x() - hud.stage_pad_l() },
                                top: ${ hud.stage_vis_y() - hud.stage_pad_t() },
                                width: ${ hud.stage_vis_w() + hud.stage_pad_l() + hud.stage_pad_r() },
                                height: ${ hud.stage_vis_h() + hud.stage_pad_t() + hud.stage_pad_b() },
                                animate: (
                                    left = STAGE_MORPH,
                                    top = STAGE_MORPH,
                                    width = STAGE_MORPH,
                                    height = STAGE_MORPH,
                                    bezel_alpha = STAGE_MORPH,
                                    pad_l = STAGE_MORPH,
                                    pad_t = STAGE_MORPH,
                                    pad_r = STAGE_MORPH,
                                    pad_b = STAGE_MORPH,
                                    inset_l = STAGE_MORPH,
                                    inset_t = STAGE_MORPH,
                                    inset_r = STAGE_MORPH,
                                    inset_b = STAGE_MORPH,
                                    shell_radius = STAGE_MORPH,
                                    screen_radius = STAGE_MORPH,
                                    ring_w = STAGE_MORPH,
                                    shell_alpha = STAGE_MORPH,
                                    free_alpha = STAGE_MORPH,
                                    custom_ticks_alpha = STAGE_MORPH,
                                    pcb_t = STAGE_MORPH,
                                    lip_alpha = STAGE_MORPH,
                                    compact_alpha = FITTINGS_FADE,
                                    watch_alpha = FITTINGS_FADE,
                                    handheld_alpha = FITTINGS_FADE,
                                    bar_alpha = FITTINGS_FADE,
                                )
                            )
                            GuestViewportView (
                                id: "studio_guest_viewport",
                                state: Some(Rc::clone(&state)),
                                rev: ${ hud.frame_rev() },
                                pixel_grid: ${ hud.pixel_grid() },
                                screen_radius: ${ hud.stage_screen_radius() },
                                position: Position::Absolute,
                                left: ${ hud.stage_vis_x() },
                                top: ${ hud.stage_vis_y() },
                                width: ${ hud.stage_vis_w() },
                                height: ${ hud.stage_vis_h() },
                                animate: (
                                    left = STAGE_MORPH,
                                    top = STAGE_MORPH,
                                    width = STAGE_MORPH,
                                    height = STAGE_MORPH,
                                    screen_radius = STAGE_MORPH,
                                )
                            )
                                on SizeChanged(guest_viewport_size_changed::callback())
                                on PointerDown(guest_viewport_pointer_down::callback())
                                on PointerMove(guest_viewport_pointer_move::callback())
                                on PointerUp(guest_viewport_pointer_up::callback())
                                on PointerCancel(guest_viewport_pointer_cancel::callback())
                                on HoverChanged(guest_viewport_hover_changed::callback())
                                on Wheel(guest_viewport_wheel::callback())
                                on Magnify(guest_viewport_magnify::callback())
                        }
                        if ${ hud.preview_matrix_open() } {
                            compose_preview_matrix (hud.clone(), Rc::clone(&state))
                        }
                        compose_floating_hint (hud.clone())
                        if ${ hud.hud_visible() && !hud.preview_matrix_open() } {
                            Column (
                                position: Position::Absolute,
                                left: 0,
                                top: 0,
                                width: Dimension::FULL,
                                height: Dimension::FULL,
                                padding: Padding::hv_px(12, DOCK_BOTTOM_MARGIN),
                                gap: 8,
                                justify: JustifyContent::FlexEnd,
                                align: AlignItems::Center
                            ) [
                                IgnoreHitTest,
                            ] {
                                if ${ hud.help_open() } {
                                    compose_shortcuts_popover ()
                                }
                                if ${ hud.inspector_open() } {
                                    compose_inspector_popover (hud.clone(), Rc::clone(&state))
                                }
                                compose_floating_stage_dock (hud.clone(), Rc::clone(&state))
                            }
                        }
                    }
                    Row (
                        id: "studio_models_sidebar_wrap",
                        width: ${
                            Dimension::px(
                                if hud.hud_visible() && hud.models_open() { MODELS_PANEL_WIDTH + 1 } else { 0 },
                            )
                        },
                        height: Dimension::FULL,
                        clip_children: true,
                        align: AlignItems::Stretch,
                        shrink: Fixed::ZERO,
                        animate: (width = SIDEBAR_SLIDE)
                    ) [
                        HitTarget,
                    ] {
                        compose_models_sidebar (models.clone(), Rc::clone(&state))
                    }
                }
            }
            if ${ !hud.diag_summary().is_empty() } {
                compose_diag_banner (hud.clone(), Rc::clone(&state))
            }
        }
    }
}
