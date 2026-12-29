//! Telegraph before contact. A parried shot waits at the shell until the
//! next stroke. The reflected path aims for the moving lantern on its own.
use super::sea::{pos, unit, within};
use super::{
    Ammo, Companion, Cue, DASH, Effect, Enemy, Foe, Gear, Hull, Move, Notice, Prize, Route, Shot,
    Town, Vec2, Weather,
};
use crate::types::Fixed;

impl Town {
    fn level(&self) -> u16 {
        (self.home.towns().min(5) + self.trip.cleared.min(12)) as u16
    }

    pub(super) fn full(&self) -> bool {
        let boss = self.sea.boss.locks > 0;
        let level = self.level();
        let cap = if boss {
            2
        } else if !self.sea.high {
            1
        } else {
            4 + (level as usize / 2).min(4)
        };
        self.sea.foes.iter().flatten().count() >= cap
    }

    pub(super) fn spawn_enemy(&mut self) {
        let boss = self.sea.boss.locks > 0;
        let level = self.level();
        self.sea.spawn = if boss {
            226
        } else if !self.sea.high {
            390
        } else {
            156 - level * 4
        };
        if self.full() {
            return;
        }
        let Some(slot) = self.sea.foes.iter().position(Option::is_none) else {
            return;
        };
        let intro = self.trip.cleared == 0 && self.home.voyages == 0 && self.sea.elapsed < 450;
        let roll = self.sea.roll(6);
        let kind = match (self.trip.route, roll) {
            _ if intro || !self.sea.high => Foe::Urchin,
            (Route::Cove, 0..=3) | (_, 2) => Foe::Jelly,
            (Route::Mill, 0..=1) | (Route::Fjord, 0..=1) | (_, 4) => Foe::Ray,
            (Route::Caldera | Route::Wreck, 0..=1) | (_, 3) if level != 0 => Foe::Puffer,
            _ => Foe::Urchin,
        };
        let edge = self.sea.roll(4);
        let t = 48 + self.sea.roll(156) as i32;
        let (x, y) = match edge {
            0 => (18, t),
            1 => (238, t),
            2 if !boss => (t, 46),
            _ => (t, 236),
        };
        let mut at = self.sea.size.at(x, y);
        if within(at - self.sea.player.pos, 82) {
            at = self.sea.size.at(256 - x, (268 - y).clamp(55, 226));
        }
        if self.roaming() {
            let clear = |spot| {
                !within(spot - self.sea.player.pos, 72)
                    && (kind == Foe::Urchin || self.sea.depth(spot) >= 5)
                    && self.sea.obstruction(spot, 11).is_none()
                    && self
                        .sea
                        .foes
                        .iter()
                        .flatten()
                        .all(|other| !within(other.pos - spot, 26))
            };
            if !clear(at) {
                let Some(q) = [
                    pos(0, 38),
                    pos(0, -38),
                    pos(42, 0),
                    pos(-42, 0),
                    pos(44, 36),
                    pos(-44, -36),
                ]
                .into_iter()
                .map(|shift| self.sea.size.edge(at + shift, 46, 17))
                .find(|&p| clear(p)) else {
                    self.sea.spawn = 12;
                    return;
                };
                at = q;
            }
        }
        let elite = level >= 3 && self.sea.roll(5) == 0;
        self.sea.skills.spawned(slot);
        self.sea.foes[slot] = Some(Enemy {
            rush: 0,
            kind,
            mode: Move::Swim,
            pos: at,
            aim: unit(self.sea.player.pos - at),
            hp: if kind == Foe::Puffer { 5 } else { 3 } + u8::from(elite) * 2,
            elite,
            time: 32,
            hurt: 0,
        });
        self.sea.burst(Effect::Spray, at);
    }

    fn nearest(&self, origin: Vec2, range: i32, except: Option<usize>) -> Option<usize> {
        let mut best = Fixed::from_int(range * range);
        let mut target = None;
        for (i, slot) in self.sea.foes.iter().enumerate() {
            let Some(enemy) = slot else { continue };
            if except == Some(i) || enemy.mode == Move::Thrown || self.sea.player.thrown == Some(i)
            {
                continue;
            }
            let d = origin - enemy.pos;
            let distance = d.dot(d);
            if distance < best && (!self.roaming() || self.sea.clear_path(origin, enemy.pos)) {
                best = distance;
                target = Some(i);
            }
        }
        target
    }

