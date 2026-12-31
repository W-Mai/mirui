//! Interactive Studio button widget (`StudioButton`), lightweight floating
//! elevation shadow (`StudioElevation`), and `studio_hover_sync_system`.
//!
//! Styled directly after Web Playground's flat Geist/linear aesthetic: crisp
//! `1px` borders, soft `--site-hover` washes, subtle tinted active states, and
//! zero glossy specular bars.

use std::cell::RefCell;
use std::rc::Rc;

use mirui::input::event::focus::FocusState;
use mirui::render::command::DrawCommand;
use mirui::surface::DisplayInfo;
use mirui::types::{Color, Dimension, Fixed, Rect};
use mirui::ui::theme::{ColorToken, Theme, WidgetState};
use mirui::ui::widgets::{TextEditing, TextSelection};
use mirui::ui::{ComputedRect, HitTarget, InteractionFeedback, InteractionState, NamedId, Style};

use super::explode3d::{Explode3DView, union_local_rect};
use super::stage::{GuestViewportView, snap_stage_rect};
use super::state::{PreviewHudHandle, SharedHostState};
use super::style::{
    BORDER, CHROME, ELEVATED, ERR, HOVER_WASH, INFO, INK, PANEL, PRIMARY, RULE, SHADOW, WARN, WELL,
    studio_theme_for,
};

/// Visual tone for [`StudioButton`], deriving idle / hover / pressed fill and
/// hairline border directly from active [`Theme`] tokens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum StudioButtonTone {
    #[default]
    Ghost,
    /// Full-height tab button inside the top 36px preview strip (borderless).
    Tab,
    /// Fixed-size icon key inside a floating dock segmented group.
    DockItem,
    /// Raised active icon key inside the floating dock (`.mv-dock-icon.active`).
    DockActive,
    /// Borderless rounded highlight for inline row toggles inside cards or lists.
    RowGhost,
    /// Borderless icon action with danger-tinted hover/press (e.g. remove row).
    DangerGhost,
    /// Elevated full-width collapsible card (e.g. model root header).
    Card,
    /// Recessed full-width collapsible row (e.g. child model / item section).
    SubtleCard,
    /// Bordered chrome control button (steppers, toggle pills, secondary actions).
    Control,
    /// Sunken editable value pill (numeric, text, color, enum readout).
    Field,
    PrimaryActive,
    InfoActive,
    WarnActive,
    ErrorActive,
    Accent,
    Danger,
}

/// Custom miruistic Studio control component that automatically opts into
/// `mirui`'s native `hover_system` and `press_system` via `InteractionFeedback`.
#[mirui::component]
#[derive(Default)]
pub(crate) struct StudioButton {
    #[property]
    pub(crate) tone: StudioButtonTone,
    #[property]
    pub(crate) hint_label: &'static str,
    #[property]
    pub(crate) hint_key: &'static str,
}

#[mirui::event]
fn studio_button_attach(entity: entity!(), buttons: query!(StudioButton), commands: commands!()) {
    if buttons.get(entity).is_none() {
        return;
    }
    commands.insert(entity, HitTarget);
    commands.insert(entity, InteractionFeedback);
    commands.insert(
        entity,
        mirui::ui::HoverCursor(mirui::surface::CursorIcon::Pointer),
    );
}

/// Zero-allocation ambient drop shadow drawn at `priority = 35` (before
/// `BackgroundBlur` at `45` and `Style` at `50`) for floating frosted pills
/// and popovers.
#[mirui::component]
#[derive(Clone, Copy, Debug)]
pub(crate) struct StudioElevation {
    #[property]
    pub(crate) strength: u8,
}

impl Default for StudioElevation {
    fn default() -> Self {
        Self { strength: 1 }
    }
}

#[mirui::view(component = StudioElevation, name = "StudioElevation", priority = 35)]
pub(crate) fn studio_elevation_view(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    if comp.strength == 0 {
        return;
    }
    let rect = paint.rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let radius = paint.style().border_radius;
    let shadow = theme.resolve(SHADOW);
    let transform = paint.transform();
    let quad = paint.quad();
    let is_dark = theme.resolve(CHROME).r < 128;
    let (o1, o2, o3) = if is_dark {
        (16u8, 28u8, 44u8)
    } else {
        (4u8, 6u8, 10u8)
    };
    let scale = |v: u8| -> u8 { (u16::from(v) * u16::from(comp.strength.min(2))).min(255) as u8 };
    // Stay strictly within `BackgroundBlur::new(6)`'s `6px` visual-bounds inflation
    // (max reach: 2px top, 4px sides, 6px bottom) so floating frosted pills clear
    // their drop shadow cleanly on hide/resize without heavy concentric rings.
    for (spread, dy, opa) in [(4, 2, o1), (2, 1, o2), (1, 1, o3)] {
        let s = Fixed::from_int(spread);
        let area = Rect::new(
            rect.x - s,
            rect.y - s + Fixed::from_int(dy),
            rect.w + s * Fixed::from_int(2),
            rect.h + s * Fixed::from_int(2),
        );
        if area.intersect(&paint.clip()).is_some() {
            paint.draw(&DrawCommand::Fill {
                area,
                transform,
                quad,
                color: shadow,
                radius: radius + s,
                opa: scale(opa),
            });
        }
    }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    a.blend_with(b, Fixed::from_f32(t))
}

