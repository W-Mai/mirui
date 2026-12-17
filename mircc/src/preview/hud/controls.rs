//! Interactive Studio button widget (`StudioBtn`) with native
//! `InteractionFeedback` hover/press states and `studio_hover_sync_system`.

use std::cell::RefCell;
use std::rc::Rc;

use mirui::render::command::DrawCommand;
use mirui::types::{Color, Fixed, Rect};
use mirui::ui::theme::WidgetState;
use mirui::ui::{HitTarget, InteractionFeedback, InteractionState};

use super::state::SharedHostState;

/// Visual tone for [`StudioBtn`], giving every interactive control crisp
/// idle / hover / pressed surface lift, hairline border, and specular top rim.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum StudioBtnTone {
    #[default]
    Ghost,
    IndigoActive,
    CyanActive,
    AmberActive,
    CoralActive,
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

#[mirui::view(
    component = StudioBtn,
    name = "StudioBtn",
    priority = 40,
    attach = studio_btn_attach::callback()
)]
pub(crate) fn studio_btn_view(comp: component!(), paint: paint!()) {
    let state = paint.state();
    let rgb = Color::rgb;
    let (fill, border, top_sheen) = match (comp.tone, state) {
        (StudioBtnTone::Ghost, WidgetState::Hovered) => (
            Some(rgb(40, 44, 56)),
            Some(rgb(64, 70, 88)),
            Some(rgb(104, 112, 138)),
        ),
        (StudioBtnTone::Ghost, WidgetState::Pressed) => {
            (Some(rgb(29, 33, 44)), Some(rgb(82, 94, 134)), None)
        }
        (StudioBtnTone::Ghost, _) => (None, None, None),

        (StudioBtnTone::IndigoActive, WidgetState::Hovered) => (
            Some(rgb(48, 58, 102)),
            Some(rgb(96, 114, 198)),
            Some(rgb(148, 164, 246)),
        ),
        (StudioBtnTone::IndigoActive, WidgetState::Pressed) => {
            (Some(rgb(31, 38, 68)), Some(rgb(84, 100, 178)), None)
        }
        (StudioBtnTone::IndigoActive, _) => (
            Some(rgb(36, 44, 78)),
            Some(rgb(72, 88, 158)),
            Some(rgb(112, 128, 214)),
        ),

        (StudioBtnTone::CyanActive, WidgetState::Hovered) => (
            Some(rgb(34, 62, 88)),
            Some(rgb(74, 132, 178)),
            Some(rgb(122, 196, 244)),
        ),
        (StudioBtnTone::CyanActive, WidgetState::Pressed) => {
            (Some(rgb(22, 42, 60)), Some(rgb(60, 114, 156)), None)
        }
        (StudioBtnTone::CyanActive, _) => (
            Some(rgb(26, 50, 72)),
            Some(rgb(54, 104, 144)),
            Some(rgb(92, 166, 216)),
        ),

        (StudioBtnTone::AmberActive, WidgetState::Hovered) => (
            Some(rgb(68, 54, 26)),
            Some(rgb(144, 108, 46)),
            Some(rgb(210, 166, 82)),
        ),
        (StudioBtnTone::AmberActive, WidgetState::Pressed) => {
            (Some(rgb(46, 36, 16)), Some(rgb(122, 92, 38)), None)
        }
        (StudioBtnTone::AmberActive, _) => (
            Some(rgb(54, 42, 20)),
            Some(rgb(112, 84, 34)),
            Some(rgb(174, 134, 60)),
        ),

        (StudioBtnTone::CoralActive, WidgetState::Hovered) => (
            Some(rgb(74, 34, 42)),
            Some(rgb(156, 68, 80)),
            Some(rgb(214, 102, 114)),
        ),
        (StudioBtnTone::CoralActive, WidgetState::Pressed) => {
            (Some(rgb(48, 20, 26)), Some(rgb(134, 56, 68)), None)
        }
        (StudioBtnTone::CoralActive, _) => (
            Some(rgb(58, 26, 32)),
            Some(rgb(124, 52, 62)),
            Some(rgb(184, 82, 94)),
        ),

        (StudioBtnTone::Accent, WidgetState::Hovered) => (
            Some(rgb(68, 86, 172)),
            Some(rgb(124, 146, 248)),
            Some(rgb(180, 196, 255)),
        ),
        (StudioBtnTone::Accent, WidgetState::Pressed) => {
            (Some(rgb(44, 58, 122)), Some(rgb(102, 124, 224)), None)
        }
        (StudioBtnTone::Accent, _) => (
            Some(rgb(52, 68, 140)),
            Some(rgb(90, 112, 212)),
            Some(rgb(142, 162, 250)),
        ),

        (StudioBtnTone::Danger, WidgetState::Hovered) => (
            Some(rgb(104, 38, 48)),
            Some(rgb(186, 70, 84)),
            Some(rgb(236, 114, 128)),
        ),
        (StudioBtnTone::Danger, WidgetState::Pressed) => {
            (Some(rgb(68, 24, 30)), Some(rgb(158, 58, 70)), None)
        }
        (StudioBtnTone::Danger, _) => (
            Some(rgb(82, 30, 38)),
            Some(rgb(148, 54, 66)),
            Some(rgb(202, 88, 100)),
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
    paint.set_background_handled(true);
}

/// Resource holding [`SharedHostState`] so `studio_hover_sync_system` observes
/// native `InteractionState` without ever touching `app.world` directly.
pub(crate) struct StudioHoverTracker(pub(crate) Rc<RefCell<SharedHostState>>);

#[mirui::system]
pub(crate) fn studio_hover_sync_system(
    tracker: res!(StudioHoverTracker),
    buttons: query!(StudioBtn, InteractionState),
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
}