    pub(super) fn strike(&mut self, slot: usize, damage: u8) {
        let Some(foe) = &mut self.sea.foes[slot] else {
            return;
        };
        let at = foe.pos;
        foe.hp = foe.hp.saturating_sub(damage);
        foe.hurt = 7;
        if foe.hp == 0 {
            let drop = if foe.elite {
                Prize::Chest
            } else if self.sea.kills % 5 == 3 && self.trip.hearts < self.home.max_hearts() {
                Prize::Heart
            } else {
                Prize::Logs
            };
            self.fulfil(super::Job::Escort, 1);
            self.sea.kills = self.sea.kills.saturating_add(1);
            self.sea.foes[slot] = None;
            self.sea.burst(Effect::Gold, at);
            self.sea.drop_at(drop, self.sea.size.edge(at, 56, 18));
            self.sound(Cue::Knock);
        } else {
            self.sea.burst(Effect::Hit, at);
        }
    }

    fn shoot(&mut self, kind: Ammo, at: Vec2, velocity: Vec2) {
        let slot = self.sea.shots.iter().position(Option::is_none).or_else(|| {
            matches!(kind, Ammo::Return | Ammo::Fire)
                .then(|| {
                    self.sea
                        .shots
                        .iter()
                        .position(|s| {
                            s.is_some_and(|s| matches!(s.kind, Ammo::Spine | Ammo::Friend))
                        })
                        .or_else(|| {
                            self.sea
                                .shots
                                .iter()
                                .position(|s| s.is_some_and(|s| s.kind == Ammo::Spark))
                        })
                        .or_else(|| {
                            (kind == Ammo::Return).then(|| {
                                self.sea
                                    .shots
                                    .iter()
                                    .position(|s| s.is_some_and(|s| s.kind == Ammo::Fire))
                                    .unwrap_or(0)
                            })
                        })
                })
                .flatten()
        });
        if let Some(slot) = slot {
            self.sea.shots[slot] = Some(Shot {
                kind,
                pos: at,
                velocity,
                ttl: if matches!(kind, Ammo::Return | Ammo::Fire) {
                    220
                } else {
                    95
                },
            });
        }
    }

    fn fire_at(&mut self, origin: Vec2, range: i32, friend: bool) {
        let Some(idx) = self.nearest(origin, range, None) else {
            return;
        };
        let foe = self.sea.foes[idx].unwrap();
        let dir = unit(foe.pos - origin);
        if friend {
            self.shoot(Ammo::Friend, origin, dir * Fixed::from_int(3));
        } else {
            let forward = dir * Fixed::from_ratio(19, 5);
            let side = Vec2::new(-dir.y, dir.x) * Fixed::from_ratio(7, 10);
            for velocity in [forward - side, forward, forward + side] {
                self.shoot(Ammo::Spine, origin, velocity);
            }
            self.sea.player.recoil = 38 - 7 * self.skill(Companion::Jelly);
        }
    }

    fn blueprints(&mut self, gear: Gear) {
        if self.home.plans & gear.bit() == 0 {
            self.home.plans |= gear.bit();
            self.inform(
                if gear == Gear::Lamp {
                    Notice::NewLamp
                } else {
                    Notice::NewMallet
                },
                125,
            );
            self.sound(Cue::Star);
        }
    }

    // Signal close to impact, after the attacker commits to a direction.
    fn cue_guard(&mut self, fire: bool) {
        let p = &self.sea.player;
        if p.ready != 0
            || p.guard != 0
            || p.dash != 0
            || p.protection != 0
            || (!fire && (self.home.befriended >= 3 || self.sea.boss.locks > 0))
            || !matches!(
                self.notice,
                Notice::None
                    | Notice::High
                    | Notice::Locks
                    | Notice::Cracked
                    | Notice::Island
                    | Notice::Shoal
            )
        {
            return;
        }
        self.inform(Notice::Parry, 29);
    }

