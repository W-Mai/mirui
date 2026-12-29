use super::sea::{unit, within};
use super::{Companion, Cue, Effect, Gear, Notice, Port, Prize, Route, Town, Vec2, Weather};
use crate::types::Fixed;

use super::DEEP;
use super::obstacles::Barrier;

impl Town {
    pub(super) fn depth_limit(&self) -> i32 {
        if self.sea.boss.locks > 0 {
            self.sea.kraken().y.to_int() + 49
        } else {
            62
        }
    }

    pub(super) fn scuttle(&mut self) {
        let mut dir = self.steering.direction;
        let crab = self.sea.player.pos;
        if let Some(goal) = self.steering.target {
            if within(goal - crab, 4) {
                self.lift(false);
                dir = Vec2::default();
            } else {
                dir = unit(goal - crab)
            }
        }
        let gust = self.home.aided_by(Port::Mill);
        let fin = 18 * i32::from(self.skill(Companion::Flying));
        let sail = self.home.has(Gear::Sail);
        let swinging = self.sea.player.dash != 0;
        let step = self.sea.elapsed;
        let top = self.depth_limit();
        let roaming = self.roaming();
        let water = self.sea.depth(crab);
        let p = &mut self.sea.player;
        p.impact = p.impact.saturating_sub(1);
        p.skim = p.skim.saturating_sub(1);
        p.guard = p.guard.saturating_sub(1);
        p.pinch = p.pinch.saturating_sub(1);
        p.protection = p.protection.saturating_sub(1);
        p.flash = p.flash.saturating_sub(1);
        p.recoil = p.recoil.saturating_sub(1);
        p.ready = p.ready.saturating_sub(1);
        p.charged = p.charged.saturating_sub(1);
        if p.ready == 0 && p.stored == 0 {
            p.fire = false;
            p.thrown = None;
        }
        if swinging {
            p.dash -= 1;
        } else {
            let pull = if sail { 25 } else { -18 };
            let speed = Fixed::from_ratio(
                168 + (pull + fin + 16 * i32::from(gust)) * water / DEEP,
                100,
            );
            let turn = if self.trip.route == Route::Fjord {
                5
            } else {
                3
            } + water / 6;
            p.velocity += (dir * speed - p.velocity) / turn.into();
            if within(p.velocity, 0) {
                p.velocity = Vec2::default();
            }
            if !within(dir, 0) {
                p.facing = unit(dir);
            }
        }
        p.sway += (p.facing - p.sway) / Fixed::from_int(5);
        // Change sides behind the shell, keeping the bow and pickups in
        // front of the crab clear. The offset survives a scrolling origin.
        if self.sea.buddy.is_some() {
            let side = &mut self.sea.wake_side;
            let turns_left = if p.sway.x.abs() < Fixed::from_ratio(1, 4) {
                *side > 0
            } else {
                p.sway.x < Fixed::ZERO
            };
            *side = (*side + if turns_left { 3 } else { -3 }).clamp(-31, 31);
        }
        let mut drift = Vec2::default();
        if water > 0 && self.sea.weather == Weather::Current && p.guard == 0 && !swinging {
            let sign = if step % 500 < 250 { 1 } else { -1 };
            drift.x = Fixed::from_ratio(
                i32::from(self.sea.current) * sign * water,
                DEEP * if sail { 8 } else { 3 },
            );
        }
        let mut at = p.pos + p.velocity + drift;
        if !roaming {
            at = self.sea.size.edge(at, top, 18);
        } else {
            at = self.navigate_reefs(crab, at, swinging, sail, !within(dir, 0));
        }
        if swinging
            && self
                .steering
                .target
                .is_some_and(|goal| (goal - at).dot(self.sea.player.velocity) <= Fixed::ZERO)
        {
            self.steering.target = None;
            self.steering.direction = Vec2::default();
        }
        self.sea.player.pos = at;
        if swinging {
            self.oil_step(at);
        } else if water >= 5 && !within(dir, 0) {
            self.paddle(crab, at, drift);
        }
        if swinging && self.sea.player.dash == 0 {
            self.sea.player.velocity = self.sea.player.velocity * Fixed::from_ratio(1, 4);
        }
        self.leave_trail(crab, water, swinging, dir);
        self.follow();
    }

