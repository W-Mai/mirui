use crate::gallery::play::marble_workshop::{Command, Page, Workshop};
use crate::gallery::play::plane::Vec2;
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::ui::ComputedRect;

#[event]
pub(super) fn focus(event: event!(HostFocusChanged), model: model!(Workshop)) {
    if !event.focused {
        model.blur();
    }
}

#[event]
pub(super) fn visibility(event: event!(HostVisibilityChanged), model: model!(Workshop)) {
    model.visibility(event.visible);
}

#[event]
pub(super) fn keyboard(input: event!(Key), model: model!(Workshop)) -> bool {
    use PhysicalKey::*;
    if input.pressed
        && (input.repeat == Some(true)
            || input
                .modifiers
                .is_some_and(|m| m.control || m.meta || m.alt))
    {
        return false;
    }
    let dir = match input.physical {
        Some(ArrowLeft | KeyA) => -1,
        Some(ArrowRight | KeyD) => 1,
        _ => 0,
    };
    if dir != 0 && model.page() == Page::Play {
        model.steer(dir, input.pressed);
        return true;
    }
    if !input.pressed {
        return false;
    }
    let grid = matches!(model.page(), Page::Next | Page::Choose);
    let cmd = match input.physical {
        Some(Escape | KeyP) => Command::Back,
        Some(Space | Enter | NumpadEnter) => Command::Confirm,
        _ if dir != 0 => Command::Move(dir),
        Some(ArrowUp | KeyW) => Command::Move(if grid { -4 } else { -1 }),
        Some(ArrowDown | KeyS) => Command::Move(if grid { 4 } else { 1 }),
        _ => return false,
    };
    model.act(cmd);
    true
}

#[component]
struct Aim {
    model: model!(Workshop),
}

impl Aim {
    fn at(&self, rect: Rect, x: Fixed, y: Fixed) {
        self.model.aim(Vec2::new(
            (x - rect.x) / rect.w.max(Fixed::ONE),
            (y - rect.y) / rect.h.max(Fixed::ONE),
        ));
    }
}

#[compose]
pub(super) fn field(model: model!(Workshop)) -> Entity {
    ui! {
        View (id: "marble_aim", left: 0, top: 0, frame: Dimension::FULL) [
            Aim { model: model.clone() },
            TouchAction::None,
        ]
            on Tap(|event: event!(Tap), rows: query!(Aim, ComputedRect)| {
                let Some((aim, r)) = rows.get(event.target) else {
                    return false;
                };
                aim.at(r.0, event.x, event.y);
                aim.model.release(false);
                true
            })
            on DragStart(|event: event!(DragStart), rows: query!(Aim, ComputedRect)| {
                let Some((aim, r)) = rows.get(event.target) else {
                    return false;
                };
                aim.at(r.0, event.x, event.y);
                true
            })
            on DragMove(|event: event!(DragMove), rows: query!(Aim, ComputedRect)| {
                let Some((aim, r)) = rows.get(event.target) else {
                    return false;
                };
                aim.at(r.0, event.x, event.y);
                true
            })
            on DragEnd(|event: event!(DragEnd), rows: query!(Aim)| {
                let Some(aim) = rows.get(event.target) else {
                    return false;
                };
                aim.model.release(false);
                true
            })
            on DragCancel(|event: event!(DragCancel), rows: query!(Aim)| {
                let Some(aim) = rows.get(event.target) else {
                    return false;
                };
                aim.model.release(true);
                true
            })
    }
}