fn active_tone_colors(
    theme: &Theme,
    accent_token: ColorToken,
    state: WidgetState,
) -> (Option<Color>, Option<Color>) {
    let chrome = theme.resolve(CHROME);
    let outline = theme.resolve(BORDER);
    let accent = theme.resolve(accent_token);
    let is_dark = chrome.r < 128;
    match state {
        WidgetState::Hovered => (
            Some(mix(chrome, accent, if is_dark { 0.22 } else { 0.15 })),
            Some(mix(outline, accent, 0.58)),
        ),
        WidgetState::Pressed => (
            Some(mix(chrome, accent, if is_dark { 0.28 } else { 0.20 })),
            Some(mix(outline, accent, 0.72)),
        ),
        _ => (
            Some(mix(chrome, accent, if is_dark { 0.15 } else { 0.10 })),
            Some(mix(outline, accent, 0.45)),
        ),
    }
}

#[mirui::view(
    component = StudioButton,
    name = "StudioButton",
    priority = 40,
    attach = studio_button_attach::callback()
)]
pub(crate) fn studio_button_view(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    let state = paint.state();
    let chrome = theme.resolve(CHROME);
    let panel = theme.resolve(PANEL);
    let well = theme.resolve(WELL);
    let elevated = theme.resolve(ELEVATED);
    let hover = theme.resolve(HOVER_WASH);
    let ink = theme.resolve(INK);
    let outline = theme.resolve(BORDER);
    let rule = theme.resolve(RULE);
    let primary = theme.resolve(PRIMARY);
    let err = theme.resolve(ERR);
    let is_dark = chrome.r < 128;

    let (fill, border) = match (comp.tone, state) {
        (StudioButtonTone::Ghost | StudioButtonTone::DockItem, WidgetState::Hovered) => {
            (Some(hover), None)
        }
        (StudioButtonTone::Ghost | StudioButtonTone::DockItem, WidgetState::Pressed) => (
            Some(Color::rgba(
                hover.r,
                hover.g,
                hover.b,
                hover.a.saturating_mul(2).min(48),
            )),
            None,
        ),
        (StudioButtonTone::Ghost | StudioButtonTone::DockItem, _) => (None, None),

        (StudioButtonTone::Tab, WidgetState::Hovered) => (Some(hover), None),
        (StudioButtonTone::Tab, WidgetState::Pressed) => (
            Some(Color::rgba(
                hover.r,
                hover.g,
                hover.b,
                hover.a.saturating_mul(2).min(44),
            )),
            None,
        ),
        (StudioButtonTone::Tab, _) => (None, None),

        (StudioButtonTone::DockActive, WidgetState::Hovered) => {
            (Some(mix(elevated, ink, 0.05)), Some(outline))
        }
        (StudioButtonTone::DockActive, WidgetState::Pressed) => {
            (Some(mix(elevated, well, 0.12)), Some(outline))
        }
        (StudioButtonTone::DockActive, _) => (Some(elevated), Some(rule)),

        (StudioButtonTone::RowGhost, WidgetState::Hovered) => (Some(hover), None),
        (StudioButtonTone::RowGhost, WidgetState::Pressed) => {
            (Some(mix(panel, primary, 0.14)), None)
        }
        (StudioButtonTone::RowGhost, _) => (None, None),

        (StudioButtonTone::DangerGhost, WidgetState::Hovered) => {
            (Some(mix(chrome, err, 0.16)), Some(mix(outline, err, 0.45)))
        }
        (StudioButtonTone::DangerGhost, WidgetState::Pressed) => {
            (Some(mix(chrome, err, 0.24)), Some(mix(outline, err, 0.65)))
        }
        (StudioButtonTone::DangerGhost, _) => (None, None),

        (StudioButtonTone::Card, WidgetState::Hovered) => {
            (Some(mix(panel, ink, 0.04)), Some(mix(outline, ink, 0.18)))
        }
        (StudioButtonTone::Card, WidgetState::Pressed) => (
            Some(mix(panel, primary, 0.10)),
            Some(mix(outline, primary, 0.45)),
        ),
        (StudioButtonTone::Card, _) => (Some(panel), Some(outline)),

        (StudioButtonTone::SubtleCard, WidgetState::Hovered) => {
            (Some(mix(chrome, ink, 0.04)), Some(mix(outline, ink, 0.16)))
        }
        (StudioButtonTone::SubtleCard, WidgetState::Pressed) => (
            Some(mix(chrome, primary, 0.10)),
            Some(mix(outline, primary, 0.45)),
        ),
        (StudioButtonTone::SubtleCard, _) => (Some(chrome), Some(rule)),

        (StudioButtonTone::Control, WidgetState::Hovered) => (
            Some(mix(chrome, ink, if is_dark { 0.06 } else { 0.04 })),
            Some(mix(outline, ink, 0.18)),
        ),
        (StudioButtonTone::Control, WidgetState::Pressed) => (
            Some(mix(chrome, primary, 0.10)),
            Some(mix(outline, primary, 0.45)),
        ),
        (StudioButtonTone::Control, _) => (Some(chrome), Some(outline)),

        (StudioButtonTone::Field, WidgetState::Hovered) => (
            Some(mix(chrome, ink, 0.03)),
            Some(mix(outline, primary, 0.42)),
        ),
        (StudioButtonTone::Field, WidgetState::Pressed) => (
            Some(mix(chrome, primary, 0.08)),
            Some(mix(outline, primary, 0.60)),
        ),
        (StudioButtonTone::Field, _) => (Some(chrome), Some(outline)),

        (StudioButtonTone::PrimaryActive, st) => active_tone_colors(&theme, PRIMARY, st),
        (StudioButtonTone::InfoActive, st) => active_tone_colors(&theme, INFO, st),
        (StudioButtonTone::WarnActive, st) => active_tone_colors(&theme, WARN, st),
        (StudioButtonTone::ErrorActive, st) => active_tone_colors(&theme, ERR, st),

        (StudioButtonTone::Accent, WidgetState::Hovered) => (
            Some(mix(primary, ink, if is_dark { 0.10 } else { 0.06 })),
            Some(primary),
        ),
        (StudioButtonTone::Accent, WidgetState::Pressed) => {
            (Some(mix(primary, well, 0.18)), Some(primary))
        }
        (StudioButtonTone::Accent, _) => (Some(primary), Some(primary)),

        (StudioButtonTone::Danger, WidgetState::Hovered) => {
            (Some(mix(chrome, err, 0.24)), Some(mix(outline, err, 0.62)))
        }
        (StudioButtonTone::Danger, WidgetState::Pressed) => {
            (Some(mix(chrome, err, 0.32)), Some(mix(outline, err, 0.78)))
        }
        (StudioButtonTone::Danger, _) => {
            (Some(mix(chrome, err, 0.16)), Some(mix(outline, err, 0.48)))
        }
    };

    let rect = paint.rect();
    let radius = paint.style().border_radius;
    if let Some(bg) = fill {
        paint.draw(&DrawCommand::Fill {
            area: rect,
            transform: paint.transform(),
            quad: paint.quad(),
            color: bg,
            radius,
            opa: 255,
        });
    }
    if let Some(bc) = border {
        paint.draw(&DrawCommand::Border {
            area: rect,
            transform: paint.transform(),
            quad: paint.quad(),
            color: bc,
            width: Fixed::ONE,
            radius,
            opa: 255,
        });
    }
    if fill.is_some() {
        paint.set_background_handled(true);
    }
}