    fn navigate_reefs(
        &mut self,
        from: Vec2,
        mut at: Vec2,
        dash: bool,
        sail: bool,
        steering: bool,
    ) -> Vec2 {
        const RADIUS: i32 = 14;
        for _ in 0..3 {
            let Some(wall) = self.sea.obstruction(at, RADIUS) else {
                return at;
            };
            if dash && wall.cracked() {
                self.sea.shatter(wall);
                // Keep a reward even if every loose pickup slot is occupied.
                if !self.sea.drop_at(Prize::Chest, wall.at) {
                    self.award(super::Pickup {
                        kind: Prize::Chest,
                        pos: wall.at,
                        ..Default::default()
                    });
                }
                self.sound(Cue::Knock);
                continue;
            }
            if wall.kind == Barrier::Shoal && sail && dash {
                if self.sea.player.skim > 0 {
                    return at;
                }
                if let Some(airborne) = self.sea.crossing(wall, at, RADIUS) {
                    let player = &mut self.sea.player;
                    player.skim = airborne;
                    player.airtime = airborne + 1;
                    player.dash = player.dash.max(airborne);
                    self.spray_at(from, self.sea.depth(from));
                    return at;
                }
            }
            let aimed = self
                .steering
                .target
                .is_some_and(|aim| wall.contains(aim, RADIUS));
            if aimed {
                self.steering.target = None;
                self.steering.direction = Vec2::default();
            }
            if self.sea.player.impact == 0 || dash {
                self.sea.player.impact = 19;
                if (aimed || dash) && matches!(self.notice, Notice::None | Notice::Equip) {
                    self.inform(
                        match wall.kind {
                            Barrier::Island => Notice::Island,
                            Barrier::Shoal => Notice::Shoal,
                            _ => Notice::Cracked,
                        },
                        85,
                    );
                }
                let contact = wall.at + (from - wall.at) * Fixed::from_ratio(1, 2);
                self.sea.burst(Effect::Chip, contact);
                self.sound(Cue::Knock);
            }
            let p = &mut self.sea.player;
            // One contact makes one sound, even on a long slide.
            p.impact = p.impact.max(6);
            if dash || aimed {
                p.velocity = Vec2::default();
                p.dash = 0;
                return from;
            }
            at = wall.slide(from, at, RADIUS, steering);
        }
        if self.sea.obstruction(at, RADIUS).is_some() {
            from
        } else {
            at
        }
    }

    fn spray_at(&mut self, at: Vec2, depth: i32) {
        let effect = if depth >= 4 {
            Effect::Ripple
        } else {
            Effect::Scuff
        };
        self.sea.burst(effect, at);
    }

    fn leave_trail(&mut self, old: Vec2, water: i32, dash: bool, dir: Vec2) {
        let at = self.sea.player.pos;
        let depth = self.sea.depth(at);
        let moved = (at - old).length();
        let p = &mut self.sea.player;
        let was = i32::from(p.draft);
        p.draft = depth.clamp(was - 2, was + 2) as u8;
        if !dash && !within(dir, 0) {
            p.distance = (p.distance + moved).min(Fixed::from_int(12));
        }
        if p.skim > 0 {
            return;
        }
        if p.airtime > 0 {
            p.airtime = 0;
            self.spray_at(at, depth);
            return;
        }
        if moved <= Fixed::from_ratio(1, 8) {
            return;
        }
        let feet = p.feet;
        p.feet = feet.wrapping_add((moved * 4).round().to_int() as u16);
        let stride = p.feet / 36;
        let step = feet / 36 != stride;
        if (water >= 5) != (depth >= 5) {
            self.sea.burst(Effect::Ripple, at);
        } else if depth < 4 && step {
            let side = if stride & 1 == 0 { 1 } else { -1 };
            let paw = old + Vec2::new(-p.facing.y, p.facing.x) * Fixed::from_int(5 * side);
            self.sea.burst(Effect::Scuff, paw);
        } else if depth >= 4 && (step || dash) {
            self.sea.wake(old, at - old);
        }
    }