    // Guard consumes the first contact, even when several attacks overlap.
    fn contact(&mut self, foe: Option<usize>, shot: Option<Ammo>) -> bool {
        let grace = 25 * self.skill(Companion::Puffer);
        if self.notice == Notice::Parry {
            self.inform(Notice::None, 0);
        }
        let p = &mut self.sea.player;
        let at = p.pos;
        if p.guard > 0 {
            p.guard = 0;
            p.ready = if self.home.assist { 78 } else { 50 };
            p.protection = 22;
            p.flash = 0;
            p.fire = shot == Some(Ammo::Fire);
            p.thrown = foe;
            if self.home.hull() == Hull::Vault {
                p.stored = 1
            }
            if self.home.has(Gear::Lamp) {
                p.charged = 125;
            }
            self.blocked(at);
            self.fulfil(super::Job::Guard, 1);
            self.sea.burst(Effect::Shield, at);
            self.sound(Cue::Brace);
            self.inform(
                if self.sea.player.fire {
                    Notice::Reflect
                } else {
                    Notice::Swipe
                },
                50,
            );
            if shot == Some(Ammo::Spark) {
                self.blueprints(Gear::Lamp);
            }
            if let Some(enemy) = foe.and_then(|slot| self.sea.foes[slot]) {
                if enemy.kind == Foe::Puffer {
                    self.blueprints(Gear::Mallet);
                }
                if enemy.kind == Foe::Urchin {
                    self.home.befriended = self.home.befriended.saturating_add(1);
                    if self.home.befriended == 3 {
                        self.inform(Notice::Pet, 100);
                    }
                }
            }
            return true;
        }
        if p.protection == 0 && p.dash == 0 && p.ready == 0 {
            if self.ledger.loaded(super::Game::Fishing) {
                self.ledger.active &= !super::Game::Fishing.bit();
                p.protection = 90;
                self.sea.burst(Effect::Shield, at);
                self.sound(Cue::Brace);
                return false;
            }
            p.flash = 38;
            p.protection = grace + if self.home.assist { 125 } else { 88 };
            self.trip.hearts = self.trip.hearts.saturating_sub(1);
            self.sea.burst(Effect::Hit, at);
            self.sound(Cue::Splash);
            if self.trip.hearts == 1 {
                self.inform(Notice::Last, 70);
            }
        }
        false
    }

    pub(super) fn counter(&mut self, dir: Vec2) {
        let player = &mut self.sea.player;
        if player.dash > 0 {
            return;
        }
        let at = player.pos;
        if player.ready == 0 {
            player.stored = player.stored.saturating_sub(1);
        }
        player.ready = 0;
        player.guard = 0;
        player.distance = Fixed::ZERO;
        let echo = core::mem::take(&mut player.fire);
        let thrown = player.thrown.take();
        if echo {
            let aim = unit(self.sea.kraken() - at);
            self.shoot(Ammo::Return, at, aim * Fixed::from_int(6));
            self.turned(at, Some(aim));
            self.sea.player.protection = 40;
        } else {
            if let Some(enemy) = thrown.and_then(|slot| self.sea.foes[slot].as_mut()) {
                enemy.mode = Move::Thrown;
                enemy.time = 18;
                enemy.aim = dir;
            }
            let p = &mut self.sea.player;
            if self.home.hull() == Hull::Swift && p.combo == 0 {
                p.combo = 1;
                p.stored = 1;
            } else {
                p.combo = 0;
            }
            p.dash = DASH;
            p.velocity = dir * Fixed::from_int(if self.home.has(Gear::Sail) { 8 } else { 6 });
            p.facing = dir;
            p.protection = 24;
            self.turned(at, None);
        }
        if matches!(self.notice, Notice::Reflect | Notice::Swipe) {
            self.inform(Notice::None, 0)
        }
        self.sea.burst(Effect::Dodge, at);
        self.sound(Cue::Wave);
    }