/// Resource holding [`SharedHostState`] so Studio systems and event callbacks
/// observe native UI state without low-level ECS access.
pub(crate) struct StudioHoverTracker(pub(crate) Rc<RefCell<SharedHostState>>);

/// Resource holding the Host [`PreviewHudHandle`] so [`studio_host_flush_system`]
/// flushes coalesced Guest damage and HUD updates before render.
pub(crate) struct StudioHostFlushSlot(pub(crate) PreviewHudHandle);

#[mirui::system]
pub(crate) fn studio_hover_sync_system(
    tracker: res!(StudioHoverTracker),
    focus: res!(mut FocusState),
    buttons: query!(StudioButton, InteractionState),
    named: query!(Entity, NamedId, mut TextEditing),
    commands: commands!(),
) {
    let mut active_hint: Option<(&'static str, &'static str)> = None;
    let mut any_interactive = false;
    for (button, state) in buttons {
        if matches!(state, InteractionState::Hovered | InteractionState::Pressed) {
            any_interactive = true;
            if !button.hint_label.is_empty() {
                active_hint = Some((button.hint_label, button.hint_key));
                break;
            }
        }
    }
    let mut st = tracker.0.borrow_mut();
    st.cursor_pointer = any_interactive;
    if st.hovered_hint != active_hint {
        st.hovered_hint = active_hint;
        st.hover_dirty = true;
    }
    let wanted_theme = st.session.theme();
    if st.applied_host_theme != wanted_theme {
        st.applied_host_theme = wanted_theme;
        commands.set_theme(studio_theme_for(wanted_theme));
    }
    if st.clear_editor_focus {
        focus.focused = None;
        st.clear_editor_focus = false;
    }
    if st.request_editor_focus {
        for (entity, id, mut editing) in named {
            if id.as_str() == "studio_model_editor_input" {
                let end = editing.len();
                let _ = editing.set_selection(TextSelection {
                    anchor: end,
                    cursor: end,
                });
                focus.focused = Some(entity);
                st.request_editor_focus = false;
                break;
            }
        }
    }
}

