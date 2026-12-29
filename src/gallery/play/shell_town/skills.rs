//! A socket can hold one pending action and one short-lived effect. These
//! are independent of the shell's projectiles, including reflected fire.
use super::attacks::Volley;
use super::pursuit::Chase;
use super::{Bounty, Cue, Fixed, Pair, Tool, Town, Trigger, Vec2};

const SEARCH: u16 = 50;
const PADDLE: u16 = 72 * 64;
const INTERVAL: [u16; 6] = [75, 80, 50, 70, 45, 100];

#[derive(Debug, Default)]
pub(crate) struct Skills {
    pub(crate) sides: [Socket; 2],
    pub(crate) chase: Chase,
    dash_hits: u8,
    bell_after: u16,
}

#[derive(Debug, Default)]
pub(crate) struct Socket {
    pub(crate) effect: Volley,
    pub(crate) fired: bool,
    pub(crate) progress: u16,
    pub(crate) next: u16,
    ready: u16,
    until: u16,
    // Only a parry or a helm manoeuvre needs to remember where it happened.
    origin: Vec2,
    trail: [Vec2; 2],
    samples: u8,
    reflected: bool,
}

impl Skills {
    pub(super) fn transform(&mut self, mut map: impl FnMut(&mut Vec2)) {
        for side in &mut self.sides {
            if side.until > 0 {
                map(&mut side.origin);
                for p in &mut side.trail[..usize::from(side.samples)] {
                    map(p);
                }
            }
            side.effect.transform(&mut map);
        }
        if self.chase.visible() {
            map(&mut self.chase.at);
        }
    }
    pub(super) fn spawned(&mut self, slot: usize) {
        // A recycled slot is a different enemy. A ray has no delayed
        // target reference. Persistent hazards use fresh contact tests.
        self.dash_hits &= !(1 << slot);
        for side in &mut self.sides {
            side.effect.hit &= !(1 << slot);
        }
    }
}

impl Socket {
    fn arm(&mut self, now: u16, at: Vec2) {
        if self.until == 0 {
            self.until = self.ready.max(now) + SEARCH;
            self.origin = at;
        }
    }
    fn reset_count(&mut self, pair: Pair, now: u16) {
        self.progress = 0;
        self.until = 0;
        self.samples = 0;
        self.reflected = false;
        match pair.trigger {
            None => self.next = now + 300,
            Some(Trigger::Bell) => self.next = now + 200,
            _ => {}
        }
    }
    pub(crate) fn fraction(&self, pair: Pair, now: u16) -> i32 {
        if self.until != 0 {
            return 16;
        }
        match pair.trigger {
            Some(Trigger::Ratchet) => i32::from(self.progress) * 16 / 3,
            Some(Trigger::Wheel) => i32::from(self.progress) * 16 / i32::from(PADDLE),
            None | Some(Trigger::Bell) => {
                let period = if pair.trigger.is_none() { 300 } else { 200 };
                16 - 16 * i32::from(self.next.saturating_sub(now)) / period
            }
            Some(t) => {
                16 - 16 * i32::from(self.ready.saturating_sub(now))
                    / i32::from(INTERVAL[t as usize])
            }
        }
        .clamp(0, 16)
    }
}

impl Town {
    pub(super) fn prepare_skills(&mut self, has_log: bool) {
        self.sea.skills = Skills::default();
        for (pair, side) in self
            .outfit
            .active
            .into_iter()
            .zip(&mut self.sea.skills.sides)
        {
            match pair.trigger {
                Some(Trigger::Hook) if has_log => side.arm(0, self.sea.player.pos),
                Some(Trigger::Bell) => side.next = 200,
                None => side.next = 100,
                _ => {}
            }
        }
    }

    fn socket(&mut self, trigger: Trigger) -> Option<&mut Socket> {
        if !self.sea.high {
            return None;
        }
        let i = self
            .outfit
            .active
            .iter()
            .position(|s| s.trigger == Some(trigger))?;
        Some(&mut self.sea.skills.sides[i])
    }

    pub(super) fn picked_wood(&mut self) {
        let (now, at) = (self.sea.elapsed, self.sea.player.pos);
        if let Some(side) = self.socket(Trigger::Hook) {
            side.arm(now, at);
        }
    }

    pub(super) fn blocked(&mut self, at: Vec2) {
        if !self.sea.high {
            return;
        }
        if self.outfit.bounty == Bounty::Open {
            self.outfit.bounty = Bounty::Blocked;
        }
        let now = self.sea.elapsed;
        if let Some(side) = self.socket(Trigger::Guard) {
            side.arm(now, at);
        }
    }

    pub(super) fn turned(&mut self, at: Vec2, returned: Option<Vec2>) {
        let now = self.sea.elapsed;
        self.sea.skills.dash_hits = 0;
        if let Some(side) = self.socket(Trigger::Rudder)
            && side.until == 0
        {
            side.arm(now, at);
            if let Some(dir) = returned {
                side.reflected = true;
                side.trail = [
                    at + dir * Fixed::from_int(24),
                    at + dir * Fixed::from_int(48),
                ];
                side.samples = 2;
            }
        }
    }