    fn automatic(&mut self) {
        let p = &self.sea.player;
        let at = p.pos;
        if p.guard > 0 || p.ready != 0 {
            return;
        }
        if p.dash > 0 {
            let hammer = self.home.has(Gear::Mallet);
            if let Some(i) = self.nearest(at, if hammer { 32 } else { 23 }, None) {
                let armored = self.sea.foes[i].is_some_and(|e| e.kind == Foe::Puffer);
                self.player_hit(Some(i));
                self.strike(i, if hammer { 8 } else { 4 });
                if armored && hammer {
                    self.sea.player.recoil = 0;
                }
            }
            if hammer && self.home.has(Gear::Sail) && self.sea.player.dash == 1 {
                self.sea.burst(Effect::Shield, at);
                for i in 0..self.sea.foes.len() {
                    let Some(mut foe) = self.sea.foes[i] else {
                        continue;
                    };
                    if within(foe.pos - at, 49)
                        && (!self.roaming() || self.sea.clear_path(at, foe.pos))
                    {
                        foe.aim = unit(foe.pos - at);
                        foe.mode = Move::Thrown;
                        foe.time = 12;
                        self.sea.foes[i] = Some(foe);
                    }
                }
            }
        } else if p.pinch == 0 {
            if let Some(i) = self.nearest(at, 30, None) {
                self.sea.player.pinch = 26;
                self.player_hit(None);
                self.strike(i, 1 + self.skill(Companion::Lion));
            }
        }
        if self.home.has(Gear::Cannon) && self.sea.player.recoil == 0 {
            self.fire_at(at, 127, false);
        }
        if self.home.towns() != 0 && self.sea.elapsed % self.home.escort_interval() == 0 {
            for origin in self.sea.escorts.into_iter().flatten() {
                self.fire_at(origin, 165, true);
            }
        }
        let ray = self.skill(Companion::Ray);
        if ray > 0 && self.sea.elapsed % (125 - u16::from(ray) * 25) == 0 {
            self.fire_at(at, 124, true);
        }
        if self.home.befriended >= 3 && self.sea.elapsed % 77 == 0 {
            self.fire_at(self.pet(), 116, true);
        }
    }

    fn lock_hit(&mut self) {
        if self.sea.boss.locks == 0 {
            return;
        }
        self.sea.boss.locks -= 1;
        if self.sea.boss.locks != 0 {
            self.picked_wood();
        }
        self.sea.boss.hurt = 32;
        self.sea.burst(Effect::Break, self.sea.kraken());
        self.sound(Cue::Knock);
        if self.sea.boss.locks == 0 {
            self.sea.boss.wing = 0;
            self.sea.shots.fill(None);
            self.sea.foes.fill(None);
            self.sea.player.protection = 50;
            self.inform(Notice::Split, 45);
        }
    }

    fn projectiles(&mut self) {
        for i in 0..self.sea.shots.len() {
            let Some(mut shot) = self.sea.shots[i].take() else {
                continue;
            };
            shot.ttl -= 1;
            if shot.kind == Ammo::Return {
                shot.velocity = unit(self.sea.kraken() - shot.pos) * Fixed::from_int(6)
            }
            let prev = shot.pos;
            shot.pos += shot.velocity;
            if shot.ttl == 0 || !self.sea.size.inside(shot.pos) {
                continue;
            }
            if self.roaming() && !self.sea.clear_path(prev, shot.pos) {
                self.sea.burst(Effect::Chip, prev);
                continue;
            }
            match shot.kind {
                Ammo::Fire | Ammo::Spark => {
                    let remaining = self.sea.player.pos - shot.pos;
                    if within(remaining, 68)
                        && shot.velocity.dot(remaining) > Fixed::ZERO
                        && (!self.roaming() || self.sea.clear_path(shot.pos, self.sea.player.pos))
                    {
                        self.cue_guard(shot.kind == Ammo::Fire);
                    }
                    if within(self.sea.player.pos - shot.pos, 18)
                        && (!self.roaming() || self.sea.clear_path(shot.pos, self.sea.player.pos))
                    {
                        self.contact(None, Some(shot.kind));
                        continue;
                    }
                }
                Ammo::Return => {
                    if within(shot.pos - self.sea.kraken(), 16) {
                        self.lock_hit();
                        continue;
                    }
                }
                Ammo::Spine | Ammo::Friend => {
                    if let Some(j) = self.nearest(shot.pos, 13, None) {
                        if shot.kind == Ammo::Spine {
                            self.player_hit(None);
                        } else {
                            self.ally_hit();
                        }
                        self.strike(j, 1);
                        if self.sea.player.charged != 0 && shot.kind == Ammo::Spine {
                            if let Some(k) = self.nearest(shot.pos, 74, Some(j)) {
                                self.sea.burst(Effect::Zap, self.sea.foes[k].unwrap().pos);
                                self.strike(k, 2);
                            }
                        }
                        continue;
                    }
                }
            }
            self.sea.shots[i] = Some(shot);
        }
    }