#[mirui::system(order = PreRender)]
pub(crate) fn studio_host_flush_system(
    tracker: res!(StudioHoverTracker),
    hud_slot: res!(mut StudioHostFlushSlot),
    display: res!(DisplayInfo),
    clock: res!(mirui::ecs::MonoClock),
    viewports: query!(Entity, GuestViewportView, Style, ComputedRect),
    explode_views: query!(Entity, Explode3DView, ComputedRect),
    commands: commands!(),
) {
    let mut st = tracker.0.borrow_mut();
    st.tick_explode3d_clock(clock.now_ns());
    let display_size = (display.width, display.height);
    let pending = st.flush_guest_and_hud_to_host(display_size, &mut hud_slot.0);

    let vp = if !st.preview_matrix_open {
        let found = viewports
            .into_iter()
            .next()
            .map(|(entity, view, style, rect)| {
                let local = match (
                    style.layout.left,
                    style.layout.top,
                    style.layout.width,
                    style.layout.height,
                ) {
                    (Dimension::Px(x), Dimension::Px(y), Dimension::Px(w), Dimension::Px(h))
                        if w > Fixed::ZERO && h > Fixed::ZERO =>
                    {
                        Some(Rect::new(x, y, w, h))
                    }
                    _ => None,
                };
                (entity, rect.0, local, view.screen_radius)
            });
        if let Some((_, rect, local, screen_radius)) = found {
            st.guest_rect = snap_stage_rect(rect);
            st.live_guest_local_rect = local;
            st.live_screen_radius = screen_radius;
        } else {
            st.live_guest_local_rect = None;
        }
        found.map(|(e, r, _, _)| (e, r))
    } else {
        st.live_guest_local_rect = None;
        None
    };

    if pending.explode_dirty {
        if let Some((explode_entity, _, rect)) = explode_views.into_iter().next() {
            let vw = if rect.0.w > Fixed::ZERO {
                rect.0.w.to_f32()
            } else {
                f32::from(st.stage_size.0.max(1))
            };
            let vh = if rect.0.h > Fixed::ZERO {
                rect.0.h.to_f32()
            } else {
                f32::from(st.stage_size.1.max(1))
            };
            let (lw, lh) = st.session.logical_size();
            let cur = st
                .explode3d
                .compute_local_bounds(st.session.inspect_nodes(), vw, vh, lw, lh);
            let dirty = match st.explode3d.last_painted_bounds {
                Some(prev) => union_local_rect(prev, cur),
                None => cur,
            };
            st.explode3d.last_painted_bounds = Some(cur);
            if dirty.w > Fixed::ZERO && dirty.h > Fixed::ZERO {
                commands.invalidate_local_rect(explode_entity, dirty);
            }
        }
    } else if pending.guest_frame_in_3d
        && let Some((explode_entity, _, rect)) = explode_views.into_iter().next()
    {
        let vw = if rect.0.w > Fixed::ZERO {
            rect.0.w.to_f32()
        } else {
            f32::from(st.stage_size.0.max(1))
        };
        let vh = if rect.0.h > Fixed::ZERO {
            rect.0.h.to_f32()
        } else {
            f32::from(st.stage_size.1.max(1))
        };
        let (lw, lh) = st.session.logical_size();
        if let Some(base_rect) =
            st.explode3d
                .compute_base_local_bounds(st.session.inspect_nodes(), vw, vh, lw, lh)
            && base_rect.w > Fixed::ZERO
            && base_rect.h > Fixed::ZERO
        {
            commands.invalidate_local_rect(explode_entity, base_rect);
        }
    } else if let Some(damage) = pending.guest_damage {
        if let Some((vp_entity, _)) = vp
            && let Some(local_rect) = st.guest_damage_to_local_rect(damage)
        {
            commands.invalidate_local_rect(vp_entity, local_rect);
        } else {
            hud_slot.0.bump_frame();
        }
    }
}
