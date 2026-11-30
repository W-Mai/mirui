use super::{Controls, Game, GuardPhase};
use crate::world::{GuardKind, Location, add, dot, length_squared, offset, scaled};
use mirui::types::Fixed;

#[derive(Default)]
pub(super) struct Pilot {
    following: Option<usize>,
    released: u16,
    retry_at: u32,
    route: Option<Route>,
    towing: Option<Tow>,
    avoid: Option<(usize, u32)>,
}

struct Tow {
    slot: usize,
    started: u32,
    gate: Location,
}

struct Route {
    cells: [[usize; 2]; 2],
    waypoint: [Fixed; 2],
}

impl Pilot {
    pub(super) fn control(&mut self, game: &Game) -> Controls {
        if game.respawn != 0 {
            return Controls::default();
        }
        let ship = game.ship.location;
        let tick = game.result.ticks;
        if let Some(slot) = game.tether {
            let core = game.cores[slot].body;
            let tow = if let Some(tow) = self.towing.as_ref().filter(|tow| tow.slot == slot) {
                tow
            } else {
                self.towing.insert(Tow {
                    slot,
                    started: tick,
                    gate: game.harbor.nearest_gate(core.location),
                })
            };
            if tick.saturating_sub(tow.started) >= 420 {
                self.avoid = Some((slot, tick.saturating_add(540)));
                self.towing = None;
                self.following = None;
                self.released = 40;
                return Controls::default();
            }
            let gate = tow.gate;
            let to_gate = offset(gate.point, core.location.point);
            let speed = length_squared(core.velocity);
            let distance = length_squared(to_gate);
            let projection = dot(to_gate, core.velocity);
            let lateral = to_gate[0] * core.velocity[1] - to_gate[1] * core.velocity[0];
            let gate_open = game.harbor.recovery_open(gate, tick);
            let safe_throw = gate_open
                && distance < Fixed::from_int(145)
                && speed > Fixed::from_ratio(35, 100)
                && projection > Fixed::ONE
                && lateral * lateral < speed * Fixed::from_int(6)
                && game.harbor.layout.direct(core.location.point, gate.point);
            if self.released == 0 && safe_throw && (game.result.ticks / 420).is_multiple_of(2) {
                self.released = 34;
                return self.steer(game, gate, false);
            }
            let mut past_gate = gate;
            past_gate.point[1] += Fixed::from_int(if core.location.point[1] <= gate.point[1] {
                7
            } else {
                -7
            });
            return self.steer(game, past_gate, true);
        }
        self.towing = None;
        if game.magnet {
            return Controls::default();
        }
        if game.ready() {
            let exit = game.harbor.exit;
            let near = ship.point[1] < exit.point[1];
            let aligned = (ship.point[0] - exit.point[0]).abs() <= Fixed::from_int(3);
            let mut goal = exit;
            goal.point[1] += Fixed::from_int(if near == aligned { 6 } else { -6 });
            return self.steer(game, goal, false);
        }
        if self.released != 0 {
            self.released -= 1;
            return Controls::default();
        }
        if let Some(slot) = self.following
            && tick >= self.retry_at
            && game.cores[slot].active()
        {
            self.avoid = Some((slot, tick.saturating_add(360)));
        }
        let avoid = self.avoid;
        let available = |slot| avoid.is_none_or(|(avoid, until)| avoid != slot || tick >= until);
        if self
            .following
            .is_none_or(|slot| !game.cores[slot].active() || !available(slot))
        {
            self.following = game
                .cores
                .iter()
                .enumerate()
                .filter(|(slot, item)| item.active() && available(*slot))
                .min_by_key(|(_, item)| {
                    length_squared(offset(item.body.location.point, ship.point))
                })
                .map(|(slot, _)| slot);
            self.retry_at = tick.saturating_add(330);
        }
        let Some(slot) = self.following else {
            return Controls::default();
        };
        let target = game.cores[slot].body.location;
        let mut control = self.steer(game, target, false);
        if let Some(candidate) = game.target().filter(|&candidate| {
            available(candidate)
                && game
                    .harbor
                    .layout
                    .direct(ship.point, game.cores[candidate].body.location.point)
        }) {
            self.following = Some(candidate);
            control = Controls {
                axis: [Fixed::ZERO; 2],
                magnet: true,
                boost: false,
            };
        } else if ship.within(target, Fixed::from_int(3))
            && game.harbor.layout.direct(ship.point, target.point)
        {
            control.axis = axis_for(offset(target.point, ship.point), Fixed::ZERO);
        }
        control
    }

    fn steer(&mut self, game: &Game, mut target: Location, magnet: bool) -> Controls {
        let ship = game.ship.location;
        let mut routing = false;
        if !game.harbor.layout.direct(ship.point, target.point) {
            let cells = [
                game.harbor.layout.cell(ship.point),
                game.harbor.layout.cell(target.point),
            ];
            if self.route.as_ref().is_none_or(|route| route.cells != cells) {
                self.route = game
                    .harbor
                    .layout
                    .way_to(ship.point, target.point)
                    .map(|waypoint| Route { cells, waypoint });
            }
            if let Some(route) = &self.route {
                routing = true;
                target.point = if game.harbor.layout.direct(ship.point, route.waypoint) {
                    route.waypoint
                } else {
                    game.harbor.layout.center(cells[0])
                };
            }
        }
        let predicted = add(ship.point, scaled(game.ship.velocity, Fixed::from_int(4)));
        let mut toward = offset(target.point, predicted);
        let mut boost = false;
        if !routing
            && let Some(guard) = game.guards[..usize::from(game.harbor.guard_count)]
                .iter()
                .find(|guard| {
                    matches!(
                        guard.phase,
                        GuardPhase::Warning(_) | GuardPhase::Charge(_) | GuardPhase::Pulse(_)
                    ) && ship.within(guard.body.location, Fixed::from_int(12))
                })
        {
            if guard.kind == GuardKind::Disruptor {
                let away = offset(ship.point, guard.body.location.point);
                toward = add(toward, scaled(away, Fixed::from_int(4)));
                boost = game.boost_energy >= 55;
            } else {
                let side = [-guard.body.velocity[1], guard.body.velocity[0]];
                let bias = if dot(side, toward).is_negative() {
                    -12
                } else {
                    12
                };
                toward = add(toward, scaled(side, Fixed::from_int(bias)));
                boost = game.boost_energy >= 65 && !magnet;
            }
        }
        Controls {
            axis: axis_for(
                toward,
                if routing {
                    Fixed::HALF
                } else {
                    Fixed::from_ratio(6, 5)
                },
            ),
            magnet,
            boost,
        }
    }
}

fn axis_for(toward: [Fixed; 2], dead_zone: Fixed) -> [Fixed; 2] {
    toward.map(|v| {
        if v > dead_zone {
            Fixed::ONE
        } else if v < -dead_zone {
            -Fixed::ONE
        } else {
            Fixed::ZERO
        }
    })
}