    pub(super) fn ally_hit(&mut self) {
        let now = self.sea.elapsed;
        if now >= self.sea.skills.bell_after
            && let Some(side) = self.socket(Trigger::Bell)
        {
            side.next = side.next.saturating_sub(25);
            self.sea.skills.bell_after = now + 25;
        }
    }

    pub(super) fn player_hit(&mut self, dash: Option<usize>) {
        if let Some(i) = dash {
            let bit = 1 << i;
            if self.sea.skills.dash_hits & bit != 0 {
                return;
            }
            self.sea.skills.dash_hits |= bit;
        }
        let (now, at) = (self.sea.elapsed, self.sea.player.pos);
        if let Some(side) = self.socket(Trigger::Ratchet)
            && side.until == 0
        {
            side.progress += 1;
            if side.progress >= 3 {
                side.arm(now, at);
            }
        }
    }

    pub(super) fn paddle(&mut self, from: Vec2, to: Vec2, drift: Vec2) {
        if !self.sea.high
            || !self
                .outfit
                .active
                .iter()
                .any(|p| p.trigger == Some(Trigger::Wheel))
            || self.sea.depth(to) < 5
            || self.sea.player.skim > 0
        {
            return;
        }
        // Ice on the exposed shore can carry the shell without a stroke.
        if self.trip.route == super::Route::Fjord
            && self.roaming()
            && (self.sea.coast.beach(from) >= 0 || self.sea.coast.beach(to) >= 0)
        {
            return;
        }
        let motion = to - from;
        let distance = motion.length();
        if distance <= Fixed::ZERO {
            return;
        }
        // Only the part of the actual displacement due to paddling counts.
        // A head current cannot turn a blocked stroke into progress.
        let carried = drift.dot(motion / distance).max(Fixed::ZERO);
        let moved = (distance - carried)
            .max(Fixed::ZERO)
            .min(self.sea.player.velocity.length());
        let now = self.sea.elapsed;
        if let Some(side) = self.socket(Trigger::Wheel)
            && side.until == 0
        {
            side.progress = (side.progress + (moved * 64).round().to_int() as u16).min(PADDLE);
            if side.progress == PADDLE {
                side.arm(now, to);
            }
        }
    }

    // Use the actual centre after obstacle resolution, before the camera
    // moves. The first sample is at the start of the dash.
    pub(super) fn oil_step(&mut self, at: Vec2) {
        if !self.sea.high || self.sea.player.skim > 0 || !matches!(self.sea.player.dash, 6 | 2) {
            return;
        }
        if let Some(i) = self
            .outfit
            .active
            .iter()
            .position(|p| p.matched() && p.tool == Some(Tool::Oil))
        {
            let side = &mut self.sea.skills.sides[i];
            if side.until != 0 && !side.reflected && side.samples < 2 {
                side.trail[usize::from(side.samples)] = at;
                side.samples += 1;
            } else if side.effect.life > 0 && side.effect.follow {
                side.effect.add_flame(at);
            }
        }
    }

    pub(super) fn advance_skills(&mut self) {
        let now = self.sea.elapsed;
        for i in 0..2 {
            let pair = self.outfit.active[i];
            if pair == Pair::default() {
                continue;
            }
            // Briefly detach this side while its hits update the ordinary
            // combat ledger. Hits here never advance another socket.
            let mut s = core::mem::take(&mut self.sea.skills.sides[i]);
            s.effect.tick(self, pair);
            if s.next != 0 && s.next <= now {
                s.arm(now, self.sea.player.pos);
            }
            if s.until != 0 && s.ready <= now {
                if now >= s.until {
                    s.reset_count(pair, now);
                } else if let Some(mut effect) = self.attack(
                    pair,
                    s.origin,
                    &s.trail[..usize::from(s.samples)],
                    s.reflected,
                ) {
                    s.ready = now + pair.trigger.map_or(300, |t| INTERVAL[t as usize]);
                    s.reset_count(pair, now);
                    s.fired = true;
                    effect.touch(self, pair);
                    s.effect = effect;
                    self.sound(if pair.tool == Some(Tool::Coil) {
                        Cue::Pop
                    } else {
                        Cue::Turn
                    });
                }
            }
            self.sea.skills.sides[i] = s;
        }
    }

    pub(super) fn win_sails(&mut self) {
        let before = self.outfit.rig.count();
        let patterns = core::array::from_fn(|i| {
            self.sea.skills.sides[i]
                .fired
                .then(|| self.outfit.active[i].pattern())
                .flatten()
        });
        self.outfit.rig.collect(patterns);
        self.outfit.new_sails = self.outfit.rig.count() - before;
    }
}
