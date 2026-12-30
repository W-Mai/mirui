//! Collision response. Special marbles alter a contact, never add a second
//! simulated body. Links and blasts resolve immediately on this floor.
use super::{
    Cue, Kind, Marble, Shot, Theme, Vec2, Workshop, f,
    motion::{Contact, Ride, SETTLE, offset},
    point,
};
use crate::types::Fixed;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    Spark,
    Burst,
    Flash,
    Arc,
    Flame,
    Shield,
    Lift,
    Star,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Impact {
    pub(crate) at: Vec2,
    pub(crate) end: Vec2,
    pub(crate) kind: Effect,
    pub(crate) life: u8,
}

impl Workshop {
    pub(super) fn fx(&mut self, kind: Effect, at: Vec2, end: Vec2) {
        self.effects[self.impact_id as usize % self.effects.len()] = Some(Impact {
            at,
            end,
            kind,
            life: 30,
        });
        self.impact_id = self.impact_id.wrapping_add(1);
    }

    fn damage(&mut self, floor: usize, index: usize, direct: bool, flank: bool) -> bool {
        let p = self.rooms[floor].parts()[index];
        if p.hp == 0 || !p.objective() {
            return false;
        }
        let at = self.rooms[floor].center(p, self.tick) + offset(floor);
        let boss = p.kind == Kind::Boss;
        if boss && p.shield && !direct {
            self.fx(Effect::Shield, at, at);
            return false;
        }
        if boss && self.run.theme == Theme::Vinyl && (!direct || self.rooms[floor].others(index)) {
            self.fx(Effect::Shield, at, at);
            return false;
        }
        let target = &mut self.rooms[floor].parts_mut()[index];
        target.flash = 24;
        if p.shield && (boss || !flank) {
            target.shield = false;
            self.fx(Effect::Shield, at, at);
            self.cue(Cue::Crack);
            return false;
        }
        target.hp -= 1;
        if target.hp == 0 {
            self.fx(Effect::Burst, at, at);
            self.cue(Cue::Break);
        } else {
            self.fx(Effect::Flash, at, at);
            self.cue(Cue::Hit);
        }
        true
    }

    fn blast(&mut self, floor: usize, center: Vec2, radius: i32, skip: usize) {
        let room = offset(floor);
        self.fx(Effect::Flame, center, center);
        for n in 0..self.rooms[floor].parts().len() {
            let p = self.rooms[floor].parts()[n];
            if n == skip || p.hp == 0 || !p.objective() || p.flash > 0 {
                continue;
            }
            let d = self.rooms[floor].center(p, self.tick) + room - center;
            if d.dot(d) <= f(radius * radius) {
                self.damage(floor, n, false, false);
            }
        }
    }

    fn burn(&mut self, floor: usize, origin: Vec2) {
        for n in 0..self.rooms[floor].parts().len() {
            let p = self.rooms[floor].parts()[n];
            if p.kind == Kind::Lantern && p.hp > 0 {
                let at = self.rooms[floor].center(p, self.tick) + offset(floor);
                self.rooms[floor].parts_mut()[n].hp = 0;
                self.fx(Effect::Arc, origin, at);
                self.blast(floor, at, 51, n);
            }
        }
    }