    pub(super) fn gather(&mut self) {
        let lure = 14 * i32::from(self.skill(Companion::Angler));
        let net = self.home.has(Gear::Net);
        let sweep = net && self.home.has(Gear::Sail) && self.sea.player.dash > 0;
        let reach = if sweep {
            82
        } else if net {
            55
        } else {
            19
        } + lure;
        let tow_range = (net || lure != 0) && !sweep;
        let player = self.sea.player.pos;
        let mut open = false;
        if let Some(pickup) = self.take_cache(reach) {
            let tow = tow_range && !within(player - pickup.pos, 18);
            if let Some(slot) = self.sea.loot.iter_mut().find(|p| tow && p.is_none()) {
                *slot = Some(pickup);
            } else {
                open = self.award(pickup);
            }
        }
        for i in 0..self.sea.loot.len() {
            let Some(mut item) = self.sea.loot[i] else {
                continue;
            };
            item.age = item.age.saturating_add(1);
            if item.kind == Prize::Pearl && item.age >= 300 {
                self.sea.loot[i] = None;
                self.sea.burst(Effect::Spray, item.pos);
                continue;
            }
            let delta = player - item.pos;
            if item.towed || within(delta, reach) {
                if self.roaming() && !self.sea.clear_path(player, item.pos) {
                    item.towed = false;
                    self.sea.loot[i] = Some(item);
                    continue;
                }
                if tow_range && !within(delta, 18) {
                    item.towed = true;
                    item.pos += unit(delta) * Fixed::from_int(4);
                } else {
                    self.sea.loot[i] = None;
                    open |= self.award(item);
                    continue;
                }
            }
            self.sea.loot[i] = Some(item);
        }
        if open {
            self.workshop(false);
        }
    }

    fn award(&mut self, item: super::Pickup) -> bool {
        let mut open = false;
        let effect = match item.kind {
            Prize::Sailor => {
                self.fulfil(super::Job::Rescue, 1);
                self.trip.catch = self
                    .trip
                    .catch
                    .saturating_add(4 * u16::from(self.skill(Companion::Butterfly)));
                let limit = self.home.max_hearts();
                self.home.rescues = self.home.rescues.saturating_add(1);
                self.inform(
                    if self.home.max_hearts() > limit {
                        Notice::Vitality
                    } else if self.trip.hearts == limit {
                        Notice::Safe
                    } else {
                        Notice::Rescue
                    },
                    98,
                );
                self.trip.hearts = (self.trip.hearts + 1).min(self.home.max_hearts());
                Effect::Heart
            }
            Prize::Heart => {
                if self.trip.hearts < self.home.max_hearts() {
                    self.trip.hearts += 1;
                    self.inform(Notice::Heal, 48);
                } else {
                    self.trip.catch = self.trip.catch.saturating_add(2);
                }
                Effect::Heart
            }
            Prize::Logs | Prize::Chest | Prize::Pearl => {
                let bonus = match item.kind {
                    // Keep the two-bundle opening lesson intact.
                    Prize::Logs if self.home.built != 0 => {
                        1 + u16::from(self.skill(Companion::Clown))
                    }
                    Prize::Logs => 1,
                    Prize::Pearl => 8,
                    _ => 5,
                };
                self.fulfil(super::Job::Timber, bonus as u8);
                self.sea.caught = self.sea.caught.saturating_add(bonus);
                self.trip.catch = self.trip.catch.saturating_add(bonus);
                if item.kind == Prize::Logs && self.sea.high {
                    self.picked_wood();
                }
                if item.kind == Prize::Logs && self.home.built != 0 && !self.sea.high {
                    let n = &mut self.outfit.offers.bundles;
                    *n = (*n + 1).min(self.trip.catch.min(3) as u8);
                }
                if !self.sea.high
                    && self.home.built == 0
                    && self.home.timber.saturating_add(self.trip.catch) >= 20
                {
                    open = true;
                }
                if item.kind != Prize::Logs {
                    if item.kind == Prize::Chest {
                        Effect::Treasure
                    } else {
                        Effect::Gold
                    }
                } else {
                    Effect::Plank
                }
            }
        };
        self.sound(if matches!(effect, Effect::Gold | Effect::Treasure) {
            Cue::Star
        } else {
            Cue::Pick
        });
        self.sea.burst(effect, item.pos);
        open
    }
}
