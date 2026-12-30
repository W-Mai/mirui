use super::{
    Cue, Effect, Page, Phase, RISE, Vec2, Workshop, f, motion::MAX_FLIGHT, offset, point, track,
};
use crate::types::Fixed;

impl Workshop {
    pub(super) fn fire(&mut self) {
        if self.hidden || self.page != Page::Play || self.phase != Phase::Ready {
            return;
        }
        self.started = true;
        self.phase = Phase::Flying;
        self.shot = self.launch();
        self.trail.fill(self.shot.pos);
        self.fx(Effect::Flash, self.shot.pos, self.shot.pos);
        self.cue(Cue::Launch);
    }

    fn fly(&mut self) {
        let mut shot = self.shot;
        self.trail.rotate_right(1);
        self.trail[0] = shot.pos;
        let wall = self.advance_shot(&mut shot, self.tick);
        if wall {
            self.fx(Effect::Spark, shot.pos, shot.pos);
            self.cue(Cue::Hit);
        }
        self.clear_exit(&mut shot);
        if let Some(hit) = self.collision(&shot, self.tick) {
            self.strike(&mut shot, hit);
            // Only a contact can clear the table. Don't recycle a winning
            // shot through a spring or a still-lit side entrance.
            if !shot.cleared
                && self.level + 1 == self.run.floors()
                && self.rooms[self.level as usize].targets() == 0
            {
                shot.cleared = true;
                shot.boosts = 3;
            }
        }
        let home = offset(self.level.into()).y;
        let line = track(shot.pos.x, self.half) + home;
        if shot.age >= MAX_FLIGHT {
            // A safety port catches a stalled marble. Never draw it phasing
            // through solid objects or award damage on an emergency return.
            self.fx(Effect::Lift, shot.pos, shot.pos);
            shot.pos.y = line;
            shot.vel = point(0, 1);
            self.trail.fill(shot.pos);
            self.fx(Effect::Lift, shot.pos, shot.pos);
            self.camera = home;
        }
        if shot.pos.y >= line && shot.vel.y.is_positive() {
            shot.pos.y = line;
            let total = 12 + ((shot.pos.x - f(128)).abs().to_int() / 4).min(36) as u8;
            self.phase = Phase::Return {
                start: shot.pos.x,
                time: 0,
                total,
            };
            self.cue(Cue::Catch);
        }
        // A dead zone above the launcher keeps the camera still through
        // ordinary ricochets. Start tracking before the marble leaves view.
        let spare = self.height - f(256);
        let highest = offset(self.run.floors() as usize - 1).y;
        let goal = (shot.pos.y - f(68) + spare).max(highest).min(home);
        if self.camera < home || shot.pos.y < home + f(39) - spare {
            self.camera += (goal - self.camera) / 6;
        }
        self.shot = shot;
    }

    fn home(&mut self) {
        self.spent += 1;
        if self.rooms[self.level as usize].targets() == 0 {
            self.spent = 0;
            self.done();
        } else if self.spent == self.run.capacity() {
            self.spent = 0;
            let room = &self.rooms[self.level as usize];
            if self.run.brake > 0 && room.crossed(room.step) {
                self.run.brake -= 1;
                self.fx(Effect::Shield, self.origin() - point(0, 52), self.origin());
                self.phase = Phase::Load(18);
            } else {
                self.phase = Phase::March(0);
            }
        } else {
            self.phase = Phase::Load(14);
        }
    }

    fn done(&mut self) {
        self.cancel();
        self.cue(Cue::Clear);
        if self.level + 1 < self.run.floors() {
            self.phase = Phase::Climb(0);
        } else {
            self.run.best = self.run.best.max(self.run.stage);
            self.phase = Phase::Won(42);
            self.fx(Effect::Star, self.origin() - point(0, 130), self.origin());
        }
    }