    fn move_foe(&mut self, i: usize, mut foe: Enemy) {
        let before = foe.pos;
        let delta = self.sea.player.pos - foe.pos;
        let reach = if foe.kind == Foe::Jelly { 143 } else { 81 };
        foe.hurt = foe.hurt.saturating_sub(1);
        foe.time = foe.time.saturating_sub(1);
        let quick = self.level() as i32 + 6 * i32::from(foe.elite);
        match foe.mode {
            Move::Swim => {
                foe.aim = unit(delta);
                if foe.time == 0
                    && within(delta, reach)
                    && (!self.roaming() || self.sea.clear_path(foe.pos, self.sea.player.pos))
                {
                    foe.mode = Move::Warn;
                    foe.time = if foe.kind == Foe::Ray { 26 } else { 38 };
                } else {
                    let speed = if !self.sea.high {
                        26
                    } else if foe.kind == Foe::Ray {
                        76
                    } else {
                        46
                    };
                    foe.pos += foe.aim * Fixed::from_ratio(speed + quick, 100);
                }
            }
            Move::Warn => {
                if foe.time > 9 {
                    foe.aim = unit(delta);
                }
                if foe.time == 0 {
                    if foe.kind == Foe::Jelly {
                        self.shoot(Ammo::Spark, foe.pos, foe.aim * Fixed::from_ratio(9, 5));
                        foe.mode = Move::Stun;
                        foe.time = 64;
                    } else {
                        foe.mode = Move::Charge;
                        foe.time = 36;
                    }
                }
            }
            Move::Charge => {
                let speed = if foe.kind == Foe::Ray { 360 } else { 252 };
                foe.pos += foe.aim * Fixed::from_ratio(speed + quick * 3, 100);
                let blocked = self.roaming() && self.sea.obstruction(foe.pos, 10).is_some();
                if !blocked
                    && within(self.sea.player.pos - foe.pos, 82)
                    && delta.dot(foe.aim) > Fixed::ZERO
                    && (!self.roaming() || self.sea.clear_path(foe.pos, self.sea.player.pos))
                {
                    self.cue_guard(false);
                }
                if blocked {
                    foe.mode = Move::Stun;
                    foe.pos = before;
                    foe.time = 44;
                    foe.aim = -foe.aim;
                    self.sea.burst(Effect::Chip, before);
                    self.sound(Cue::Knock);
                } else if within(self.sea.player.pos - foe.pos, 18) {
                    let caught = self.contact(Some(i), None);
                    foe.mode = Move::Stun;
                    foe.time = if caught { 85 } else { 51 };
                    if !caught {
                        foe.aim = -foe.aim;
                    }
                } else if foe.time == 0 {
                    foe.mode = Move::Stun;
                    foe.time = 28;
                }
            }
            Move::Stun => {
                if self.sea.player.thrown != Some(i) {
                    if foe.time == 0 {
                        foe.mode = Move::Swim;
                        foe.time = 33;
                    } else if foe.time > 34 {
                        foe.pos += (-unit(delta)) * Fixed::ONE;
                    }
                }
            }
            Move::Thrown => {
                foe.pos += foe.aim * Fixed::from_int(6);
                let wall = if self.roaming() {
                    self.sea.obstruction(foe.pos, 10).is_some()
                } else {
                    self.sea.size.edge(foe.pos, 40, 12) != foe.pos
                };
                if wall {
                    foe.pos = before;
                    self.sea.burst(Effect::Chip, before);
                }
                let hit = self.nearest(foe.pos, 24, Some(i));
                if let Some(j) = hit {
                    self.strike(j, 5)
                }
                if wall || hit.is_some() || foe.time == 0 {
                    self.sea.foes[i] = Some(foe);
                    self.strike(i, 10);
                    return;
                }
            }
        }
        if foe.rush != 0
            && self.sea.foes[i].is_some_and(|e| e.mode == Move::Charge)
            && foe.mode == Move::Stun
        {
            if foe.rush == 1 && self.sea.player.thrown != Some(i) {
                foe.rush = 2;
                foe.mode = Move::Warn;
                foe.time = 30;
                foe.aim = unit(self.sea.player.pos - foe.pos);
            } else {
                foe.rush = 1;
            }
        }
        if self.home.has(Gear::Net)
            && self.home.has(Gear::Lamp)
            && self.sea.player.charged != 0
            && foe.kind != Foe::Puffer
            && within(delta, 88)
            && foe.mode == Move::Swim
            && (!self.roaming() || self.sea.clear_path(foe.pos, self.sea.player.pos))
        {
            foe.pos += unit(delta) * Fixed::ONE;
        }
        if self.roaming() {
            if let Some(wall) = self.sea.obstruction(foe.pos, 10) {
                let next = wall.slide(before, foe.pos, 10, foe.mode == Move::Swim);
                foe.pos = if self.sea.obstruction(next, 10).is_none() {
                    next
                } else {
                    before
                };
            }
            if foe.kind != Foe::Urchin && self.sea.front().is_some() && self.sea.depth(foe.pos) < 5
            {
                foe.pos = before;
            }
            if self.sea.size.distant(foe.pos, 56) && self.sea.player.thrown != Some(i) {
                self.sea.foes[i] = None;
                return;
            }
        } else {
            foe.pos = self.sea.size.edge(foe.pos, 42, 13);
        }
        self.sea.foes[i] = Some(foe);
    }

