//! Interactive Studio button widget (`StudioBtn`) with native
//! `InteractionFeedback` hover/press states derived directly from `res!(Theme)`
//! (`ColorToken`), plus `studio_hover_sync_system`.

use std::cell::RefCell;
use std::rc::Rc;

use mirui::input::event::focus::FocusState;
use mirui::render::command::DrawCommand;
use mirui::types::{Color, Fixed, Rect};
use mirui::ui::theme::{ColorToken, Theme, WidgetState};
use mirui::ui::widgets::{TextEditing, TextSelection};
use mirui::ui::{HitTarget, InteractionFeedback, InteractionState, NamedId};

use super::state::SharedHostState;
use super::style::{BORDER, CANVAS, CHROME, ELEVATED, ERR, INFO, INK, PRIMARY, WARN, WELL};

/// Visual tone for [`StudioBtn`], deriving idle / hover / pressed fill,
/// hairline border, and specular top rim directly from active [`Theme`] tokens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum StudioBtnTone {
    #[default]
    Ghost,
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
pub(crate) struct StudioBtn {
    #[property]
    pub(crate) tone: StudioBtnTone,
    #[property]
    pub(crate) hint_label: &'static str,
    #[property]
    pub(crate) hint_key: &'static str,
}

#[mirui::event]
fn studio_btn_attach(entity: entity!(), btns: query!(StudioBtn), commands: commands!()) {
    if btns.get(entity).is_none() {
        return;
    }
    commands.insert(entity, HitTarget);
    commands.insert(entity, InteractionFeedback);
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    a.blend_with(b, Fixed::from_f32(t))
}

fn active_tone_colors(
    theme: &Theme,
    accent_token: ColorToken,
    state: WidgetState,
) -> (Option<Color>, Option<Color>, Option<Color>) {
    let surface = theme.resolve(CANVAS);
    let chrome = theme.resolve(CHROME);
    let ink = theme.resolve(INK);
    let outline = theme.resolve(BORDER);
    let accent = theme.resolve(accent_token);
    match state {
        WidgetState::Hovered => (
            Some(mix(chrome, accent, 0.28)),
            Some(mix(outline, accent, 0.65)),
            Some(mix(accent, ink, 0.32)),
        ),
        WidgetState::Pressed => (
            Some(mix(surface, accent, 0.16)),
            Some(mix(outline, accent, 0.52)),
            None,
        ),
        _ => (
            Some(mix(chrome, accent, 0.18)),
            Some(mix(outline, accent, 0.44)),
            Some(mix(outline, accent, 0.64)),
        ),
    }
}