    fn circuit(&mut self, floor: usize, origin: usize, from: Vec2, coils: bool) {
        let room = &self.rooms[floor];
        let mut last = from;
        let mut visited = 1u32 << origin;
        let mut jump = None;
        let mut links = [None; 4];
        for link in &mut links {
            let mut nearest = f(if coils { 300 * 300 } else { 110 * 110 });
            let mut next = None;
            for (i, &p) in room.fixed_parts().iter().enumerate() {
                if p.hp == 0 || visited & (1 << i) != 0 {
                    continue;
                }
                let at = room.center(p, self.tick) + offset(floor);
                let d = at - last;
                let r = d.dot(d);
                if p.objective() && r < f(91 * 91) && jump.is_none_or(|(_, _, dist)| r < dist) {
                    jump = Some((i, last, r));
                }
                if p.kind == if coils { Kind::Coil } else { Kind::Peg } && r > f(4) && r < nearest {
                    next = Some((i, at));
                    nearest = r;
                }
            }
            let Some((i, at)) = next else {
                break;
            };
            visited |= 1 << i;
            *link = Some((last, at));
            last = at;
        }
        for (a, b) in links.into_iter().flatten() {
            self.fx(Effect::Arc, a, b);
        }
        if let Some((index, start, _)) = jump {
            let dest = self.rooms[floor].center(self.rooms[floor].parts()[index], self.tick)
                + offset(floor);
            self.fx(Effect::Arc, start, dest);
            self.damage(floor, index, false, true);
            if !coils && self.run.upgraded(Marble::Volt) {
                let room = &self.rooms[floor];
                let second = room
                    .parts()
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(i, p)| *i != index && p.objective() && p.hp != 0)
                    .map(|(j, p)| (j, room.center(p, self.tick) + offset(floor)))
                    .min_by_key(|(_, v)| (*v - dest).length().to_bits());
                if let Some((j, to)) = second {
                    self.fx(Effect::Arc, dest, to);
                    self.damage(floor, j, false, true);
                }
            }
        }
        self.cue(Cue::Arc);
    }

    fn portal(&mut self, shot: &mut Shot, hit: Contact) {
        let room = &self.rooms[hit.floor];
        let Some((i, &partner)) = room
            .parts()
            .iter()
            .enumerate()
            .find(|(j, q)| q.kind == Kind::Warp && *j != hit.index)
        else {
            return;
        };
        let at = room.center(partner, self.tick) + offset(hit.floor);
        let dir = if partner.x < 128 { 1 } else { -1 };
        self.fx(Effect::Lift, shot.pos, shot.pos);
        self.fx(Effect::Lift, at, at);
        self.rooms[hit.floor].parts_mut()[i].flash = 22;
        shot.pos = at;
        shot.vel = Vec2::new(f(dir) * Fixed::from_bits(364), -f(4));
        shot.leaving = Some((hit.floor, i));
        self.trail = [at; 8];
        self.cue(Cue::Launch);
    }

    pub(super) fn strike(&mut self, shot: &mut Shot, hit: Contact) {
        use Kind::*;
        let (i, j) = (hit.floor, hit.index);
        let p = self.rooms[i].parts()[j];
        let center = self.rooms[i].center(p, self.tick) + offset(i);
        let incoming = shot.vel;
        let speed = incoming.dot(hit.normal);
        let power = self.current();
        let theme = self.run.theme;
        if speed < Fixed::ZERO && p.flash < 10 {
            if p.kind == Rebound && p.r >= 8 && shot.age < SETTLE && shot.boosts < 3 {
                shot.leaving = Some((i, j));
                shot.boosts += 1;
                self.rooms[i].parts_mut()[j].flash = 18;
                shot.vel.y = -f(4);
                shot.vel.x = f(p.side()) + incoming.x.clamp(-f(2), f(2)) / 2;
                self.fx(Effect::Lift, center, center);
                self.cue(Cue::Spring);
                return;
            }
            if p.kind == Bend {
                shot.enter_bend(p, center, hit);
                self.rooms[i].parts_mut()[j].flash = 18;
                self.fx(Effect::Lift, center, center);
                self.cue(Cue::Spring);
                return;
            }
            if p.kind == Warp && shot.boosts < 3 && shot.age < SETTLE {
                shot.boosts += 1;
                self.portal(shot, hit);
                return;
            }
            self.fx(Effect::Spark, shot.pos, shot.pos);
            self.rooms[i].parts_mut()[j].flash = 18;
            if p.objective() {
                let drill = power == Marble::Iron && self.run.upgraded(power);
                let pierce =
                    power == Marble::Iron && !shot.pierced && (p.shield || drill) && p.kind != Boss;
                let flank = hit.normal.y < Fixed::from_bits(-30) && theme != Theme::Windows;
                if theme == Theme::Windows && p.shield && hit.close {
                    self.rooms[i].parts_mut()[j].shield = false;
                    self.fx(Effect::Star, center, center);
                }
                if theme == Theme::Theatre && p.kind == Boss && p.shield && !hit.close {
                    self.fx(Effect::Shield, center + point(0, 18), center);
                    self.cue(Cue::Hit);
                } else {
                    self.damage(i, j, true, flank || pierce);
                }
                if pierce {
                    shot.pierced = true;
                    if drill && p.hp > 1 {
                        self.damage(i, j, true, true);
                    }
                    shot.leaving = Some((i, j));
                    self.rooms[i].parts_mut()[j].shield = false;
                    return;
                }
            } else {
                self.cue(Cue::Hit);
            }
            match p.kind {
                Boost => {
                    // These small breakaways give a clean through shot.
                    // Keep the chosen heading and kick the ball back up
                    // only if it was already dropping.
                    self.rooms[i].parts_mut()[j].hp = 0;
                    self.fx(Effect::Star, center, center);
                    self.cue(Cue::Crack);
                    if shot.cleared {
                        return;
                    }
                    if shot.age < SETTLE {
                        shot.vel.x = (incoming.x * Fixed::from_bits(304)).clamp(-f(4), f(4));
                        shot.vel.y = -(incoming.y.abs() + Fixed::ONE).clamp(f(2), f(5));
                        return;
                    }
                }
                Panel | Lantern => {
                    self.rooms[i].parts_mut()[j].hp = 0;
                    if p.kind == Lantern {
                        if power == Marble::Ember {
                            self.burn(i, center);
                        }
                        self.blast(i, center, if power == Marble::Ember { 51 } else { 38 }, j);
                    } else {
                        self.fx(Effect::Burst, center, center);
                    }
                    self.cue(Cue::Crack);
                }
                Coil => self.circuit(i, j, center, true),
                Peg if power == Marble::Volt && !shot.voltage => {
                    shot.voltage = true;
                    self.circuit(i, j, center, false);
                }
                Magnet => {
                    for q in self.rooms[i].parts_mut() {
                        if q.shield {
                            q.shield = false;
                            q.flash = 22;
                        }
                    }
                    self.fx(Effect::Shield, center, center);
                }
                Pad if theme == Theme::Pond => {
                    let pad = &mut self.rooms[i].parts_mut()[j];
                    pad.flip = !p.flip;
                    pad.dy = -p.dy;
                }
                Chute => {
                    let last = self.rooms[i]
                        .parts()
                        .iter()
                        .enumerate()
                        .filter(|(_, q)| q.hp > 0 && q.objective())
                        .min_by_key(|(_, q)| (q.x - p.x).abs())
                        .map(|(k, q)| (k, self.rooms[i].center(*q, self.tick)));
                    if let Some((k, q)) = last {
                        self.fx(Effect::Arc, center, q + offset(i));
                        self.damage(i, k, false, false);
                    }
                }
                _ => {}
            }
            if power == Marble::Ember
                && !shot.fire
                && (p.objective() || matches!(p.kind, Panel | Lantern | Peg))
            {
                shot.fire = true;
                let reach = if self.run.upgraded(Marble::Ember) {
                    106
                } else {
                    65
                };
                self.blast(i, center, reach, j);
            }
        }
        shot.pos += hit.normal * (hit.depth + Fixed::from_bits(4));
        if speed >= Fixed::ZERO {
            return;
        }
        if shot.age > SETTLE {
            let side = if hit.normal.y < -Fixed::HALF {
                i32::from(shot.drift)
            } else if hit.normal.x.is_negative() {
                -1
            } else {
                1
            };
            let v = point(side * 3, 4);
            shot.vel = v - hit.normal * v.dot(hit.normal).min(Fixed::ZERO);
            if shot.vel.length() < Fixed::ONE {
                shot.vel = Vec2::new(-hit.normal.y, hit.normal.x) * f(side * 2);
            }
            return;
        }
        shot.vel = shot.vel - hit.normal * (speed * Fixed::from_bits(467));
        let ramp = p.kind == Ramp && self.run.spring > 0 && !shot.spring;
        if (ramp || matches!(p.kind, Pad | Thread | Roll | Hoop | Kicker | Chute))
            && shot.boosts < 3
            && p.flash < 10
            && shot.age < SETTLE
        {
            let sign = if p.x > 128 { -1 } else { 1 };
            let side = f(sign);
            let mut lift = Fixed::from_bits(1024);
            // A pad launches through its own surface. Its neighbours stay solid,
            // even while this ball is still clearing the pad.
            shot.leaving = Some((i, j));
            if self.run.spring > 0 && !shot.spring {
                shot.spring = true;
                lift += Fixed::from_bits(100 * i32::from(self.run.spring));
            }
            shot.boosts += 1;
            shot.vel = match p.kind {
                Thread => Vec2::new(hit.along * 3, -lift + hit.along.abs()),
                Pad if theme == Theme::Pond => {
                    Vec2::new(if p.dy > 0 { f(3) } else { -f(3) }, -lift + Fixed::ONE)
                }
                Roll | Chute => {
                    let down = if p.dy > 0 { 1 } else { -1 };
                    let exit = if p.kind == Chute { down } else { -down };
                    let total = if p.kind == Chute { 16 } else { 9 };
                    shot.ride = Some(Ride {
                        start: shot.pos,
                        end: center + p.axis() * f(exit),
                        left: total,
                        total,
                        bend: 0,
                    });
                    if p.kind == Chute {
                        point(exit * 2, 1)
                    } else {
                        Vec2::new(f(exit) * 3, -lift)
                    }
                }
                Hoop => Vec2::new(side * 2, -lift),
                Ramp => Vec2::new(shot.vel.x.clamp(-f(2), f(2)), -lift),
                _ => Vec2::new(side * Fixed::from_bits(200), -lift),
            };
            self.fx(Effect::Lift, center, center);
            self.cue(Cue::Spring);
        }
        // A slow ball balanced on a peg is nudged away from its crown.
        if shot.vel.dot(shot.vel) < Fixed::ONE && hit.normal.y.is_negative() {
            let dx = if hit.normal.x.is_negative() { -1 } else { 1 };
            shot.vel.x = f(dx * 2);
            shot.vel.y = shot.vel.y.min(Fixed::ZERO);
        }
    }
}