    fn march(&mut self, time: u8) {
        let room = &mut self.rooms[self.level as usize];
        let step = f(room.step.into());
        room.drop = room.drop - step * i32::from(time) / 24 + step * i32::from(time + 1) / 24;
        if time < 23 {
            self.phase = Phase::March(time + 1);
            return;
        }
        if room.crossed(0) {
            self.open(Page::Lost);
            self.cue(Cue::Fall);
            self.save();
            return;
        }
        // When a row reaches a fixture it pushes it out of the way. Don't
        // leave an invisible collision surface underneath the target.
        for i in 0..room.fixed_parts().len() {
            let p = room.parts()[i];
            if p.objective()
                || p.hp == 0
                || matches!(
                    p.kind,
                    super::Kind::Gate | super::Kind::Warp | super::Kind::Bend
                )
            {
                continue;
            }
            if self.run.theme == super::Theme::Vinyl
                && room.center(p, self.tick).y >= f(super::LIMIT)
            {
                room.parts_mut()[i].hp = 0;
                continue;
            }
            let at = room.center(p, self.tick);
            if room.fixed_parts().iter().any(|&q| {
                if !q.objective() || q.hp == 0 {
                    return false;
                }
                let (d, _) = p.closest(room.center(q, self.tick) - at);
                let r = f(i32::from(q.r + p.r));
                d.dot(d) < r * r
            }) {
                room.parts_mut()[i].hp = 0;
            }
        }
        room.fit_rim();
        self.phase = Phase::Load(14);
    }

    pub(super) fn advance(&mut self) {
        // Keep all collision substeps on the way down. Only shorten the
        // wait after a long flight or the final hit on the summit.
        let hurry = self.phase == Phase::Flying
            && (self.shot.age >= 225 || (self.shot.age > 48 && self.shot.cleared));
        self.step();
        if hurry && self.phase == Phase::Flying {
            self.step();
        }
    }

    fn step(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        if self.steering != 0 {
            self.held = self.held.saturating_add(1);
            if self.held > 14 {
                let rate = if self.held > 55 { 218 } else { 89 };
                self.angle = (self.angle + Fixed::from_bits(i32::from(self.steering) * rate))
                    .clamp(-f(80), f(80));
            }
        }
        for impact in &mut self.effects {
            if let Some(hit) = impact {
                hit.life -= 1;
                if hit.life == 0 {
                    *impact = None;
                }
            }
        }
        for room in &mut self.rooms {
            for p in room.parts_mut() {
                p.flash = p.flash.saturating_sub(1);
            }
        }
        match self.phase {
            Phase::Ready => {}
            Phase::Flying => self.fly(),
            Phase::Return { start, time, total } => {
                let t = Fixed::from_ratio(i32::from(time + 1), i32::from(total));
                let u = t * (f(2) - t);
                let x = start + (f(128) - start) * u;
                self.shot.spin += (x - self.shot.pos.x) * 11;
                self.camera = offset(self.level.into()).y;
                self.shot.pos = Vec2::new(x, track(x, self.half) + self.camera);
                if time + 1 == total {
                    self.home();
                } else {
                    self.phase = Phase::Return {
                        start,
                        time: time + 1,
                        total,
                    };
                }
            }
            Phase::Load(1) => {
                self.phase = Phase::Ready;
                self.cue(Cue::Ready);
                self.save();
            }
            Phase::Load(n) => self.phase = Phase::Load(n - 1),
            Phase::March(n) => self.march(n),
            Phase::Climb(n) => {
                let t = Fixed::from_ratio(i32::from(n + 1), 72);
                self.camera = offset(self.level as usize).y - t * t * (f(3) - t * 2) * RISE;
                if n == 71 {
                    self.level += 1;
                    if self.rooms[self.level as usize].targets() == 0 {
                        self.done();
                    } else {
                        self.phase = Phase::Load(14);
                    }
                } else {
                    self.phase = Phase::Climb(n + 1);
                }
            }
            Phase::Won(1) => {
                self.open(Page::Reward);
                self.save();
            }
            Phase::Won(n) => self.phase = Phase::Won(n - 1),
        }
    }
}