#[mirui::view(
    component = StudioBtn,
    name = "StudioBtn",
    priority = 40,
    attach = studio_btn_attach::callback()
)]
pub(crate) fn studio_btn_view(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    let state = paint.state();
    let surface = theme.resolve(CANVAS);
    let chrome = theme.resolve(CHROME);
    let well = theme.resolve(WELL);
    let elevated = theme.resolve(ELEVATED);
    let ink = theme.resolve(INK);
    let outline = theme.resolve(BORDER);
    let primary = theme.resolve(PRIMARY);
    let err = theme.resolve(ERR);

    let (fill, border, top_sheen) = match (comp.tone, state) {
        (StudioBtnTone::Ghost, WidgetState::Hovered) => (
            Some(mix(chrome, ink, 0.10)),
            Some(mix(outline, ink, 0.14)),
            Some(mix(outline, ink, 0.30)),
        ),
        (StudioBtnTone::Ghost, WidgetState::Pressed) => (
            Some(mix(chrome, surface, 0.25)),
            Some(mix(outline, primary, 0.32)),
            None,
        ),
        (StudioBtnTone::Ghost, _) => (None, None, None),

        (StudioBtnTone::RowGhost, WidgetState::Hovered) => {
            (Some(mix(elevated, ink, 0.08)), None, None)
        }
        (StudioBtnTone::RowGhost, WidgetState::Pressed) => {
            (Some(mix(elevated, primary, 0.16)), None, None)
        }
        (StudioBtnTone::RowGhost, _) => (None, None, None),

        (StudioBtnTone::DangerGhost, WidgetState::Hovered) => (
            Some(mix(chrome, err, 0.22)),
            Some(mix(outline, err, 0.48)),
            None,
        ),
        (StudioBtnTone::DangerGhost, WidgetState::Pressed) => (
            Some(mix(well, err, 0.32)),
            Some(mix(outline, err, 0.68)),
            None,
        ),
        (StudioBtnTone::DangerGhost, _) => (None, None, None),

        (StudioBtnTone::Card, WidgetState::Hovered) => (
            Some(mix(elevated, ink, 0.07)),
            Some(mix(outline, ink, 0.24)),
            Some(mix(outline, ink, 0.34)),
        ),
        (StudioBtnTone::Card, WidgetState::Pressed) => (
            Some(mix(well, primary, 0.12)),
            Some(mix(outline, primary, 0.48)),
            None,
        ),
        (StudioBtnTone::Card, _) => (Some(elevated), Some(outline), None),

        (StudioBtnTone::SubtleCard, WidgetState::Hovered) => (
            Some(mix(well, ink, 0.08)),
            Some(mix(outline, ink, 0.22)),
            Some(mix(outline, ink, 0.28)),
        ),
        (StudioBtnTone::SubtleCard, WidgetState::Pressed) => (
            Some(mix(well, primary, 0.14)),
            Some(mix(outline, primary, 0.48)),
            None,
        ),
        (StudioBtnTone::SubtleCard, _) => (Some(well), Some(outline), None),

        (StudioBtnTone::Control, WidgetState::Hovered) => (
            Some(mix(chrome, ink, 0.09)),
            Some(mix(outline, ink, 0.26)),
            Some(mix(outline, ink, 0.30)),
        ),
        (StudioBtnTone::Control, WidgetState::Pressed) => (
            Some(mix(well, primary, 0.14)),
            Some(mix(outline, primary, 0.50)),
            None,
        ),
        (StudioBtnTone::Control, _) => (Some(chrome), Some(outline), None),

        (StudioBtnTone::Field, WidgetState::Hovered) => (
            Some(mix(well, ink, 0.06)),
            Some(mix(outline, primary, 0.42)),
            None,
        ),
        (StudioBtnTone::Field, WidgetState::Pressed) => (
            Some(mix(well, primary, 0.12)),
            Some(mix(outline, primary, 0.62)),
            None,
        ),
        (StudioBtnTone::Field, _) => (Some(well), Some(outline), None),

        (StudioBtnTone::PrimaryActive, st) => active_tone_colors(&theme, PRIMARY, st),
        (StudioBtnTone::InfoActive, st) => active_tone_colors(&theme, INFO, st),
        (StudioBtnTone::WarnActive, st) => active_tone_colors(&theme, WARN, st),
        (StudioBtnTone::ErrorActive, st) => active_tone_colors(&theme, ERR, st),

        (StudioBtnTone::Accent, WidgetState::Hovered) => (
            Some(mix(primary, surface, 0.24)),
            Some(mix(primary, ink, 0.24)),
            Some(mix(primary, ink, 0.50)),
        ),
        (StudioBtnTone::Accent, WidgetState::Pressed) => {
            (Some(mix(primary, surface, 0.48)), Some(primary), None)
        }
        (StudioBtnTone::Accent, _) => (
            Some(mix(primary, surface, 0.38)),
            Some(mix(primary, ink, 0.12)),
            Some(mix(primary, ink, 0.36)),
        ),

        (StudioBtnTone::Danger, WidgetState::Hovered) => (
            Some(mix(chrome, err, 0.38)),
            Some(mix(outline, err, 0.72)),
            Some(mix(err, ink, 0.30)),
        ),
        (StudioBtnTone::Danger, WidgetState::Pressed) => (
            Some(mix(surface, err, 0.24)),
            Some(mix(outline, err, 0.60)),
            None,
        ),
        (StudioBtnTone::Danger, _) => (
            Some(mix(chrome, err, 0.28)),
            Some(mix(outline, err, 0.56)),
            Some(mix(outline, err, 0.74)),
        ),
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
    if let Some(sheen) = top_sheen {
        let inset = radius.min(Fixed::from_int(4)).max(Fixed::ONE);
        let sheen_w = (rect.w - inset * Fixed::from_int(2)).max(Fixed::ZERO);
        if sheen_w > Fixed::ZERO {
            paint.draw(&DrawCommand::Fill {
                area: Rect::new(rect.x + inset, rect.y + Fixed::ONE, sheen_w, Fixed::ONE),
                transform: paint.transform(),
                quad: paint.quad(),
                color: sheen,
                radius: Fixed::ZERO,
                opa: 72,
            });
        }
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

/// Resource holding [`SharedHostState`] so `studio_hover_sync_system` observes
/// native `InteractionState` without ever touching `app.world` directly.
pub(crate) struct StudioHoverTracker(pub(crate) Rc<RefCell<SharedHostState>>);

#[mirui::system]
pub(crate) fn studio_hover_sync_system(
    tracker: res!(StudioHoverTracker),
    focus: res!(mut FocusState),
    buttons: query!(StudioBtn, InteractionState),
    named: query!(Entity, NamedId, mut TextEditing),
) {
    let mut active_hint: Option<(&'static str, &'static str)> = None;
    let mut any_interactive = false;
    for (btn, state) in buttons {
        if matches!(state, InteractionState::Hovered | InteractionState::Pressed) {
            any_interactive = true;
            if !btn.hint_label.is_empty() {
                active_hint = Some((btn.hint_label, btn.hint_key));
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
