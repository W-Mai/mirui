use super::sea::{pos, unit, within};
use super::{Cue, Effect, Gear, Notice, Port, Prize, Route, Town, Vec2, Weather};
use crate::types::Fixed;

// Deflect a head-on drag to one side, so a continuous heading can take
// the crab past a whole chain of reefs without pinning it to the first one.
fn slide_around(point: Vec2, centre: Vec2, radius: i32, velocity: Vec2) -> Vec2 {
    let d = point - centre;
    let outward = if within(d, 0) { pos(0, 1) } else { unit(d) };
    let tangent = Vec2::new(-outward.y, outward.x);
    let drift = if tangent.dot(velocity) < 0 {
        -tangent
    } else {
        tangent
    };
    centre + outward * Fixed::from_int(radius + 1) + drift * velocity.length()
}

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
        let sail = self.home.has(Gear::Sail);
        let swinging = self.sea.player.dash != 0;
        let step = self.sea.elapsed;
        let top = self.depth_limit();
        let roaming = self.roaming();
        let p = &mut self.sea.player;
        p.guard = p.guard.saturating_sub(1);
        p.pinch = p.pinch.saturating_sub(1);
        p.hurt = p.hurt.saturating_sub(1);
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
            let speed = Fixed::from_ratio(168 + 20 * i32::from(sail) + 16 * i32::from(gust), 100);
            let turn = if self.trip.route == Route::Fjord {
                5
            } else {
                3
            };
            p.velocity += (dir * speed - p.velocity) / turn.into();
            if within(p.velocity, 0) {
                p.velocity = Vec2::default();
            }
            if !within(dir, 0) {
                p.facing = unit(dir);
            }
        }
        p.sway += (p.facing - p.sway) / Fixed::from_int(5);
        let mut drift = Vec2::default();
        if self.sea.weather == Weather::Current && p.guard == 0 && !swinging {
            let sign = if step % 500 < 250 { 1 } else { -1 };
            drift.x =
                Fixed::from_ratio(i32::from(self.sea.current) * sign, if sail { 8 } else { 3 });
        }
        p.pos += p.velocity + drift;
        if !roaming {
            p.pos = self.sea.size.edge(p.pos, top, 18);
        }
        if roaming && !swinging && !sail {
            for reef in self.sea.coast.nearby(p.pos, 28) {
                let delta = p.pos - reef.base;
                let r = reef.side / 4 + 4;
                if within(delta, r) {
                    p.pos = slide_around(p.pos, reef.base, r, p.velocity);
                    if self
                        .steering
                        .target
                        .is_some_and(|at| within(at - reef.base, r))
                    {
                        self.steering.target = None;
                        self.steering.direction = Vec2::default();
                    }
                }
            }
        }
        let mut smashed = None;
        if !sail || swinging {
            for rock in &mut self.sea.rocks {
                let Some(at) = *rock else { continue };
                let d = p.pos - at;
                if within(d, 19) {
                    if swinging {
                        *rock = None;
                        smashed = Some(at);
                    } else {
                        p.pos = slide_around(p.pos, at, 19, p.velocity);
                        if !roaming {
                            p.pos = self.sea.size.edge(p.pos, top, 18);
                        }
                        if self
                            .steering
                            .target
                            .is_some_and(|goal| within(goal - at, 19))
                        {
                            self.steering.target = None;
                            self.steering.direction = Vec2::default();
                            p.velocity = Vec2::default();
                        }
                    }
                }
            }
        }
        let moved = (p.pos - crab).length();
        if !swinging && !within(dir, 0) {
            p.distance = (p.distance + moved).min(Fixed::from_int(12));
        }
        if moved > Fixed::from_ratio(1, 8) {
            p.feet = p.feet.wrapping_add((moved * 4).round().to_int() as u16);
            if swinging || step % 7 == 0 {
                self.sea.burst(
                    if swinging {
                        Effect::Dodge
                    } else {
                        Effect::Spray
                    },
                    crab,
                );
            }
        }
        if let Some(at) = smashed {
            self.sea.burst(Effect::Break, at);
            self.sea.drop_at(Prize::Chest, at);
            self.sound(Cue::Knock);
        }
        self.follow();
    }

    pub(super) fn gather(&mut self) {
        let net = self.home.has(Gear::Net);
        let sweep = net && self.home.has(Gear::Sail) && self.sea.player.dash > 0;
        let reach = if sweep {
            82
        } else if net {
            55
        } else {
            19
        };
        let player = self.sea.player.pos;
        let mut open = false;
        if let Some(pickup) = self.take_cache(reach) {
            let tow = net && !sweep && !within(player - pickup.pos, 18);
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
                if net && !sweep && !within(delta, 18) {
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
                    Prize::Logs => 1,
                    Prize::Pearl => 8,
                    _ => 5,
                };
                self.sea.caught = self.sea.caught.saturating_add(bonus);
                self.trip.catch = self.trip.catch.saturating_add(bonus);
                if !self.sea.high
                    && self.home.built == 0
                    && self.home.timber.saturating_add(self.trip.catch) >= 20
                {
                    open = true;
                }
                if item.kind != Prize::Logs {
                    Effect::Gold
                } else {
                    Effect::Plank
                }
            }
        };
        self.sound(if effect == Effect::Gold {
            Cue::Star
        } else {
            Cue::Pick
        });
        self.sea.burst(effect, item.pos);
        open
    }

    pub(crate) fn boat(&self, index: usize) -> Vec2 {
        let parity = if index == 0 { 1 } else { -1 };
        let sway = Fixed::sin_deg(Fixed::from_int(i32::from(self.sea.elapsed) * 2));
        let lead = Vec2::new(
            Fixed::from_int(-46 * parity) + sway * 9,
            Fixed::from_int(19) + sway * 11,
        );
        self.sea.size.edge(self.sea.player.pos + lead, 64, 17)
    }
}
