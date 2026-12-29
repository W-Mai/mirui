use super::layout::{Grid, layout};
use crate::gallery::play::plane::Vec2;
use crate::gallery::play::shell_town::{Cast, Game, Meter};
use crate::gallery::play::shell_town::{Command, Page, Sea, Town};
use crate::input::event::press::{PressCancelled, Pressed, Released};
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

#[event]
pub(super) fn focus(event: event!(HostFocusChanged), model: model!(Town)) {
    if !event.focused {
        model.blur();
    }
}

#[event]
pub(super) fn visibility(event: event!(HostVisibilityChanged), model: model!(Town)) {
    model.visibility(event.visible);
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
    let activity = model.page() == Page::Pastime;
    if activity
        && model.menu().game == Game::Fishing
        && matches!(input.physical, Some(Enter | NumpadEnter | Space))
    {
        model.reel(input.pressed);
        return true;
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
        Some(KeyP)
            if matches!(model.page(), Page::Haven | Page::Pause)
                || (model.page() == Page::Sea && model.hud().docked) =>
        {
            Command::Pier
        }
        Some(KeyR) if model.page() == Page::Sea && model.hud().docked => Command::Order,
        Some(KeyH) if activity => Command::Hint,
        Some(Space) if model.page() == Page::Sea && model.hud().skip => Command::Tide,
        Some(KeyE) if model.page() == Page::Sea => Command::Forge,
        Some(Enter | NumpadEnter | Space) => model.focus().unwrap_or(Command::Confirm),
        _ => return false,
    };
    model.act(command);
    true
}

// Pointer coordinates stay in logical viewport units. A swipe can travel
// further than a cell, but a gesture can spend at most one move.
fn grid(pool: &Pool) -> Grid {
    let m = pool.model.menu();
    layout(pool.model.viewport()).grid(if m.page == Page::Album {
        3
    } else if m.game == Game::Market {
        5
    } else {
        4
    })
}

impl Pool {
    fn tap(&self, rect: Rect, x: Fixed, y: Fixed) {
        let viewport = self.model.viewport();
        if self.model.page() == Page::Sea {
            self.model.tap(point(Sea::new(viewport), rect, x, y));
            return;
        }
        let (x, y) = ((x - rect.x).to_int(), (y - rect.y).to_int());
        let plan = layout(viewport);
        let slot = match self.model.page() {
            Page::Haven => {
                let boat = plan.harbor();
                if (0..boat.side).contains(&(x - boat.left))
                    && (0..boat.side).contains(&(y - boat.top))
                {
                    self.model.act(Command::Sails);
                }
                return;
            }
            Page::Landfall => {
                let card = plan.postcard(self.model.menu());
                if (0..card.width).contains(&(x - card.x))
                    && (0..card.height).contains(&(y - card.y))
                {
                    self.model.act(Command::Loadout);
                }
                return;
            }
            Page::Atlas | Page::Chart => {
                if let Some(i) = plan.route_at(self.model.page(), x, y) {
                    self.model.act(Command::Select(i));
                }
                return;
            }
            Page::Pastime if self.model.menu().game == Game::Fishing => {
                if !matches!(self.model.meter(), Meter::Rod(Cast::Ready, ..)) {
                    return;
                }
                plan.spot_at(x, y)
            }
            Page::Album | Page::Pastime => grid(self).hit(x, y),
            _ => return,
        };
        if let Some(i) = slot {
            self.model.point_at(i);
        }
    }
    fn drag(&self, rect: Rect, x: Fixed, y: Fixed, dx: Fixed, dy: Fixed) {
        if self.model.page() == Page::Sea {
            let sea = Sea::new(self.model.viewport());
            self.model
                .touch(point(sea, rect, x - dx, y - dy), point(sea, rect, x, y));
            return;
        }
        if self.model.page() != Page::Pastime || self.model.menu().game != Game::Market {
            return;
        }
        let square = grid(self);
        let x = (x - dx - rect.x).to_int();
        let y = (y - dy - rect.y).to_int();
        let (dx, dy) = (dx.to_int(), dy.to_int());
        if dx.abs().max(dy.abs()) >= square.step / 4
            && let Some(a) = square.hit(x, y)
        {
            let (u, v) = if dx.abs() >= dy.abs() {
                (dx.signum(), 0)
            } else {
                (0, dy.signum())
            };
            if let Some(b) = square.hit(x + u * square.step, y + v * square.step) {
                self.model.swap(a, b);
            }
        }
    }
    fn finish(&self, cancelled: bool) {
        match self.model.page() {
            Page::Sea => {
                self.model.release(cancelled);
            }
            Page::Pastime => {
                self.model.end_drag();
            }
            _ => {}
        }
    }
}

// One gesture surface for steering, charts and games; no entity per tile.
#[compose]
pub(super) fn pool(model: model!(Town)) -> Entity {
    ui! {
        View (id: "town_pool", left: 0, top: 0, frame: Dimension::FULL) [
            Pool { model: model.clone() },
            TouchAction::None,
        ]
            on Pressed(|event: event!(Pressed), entity: entity!(), rows: query!(Pool, ComputedRect)| {
                if let Some((pool, rect)) = rows.get(entity)
                    && pool.model.page() == Page::Pastime
                {
                    let shore = matches!(pool.model.meter(), Meter::Rod(Cast::Ready,..))
                        && layout(pool.model.viewport())
                            .spot_at(
                                (event.x - rect.0.x).to_int(),
                                (event.y - rect.0.y).to_int(),
                            )
                            .is_some();
                    if !shore {
                        pool.model.reel(true);
                    }
                }
            })
            on Released(|_event: event!(Released), entity: entity!(), rows: query!(Pool)| {
                if let Some(pool) = rows.get(entity) && pool.model.page() == Page::Pastime {
                    pool.model.reel(false);
                }
            })
            on PressCancelled(|_event: event!(PressCancelled), entity: entity!(), rows: query!(Pool)| {
                if let Some(pool) = rows.get(entity) && pool.model.page() == Page::Pastime {
                    pool.model.reel(false);
                }
            })
            on Tap(|event: event!(Tap), rows: query!(Pool, ComputedRect)| {
                let Some((pool, rect)) = rows.get(event.target) else { return false };
                pool.tap(rect.0, event.x, event.y);
                true
            })
            on DragStart(|event: event!(DragStart), rows: query!(Pool, ComputedRect)| {
                let Some((pool, rect)) = rows.get(event.target) else { return false };
                if pool.model.page() == Page::Sea {
                    pool.drag(rect.0, event.x, event.y, Fixed::ZERO, Fixed::ZERO);
                } else if matches!(
                    pool.model.meter(), Meter::Rod(stage,..) if stage != Cast::Ready
                ) {
                    pool.model.reel(true);
                }
                true
            })
            on DragMove(|event: event!(DragMove), rows: query!(Pool, ComputedRect)| {
                let Some((pool, rect)) = rows.get(event.target) else { return false };
                pool.drag(rect.0, event.x, event.y, event.dx, event.dy);
                true
            })
            on DragEnd(|event: event!(DragEnd), rows: query!(Pool)| {
                let Some(pool) = rows.get(event.target) else { return false };
                pool.finish(false);
                true
            })
            on DragCancel(|event: event!(DragCancel), rows: query!(Pool)| {
                let Some(pool) = rows.get(event.target) else { return false };
                pool.finish(true);
                true
            })
    }
}