    pub(super) fn skirmish(&mut self) {
        if self.trip.leg == 2 && self.sea.high && self.sea.boss.locks == 0 {
            return;
        }
        self.sea.spawn = self.sea.spawn.saturating_sub(1);
        if self.pursue(self.sea.spawn == 0) {
            self.sea.spawn = 156 - self.level() * 4;
        } else if self.sea.spawn == 0 {
            self.spawn_enemy();
        }
        for i in 0..self.sea.foes.len() {
            if let Some(foe) = self.sea.foes[i] {
                self.move_foe(i, foe);
            }
        }
        self.automatic();
        self.projectiles();
        if self.sea.high && self.sea.weather == Weather::Squall && self.trip.leg != 2 {
            match self.sea.elapsed % 291 {
                232 => {
                    self.sea.boss.sweep = self.sea.player.pos;
                    self.inform(Notice::Squall, 59);
                }
                0 => {
                    let at = self.sea.boss.sweep;
                    self.sea.burst(Effect::Zap, at);
                    if within(at - self.sea.player.pos, 23) {
                        self.contact(None, Some(Ammo::Spark));
                    }
                }
                _ => {}
            }
        }
    }

    // The rings and the hit test share these exact centres. Lock the
    // formation at the start of the tell, even if a lock breaks or the
    // player changes assist mode before the arms land.
    pub(crate) fn strikes(&self) -> impl Iterator<Item = Vec2> + use<> {
        let sea = &self.sea;
        let first = sea.size.edge(sea.boss.sweep, self.depth_limit(), 18);
        let flank = sea.boss.paired.then(|| {
            let right = if first.x.to_int() < sea.size.width / 2 {
                1
            } else {
                -1
            };
            let down = if first.y.to_int() < (self.depth_limit() + sea.size.height - 18) / 2 {
                1
            } else {
                -1
            };
            let offset = match self.trip.route {
                Route::Shoal | Route::Mill | Route::Wreck => pos(right * 64, 0),
                Route::Cove | Route::Fjord => pos(0, down * 54),
                Route::Mangrove | Route::Caldera | Route::Temple => pos(right * 46, down * 40),
            };
            first + offset
        });
        core::iter::once(first).chain(flank)
    }

    pub(super) fn octopus(&mut self) {
        self.sea.boss.hurt = self.sea.boss.hurt.saturating_sub(1);
        if self.sea.boss.locks == 0 {
            return;
        }
        self.sea.boss.volley = self.sea.boss.volley.saturating_sub(1);
        self.sea.boss.wing = self.sea.boss.wing.saturating_sub(1);
        if self.sea.boss.volley == 0 {
            let at = self.sea.kraken() + pos(0, 16);
            let dir = unit(self.sea.player.pos - at);
            // Keep the shot reachable even at the far end of a tall screen.
            let speed = ((self.sea.player.pos - at).length() / 115).max(Fixed::from_ratio(11, 5));
            self.shoot(Ammo::Fire, at, dir * speed);
            self.sea.boss.volley = 158 - self.level() * 2;
            self.sound(Cue::Knock);
        }
        if self.sea.boss.volley == 56 && self.sea.boss.locks < 3 {
            self.sea.boss.sweep = self.sea.player.pos;
            self.sea.boss.wing = 54;
            let towns = self.home.towns();
            self.sea.boss.paired =
                !self.home.assist && (towns >= 3 || (towns > 0 && self.sea.boss.locks == 1));
            if self.sea.boss.paired {
                self.sound(Cue::Wave);
            }
        }
        if self.sea.boss.wing == 12 {
            for at in self.strikes() {
                self.sea.burst(Effect::Shield, at);
                if within(at - self.sea.player.pos, 24) {
                    self.contact(None, None);
                }
            }
        }
    }
}
