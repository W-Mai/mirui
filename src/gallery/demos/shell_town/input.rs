use crate::gallery::play::plane::Vec2;
use crate::gallery::play::shell_town::{Command, Page, Sea, Town};
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::ui::ComputedRect;

#[component]
struct Pool {
    model: model!(Town),
}

fn point(sea: Sea, rect: Rect, x: Fixed, y: Fixed) -> Vec2 {
    Vec2::new(
        (x - rect.x) * sea.width / rect.w.max(Fixed::ONE),
        (y - rect.y) * sea.height / rect.h.max(Fixed::ONE),
    )
}

#[compose]
pub(super) fn pool(model: model!(Town)) -> Entity {
    ui! {
        View (id: "town_pool", left: 0, top: 0, frame: Dimension::FULL) [
            Pool { model: model.clone() },
            TouchAction::None,
        ]
            on Tap(|event: event!(Tap), rows: query!(Pool, ComputedRect)| {
                let Some((pool, rect)) = rows.get(event.target) else { return false };
                let sea = Sea::new(pool.model.viewport());
                pool.model.tap(point(sea, rect.0, event.x, event.y));
                true
            })
            on DragStart(|event: event!(DragStart), rows: query!(Pool, ComputedRect)| {
                let Some((pool, rect)) = rows.get(event.target) else { return false };
                let sea = Sea::new(pool.model.viewport());
                let start = point(sea, rect.0, event.x, event.y);
                pool.model.touch(start, start);
                true
            })
            on DragMove(|event: event!(DragMove), rows: query!(Pool, ComputedRect)| {
                let Some((pool, rect)) = rows.get(event.target) else { return false };
                let sea = Sea::new(pool.model.viewport());
                let start = point(sea, rect.0, event.x - event.dx, event.y - event.dy);
                pool.model.touch(start, point(sea, rect.0, event.x, event.y));
                true
            })
            on DragEnd(|event: event!(DragEnd), rows: query!(Pool)| {
                let Some(pool) = rows.get(event.target) else { return false };
                pool.model.release(false);
                true
            })
            on DragCancel(|event: event!(DragCancel), rows: query!(Pool)| {
                let Some(pool) = rows.get(event.target) else { return false };
                pool.model.release(true);
                true
            })
    }
}

#[event]
pub(super) fn keyboard(input: event!(Key), model: model!(Town)) -> bool {
    use PhysicalKey::*;
    if input.pressed
        && (input.repeat == Some(true)
            || input
                .modifiers
                .is_some_and(|m| m.control || m.meta || m.alt))
    {
        return false;
    }
    let command = match input.physical {
        Some(ArrowLeft | KeyA) => {
            return {
                model.direction(1, input.pressed);
                true
            };
        }
        Some(ArrowRight | KeyD) => {
            return {
                model.direction(2, input.pressed);
                true
            };
        }
        Some(ArrowUp | KeyW) => {
            return {
                model.direction(4, input.pressed);
                true
            };
        }
        Some(ArrowDown | KeyS) => {
            return {
                model.direction(8, input.pressed);
                true
            };
        }
        _ if !input.pressed => return false,
        Some(Escape) => Command::Back,
        Some(Space) if model.page() == Page::Sea && model.hud().skip => Command::Tide,
        Some(KeyE) if model.page() == Page::Sea => Command::Forge,
        Some(Enter | NumpadEnter | Space) => model.focus().unwrap_or(Command::Confirm),
        _ => return false,
    };
    model.act(command);
    true
}
