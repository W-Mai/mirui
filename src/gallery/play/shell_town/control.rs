use super::sea::{pos, unit, within};
use super::{Command, Notice, Page, Port, Town, Vec2};
use crate::types::Fixed;

#[derive(Debug, Default)]
pub(super) struct Steering {
    pub(super) pad: Option<Vec2>,
    pub(super) target: Option<Vec2>,
    pub(super) direction: Vec2,
    keys: u8,
}

const LEFT: u8 = 1;
const RIGHT: u8 = 2;
const UP: u8 = 4;
const DOWN: u8 = 8;

impl Town {
    fn steer_to(&mut self, input: Vec2) {
        if !within(input, 0) {
            if !self.awake {
                if self.ledger.ready != 0 {
                    self.ledger.embark();
                    self.mark();
                } else if self.order.job.is_some() {
                    self.mark();
                }
                self.sea.buddy = self.ledger.buddy;
                self.awake = true;
                self.inform(Notice::None, 0);
            }
            if self.sea.player.ready > 0 || self.sea.player.stored > 0 {
                self.counter(unit(input));
            } else {
                self.sea.player.guard = 0;
            }
        }
        self.steering.direction = input;
        self.steering.target = None;
    }

    pub(super) fn steer(&mut self, origin: Vec2, now: Vec2) {
        if origin == now {
            self.steering = Steering {
                pad: Some(origin),
                ..Steering::default()
            };
            return;
        }
        // Once the thumb runs out of travel the handle follows it. Reversing
        // direction never requires sliding across the whole screen.
        let Some(anchor) = self.steering.pad else {
            return;
        };
        let delta = now - anchor;
        let length = delta.length();
        let leash = Fixed::from_int(24);
        if length > leash {
            self.steering.pad = Some(now - unit(delta) * leash);
        }
        if length > 4 {
            self.steer_to(delta / length.max(leash));
        } else {
            self.steering.direction = Vec2::default();
        }
    }

    pub(super) fn travel_to(&mut self, point: Vec2) {
        if self.page != Page::Sea {
            return;
        }
        let delta = point - self.sea.player.pos;
        if within(delta, 5) {
            self.lift(false);
            return;
        }
        self.steer_to(unit(delta));
        self.steering.target = Some(self.sea.size.edge(point, self.depth_limit(), 18));
    }

    pub(super) fn lift(&mut self, cancel: bool) {
        self.steering = Steering::default();
        let extra = self.skill(super::Companion::Seahorse) * 5;
        let p = &mut self.sea.player;
        // Neither tapping in place nor cancelling a pointer can extend a block.
        if !cancel && p.distance >= 6 && p.dash == 0 && p.ready == 0 {
            p.guard = self.home.guard_ticks(self.home.bonus(Port::Beacon))
                + extra
                + 10 * u8::from(self.ledger.loaded(super::Game::Beacon));
            p.velocity = Vec2::default();
        }
        p.distance = Fixed::ZERO;
        if p.guard != 0 && self.notice == Notice::Parry {
            self.inform(Notice::None, 0);
        }
    }

    pub(super) fn key(&mut self, bit: u8, pressed: bool) {
        if self.page != Page::Sea {
            if pressed {
                if matches!(self.page, Page::Album | Page::Pastime) {
                    self.pier_key(bit);
                } else {
                    self.navigate(bit);
                }
            }
            return;
        }
        if !(1..=8).contains(&bit) || !bit.is_power_of_two() {
            return;
        }
        let old = self.steering.keys;
        let keys = if pressed { old | bit } else { old & !bit };
        if keys == old {
            return;
        }
        self.steering.keys = keys;
        self.steering.pad = None;
        if keys == 0 {
            self.lift(false);
        } else {
            let on = |mask| i32::from(keys & mask != 0);
            self.steer_to(unit(pos(on(RIGHT) - on(LEFT), on(DOWN) - on(UP))));
        }
    }

    fn navigate(&mut self, bit: u8) {
        use Command::*;
        let horizontal = bit == LEFT || bit == RIGHT;
        let plus = bit == RIGHT || bit == DOWN;
        let choices = match self.page {
            Page::Atlas => 8,
            Page::Sails | Page::Patterns => 6,
            Page::Passage => 2,
            Page::Refit => 3,
            Page::Forge if self.from_port => 5,
            Page::Forge | Page::Chart | Page::Found | Page::Fleet | Page::Pier => 3,
            _ => 0,
        };
        if horizontal && choices > 0 {
            let offset = if plus { 1 } else { choices - 1 };
            self.choose(Select((self.selection + offset) % choices));
            self.focus = Some(Confirm);
            return;
        }
        let items: &[Command] = match self.page {
            Page::Refit if self.outfit.offers.more => &[Confirm, Skip, Side, Back],
            Page::Refit if self.sea.elapsed >= super::sea::PERIOD => {
                &[Confirm, Skip, Side, Keep, More]
            }
            Page::Refit => &[Confirm, Skip, Side, Keep, More, Back],
            Page::Loadout if self.outfit.rig.can_swap() => &[Confirm, SwapTools, Back],
            Page::Hold if self.tide_ready() => &[Confirm, Tide, Back],
            Page::Loadout | Page::Hold => &[Confirm, Back],
            Page::Sails | Page::Patterns | Page::Passage => &[Confirm, Other, Back],
            Page::Chart if self.home.towns() != 0 => &[Confirm, Sails, Atlas, Back],
            Page::Chart => &[Confirm, Atlas, Back],
            Page::Atlas => &[Confirm, Back],
            Page::Pier => &[Confirm, Journal, Back],
            Page::Prize if self.pier.chosen == super::Game::Fishing => &[Confirm, Back, Journal],
            Page::Prize => &[Confirm, Back],
            Page::Haven if self.home.towns() == 0 => &[Confirm, Claim, Forge, Book, Pier],
            Page::Haven if self.viewport.0 < 310 => &[Confirm, Claim, Forge, Fleet, Pier, Sails],
            Page::Haven => &[Confirm, Claim, Forge, Fleet, Book, Pier, Sails],
            Page::Pause if self.tide_ready() => {
                &[Confirm, Tide, Aid, Sound, Motion, Book, Pier, Other]
            }
            Page::Pause => &[Confirm, Aid, Sound, Motion, Book, Pier, Other],
            Page::Guide => &[Next, Back],
            Page::Fleet
                if self
                    .home
                    .upgrade_price(Port::ALL[self.selection as usize])
                    .is_some_and(|cost| self.home.timber >= cost) =>
            {
                &[Confirm, Upgrade, Back]
            }
            Page::Forge if self.from_port => &[Confirm, Next, Back],
            Page::Landfall => match (
                self.outfit.rig.filled(),
                self.trip.leg == 2 && self.ledger.trainee().is_some(),
                self.trip.leg < 2 && self.home.can_rest(&self.trip),
            ) {
                (true, true, _) => &[Confirm, Loadout, Train, Back],
                (true, _, true) => &[Confirm, Loadout, Rest, Back],
                (true, _, _) => &[Confirm, Loadout, Back],
                (_, true, _) => &[Confirm, Train, Back],
                (_, _, true) => &[Confirm, Rest, Back],
                _ => &[Confirm, Back],
            },
            Page::Retreat | Page::Fleet | Page::Forge => &[Confirm, Back],
            _ => &[Confirm],
        };
        let i = items
            .iter()
            .position(|&c| Some(c) == self.focus)
            .unwrap_or(0);
        let d = if plus { 1 } else { items.len() - 1 };
        self.focus = Some(items[(i + d) % items.len()]);
    }
}
