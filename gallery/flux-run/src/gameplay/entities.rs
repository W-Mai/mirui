use super::{
    Banner, Body, Core, Cue, DISRUPTOR_RADIUS, FxTone, GATE_RADIUS, Game, GuardPhase,
    IMPACT_RADIUS, ROPE_LENGTH, SAFE_RADIUS, TETHER_RANGE, limited, swept,
};
use crate::world::{
    CORES, CoreKind, District, GuardKind, SPAWN, add, direction, length_squared, offset, scaled,
};
use mirui::types::Fixed;

impl Game {
    pub(super) fn move_cores(&mut self) {
        for slot in 0..CORES {
            if self.cores[slot].collected {
                continue;
            }
            if self.cores[slot].replenish > 0 {
                self.cores[slot].replenish -= 1;
                if self.cores[slot].replenish == 0 {
                    let kind = self.harbor.core_kinds[slot];
                    let at = self.harbor.cores[slot];
                    self.cores[slot] = Core::new(at, kind);
                    let h = self.harbor.height(at);
                    self.fx.spawn_ring(
                        [at.point[0], h + Fixed::ONE, at.point[1]],
                        Fixed::from_int(5),
                        14,
                        FxTone::Cyan,
                    );
                }
                continue;
            }
            let at = self.cores[slot].body.location;
            let kind = self.cores[slot].kind;
            self.step_core_velocity(slot, at, kind);
            self.cores[slot].body.slide(&self.harbor);
            let current = self.cores[slot].body.location;

            // Gentle magnetic funnel when a free core drifts near an open recovery gate.
            if self.tether != Some(slot)
                && let Some(gate) = self.harbor.recovery_gates().find(|&gate| {
                    self.harbor.recovery_open(gate, self.result.ticks)
                        && current.within(gate, Fixed::from_int(7))
                })
            {
                let pull = direction(offset(gate.point, current.point));
                self.cores[slot].body.velocity = add(
                    self.cores[slot].body.velocity,
                    scaled(pull, Fixed::from_ratio(8, 100)),
                );
            }

            if let Some(gate) = self
                .harbor
                .recovery_gates()
                .filter(|&gate| self.harbor.recovery_open(gate, self.result.ticks))
                .find(|&gate| swept(at, current, gate, GATE_RADIUS))
            {
                self.recover_core(slot, gate, kind);
                continue;
            }

            if self.cores[slot].armed
                && length_squared(self.cores[slot].body.velocity) >= Fixed::from_ratio(1, 5)
            {
                self.check_core_guard_hit(slot, at, current, kind);
            }
        }
    }

    fn step_core_velocity(&mut self, slot: usize, at: crate::world::Location, kind: CoreKind) {
        let pad_push = self.harbor.flux_pad_boost(at);
        if self.tether == Some(slot) {
            let rope = offset(self.ship.location.point, at.point);
            let length = length_squared(rope).sqrt();
            let damping = match kind {
                CoreKind::Heavy => Fixed::from_ratio(93, 100),
                _ => Fixed::from_ratio(91, 100),
            };
            self.cores[slot].body.velocity = scaled(self.cores[slot].body.velocity, damping);
            if length > ROPE_LENGTH {
                let pull_k = match kind {
                    CoreKind::Heavy => Fixed::from_ratio(16, 100),
                    CoreKind::Volatile => Fixed::from_ratio(21, 100),
                    CoreKind::Standard => Fixed::from_ratio(19, 100),
                };
                let tension = ((length - ROPE_LENGTH) * pull_k).min(Fixed::from_ratio(52, 100));
                self.cores[slot].body.velocity = add(
                    self.cores[slot].body.velocity,
                    scaled(direction(rope), tension),
                );
            }
            if length > TETHER_RANGE * 2
                || !self
                    .harbor
                    .layout
                    .rope_clear(at.point, self.ship.location.point)
            {
                self.tether = None;
                self.tether_charge = 0;
            }
        } else {
            let drag = match kind {
                CoreKind::Volatile => Fixed::from_ratio(97, 100),
                CoreKind::Heavy => Fixed::from_ratio(95, 100),
                CoreKind::Standard => Fixed::from_ratio(96, 100),
            };
            self.cores[slot].body.velocity = add(
                add(
                    scaled(self.cores[slot].body.velocity, drag),
                    self.harbor.magnetic_field(at, self.result.ticks),
                ),
                pad_push,
            );
        }
        let max_v = match kind {
            CoreKind::Volatile => Fixed::from_ratio(26, 10),
            CoreKind::Heavy => Fixed::from_ratio(21, 10),
            CoreKind::Standard => Fixed::from_ratio(23, 10),
        };
        self.cores[slot].body.velocity = limited(self.cores[slot].body.velocity, max_v);
    }

    fn recover_core(&mut self, slot: usize, gate: crate::world::Location, kind: CoreKind) {
        let was_armed = self.cores[slot].armed;
        let long_shot = was_armed
            && !self.cores[slot]
                .thrown_from
                .within(gate, Fixed::from_int(14));
        let stability = self.cores[slot].stability;
        self.cores[slot].collected = true;
        if self.tether == Some(slot) {
            self.tether = None;
            self.tether_charge = 0;
        }
        self.result.collected += 1;
        self.combo = self.combo.saturating_add(1);
        self.combo_timer = 380;
        let base = match kind {
            CoreKind::Volatile => 115,
            CoreKind::Heavy => 100,
            CoreKind::Standard => 80,
        };
        let trick = if long_shot { 60 } else { 0 };
        self.result.score = self
            .result
            .score
            .saturating_add(base + trick + u32::from(stability) * 12 + u32::from(self.combo) * 18);
        let [gx, gz] = gate.point;
        let gy = self.harbor.height(gate) + Fixed::from_int(2);
        self.fx
            .spawn_ring([gx, gy, gz], Fixed::from_int(8), 16, FxTone::Gold);
        self.fx.burst(
            [gx, gy, gz],
            10,
            Fixed::from_ratio(6, 10),
            FxTone::Cyan,
            self.result.ticks + slot as u32,
        );
        self.fx.shake = 5;
        if self.ready() {
            self.show_banner(Banner::ExitOpen);
        } else if long_shot {
            self.show_banner(Banner::LongShot);
        } else if self.combo >= 3 {
            self.show_banner(Banner::ChainCombo);
        }
        self.cue = Cue::Collect;
    }

    fn check_core_guard_hit(
        &mut self,
        slot: usize,
        at: crate::world::Location,
        current: crate::world::Location,
        kind: CoreKind,
    ) {
        let guard_count = usize::from(self.harbor.guard_count);
        let Some(hit_idx) = self.guards[..guard_count].iter().position(|guard| {
            !matches!(guard.phase, GuardPhase::Stunned(_))
                && swept(at, current, guard.body.location, IMPACT_RADIUS)
        }) else {
            return;
        };
        let hit_loc = self.guards[hit_idx].body.location;
        let stun_ticks = match (kind, self.guards[hit_idx].kind) {
            (CoreKind::Heavy, _) => 260,
            (_, GuardKind::Skimmer) => 220,
            _ => 190,
        };
        self.guards[hit_idx].phase = GuardPhase::Stunned(stun_ticks);
        if kind == CoreKind::Volatile {
            for g in &mut self.guards[..guard_count] {
                if g.body.location.within(hit_loc, Fixed::from_int(9)) {
                    g.phase = GuardPhase::Stunned(200);
                }
            }
        }
        self.cores[slot].stability = self.cores[slot].stability.saturating_sub(1);
        self.cores[slot].body.velocity = if kind == CoreKind::Heavy {
            scaled(self.cores[slot].body.velocity, Fixed::from_ratio(4, 10))
        } else {
            scaled(self.cores[slot].body.velocity, -Fixed::HALF)
        };
        self.cores[slot].armed = false;
        self.cores[slot].overdrive = false;
        self.result.score = self.result.score.saturating_add(90);
        self.show_banner(Banner::GuardStrike);
        self.fx.shake = 8;
        let [hx, hz] = hit_loc.point;
        let hy = self.harbor.height(hit_loc) + Fixed::from_int(2);
        self.fx.spawn_ring(
            [hx, hy, hz],
            if kind == CoreKind::Volatile {
                Fixed::from_int(9)
            } else {
                Fixed::from_int(6)
            },
            15,
            FxTone::Gold,
        );
        self.fx.burst(
            [hx, hy, hz],
            10,
            Fixed::from_ratio(65, 100),
            FxTone::Gold,
            self.result.ticks,
        );
        if self.cores[slot].stability == 0 {
            self.cores[slot].replenish = 110;
        }
        self.cue = Cue::Stun;
    }

    pub(super) fn move_guards(&mut self) {
        if self.harbor.district == District::Outer && self.level == 1 && self.result.collected == 0
        {
            return;
        }
        let difficulty = self.level.saturating_sub(1).min(8);
        let guard_count = usize::from(self.harbor.guard_count);
        for slot in 0..guard_count {
            let at = self.guards[slot].body.location;
            let kind = self.guards[slot].kind;
            match self.guards[slot].phase {
                GuardPhase::Stunned(t) => {
                    if t.is_multiple_of(12) {
                        let h = self.harbor.height(at);
                        self.fx.spawn_spark(
                            [at.point[0], h + Fixed::from_int(3), at.point[1]],
                            [Fixed::ZERO, Fixed::from_ratio(2, 10), Fixed::ZERO],
                            8,
                            FxTone::Gold,
                        );
                    }
                    self.guards[slot].phase = if t <= 1 {
                        GuardPhase::Patrol
                    } else {
                        GuardPhase::Stunned(t - 1)
                    };
                    continue;
                }
                GuardPhase::Recoil(t) => {
                    self.guards[slot].phase = if t <= 1 {
                        GuardPhase::Patrol
                    } else {
                        GuardPhase::Recoil(t - 1)
                    };
                    continue;
                }
                GuardPhase::Warning(t) => {
                    if t <= 1 {
                        if kind == GuardKind::Disruptor {
                            self.guards[slot].phase = GuardPhase::Pulse(18);
                            let h = self.harbor.height(at);
                            self.fx.spawn_ring(
                                [at.point[0], h + Fixed::from_int(2), at.point[1]],
                                DISRUPTOR_RADIUS,
                                18,
                                FxTone::Magenta,
                            );
                        } else {
                            self.guards[slot].phase = GuardPhase::Charge(24);
                        }
                    } else {
                        self.guards[slot].phase = GuardPhase::Warning(t - 1);
                    }
                    continue;
                }
                GuardPhase::Pulse(t) => {
                    self.guards[slot].phase = if t <= 1 {
                        GuardPhase::Recoil(24)
                    } else {
                        GuardPhase::Pulse(t - 1)
                    };
                    continue;
                }
                GuardPhase::Charge(t) if t > 0 => {
                    self.guards[slot].phase = GuardPhase::Charge(t - 1);
                }
                _ => {
                    if self.try_guard_aggro(slot, at, kind, difficulty) {
                        continue;
                    }
                    self.patrol_guard(slot, at, kind);
                }
            }
            let (_, bumped) = self.guards[slot].body.slide(&self.harbor);
            if bumped && matches!(self.guards[slot].phase, GuardPhase::Charge(_)) {
                self.guards[slot].phase = GuardPhase::Recoil(26);
                let loc = self.guards[slot].body.location;
                let h = self.harbor.height(loc);
                self.fx.burst(
                    [loc.point[0], h + Fixed::ONE, loc.point[1]],
                    5,
                    Fixed::from_ratio(4, 10),
                    FxTone::Gold,
                    self.result.ticks,
                );
            }
        }
    }

    fn try_guard_aggro(
        &mut self,
        slot: usize,
        at: crate::world::Location,
        kind: GuardKind,
        difficulty: u32,
    ) -> bool {
        let ship = self.ship.location;
        let to_ship = offset(ship.point, at.point);
        let aggro_sq = match kind {
            GuardKind::Disruptor => Fixed::from_int(240),
            GuardKind::Skimmer => Fixed::from_int(380),
            GuardKind::Rammer => Fixed::from_int(340),
        };
        let cadence = match kind {
            GuardKind::Skimmer => 70u32.saturating_sub(difficulty * 3).max(46),
            GuardKind::Disruptor => 96u32.saturating_sub(difficulty * 3).max(66),
            GuardKind::Rammer => 84u32.saturating_sub(difficulty * 3).max(56),
        };
        if length_squared(to_ship) >= aggro_sq
            || ship.within(SPAWN, SAFE_RADIUS)
            || !self
                .result
                .ticks
                .wrapping_add(slot as u32 * 23)
                .is_multiple_of(cadence)
        {
            return false;
        }
        let aim = direction(to_ship);
        self.guards[slot].aim = aim;
        let speed = match kind {
            GuardKind::Skimmer => Fixed::from_ratio(205 + difficulty as i32 * 5, 100),
            GuardKind::Rammer => Fixed::from_ratio(185 + difficulty as i32 * 5, 100),
            GuardKind::Disruptor => Fixed::ZERO,
        };
        self.guards[slot].body.velocity = scaled(aim, speed);
        let warn_ticks = match kind {
            GuardKind::Skimmer => 19,
            GuardKind::Disruptor => 30,
            GuardKind::Rammer => 25,
        };
        self.guards[slot].phase = GuardPhase::Warning(warn_ticks);
        self.cue = Cue::Warning;
        true
    }

    fn patrol_guard(&mut self, slot: usize, at: crate::world::Location, kind: GuardKind) {
        let mut home = self.harbor.guards[slot];
        let phase = (self.result.ticks / 110 + slot as u32) % 4;
        let span = match kind {
            GuardKind::Skimmer => 6,
            GuardKind::Disruptor => 3,
            GuardKind::Rammer => 5,
        };
        match phase {
            0 => home.point[1] += Fixed::from_int(span),
            1 => home.point[0] += Fixed::from_int(span),
            2 => home.point[1] -= Fixed::from_int(span),
            _ => home.point[0] -= Fixed::from_int(span),
        }
        let patrol_speed = match kind {
            GuardKind::Skimmer => Fixed::from_ratio(40, 100),
            GuardKind::Disruptor => Fixed::from_ratio(22, 100),
            GuardKind::Rammer => Fixed::from_ratio(30, 100),
        };
        let dir = direction(offset(home.point, at.point));
        self.guards[slot].body.velocity = scaled(dir, patrol_speed);
        if dir != [Fixed::ZERO; 2] {
            self.guards[slot].aim = dir;
        }
        self.guards[slot].phase = GuardPhase::Patrol;
    }

    pub(super) fn check_ship_damage(&mut self, previous: crate::world::Location) {
        if self.invulnerable != 0 || self.ship.location.within(SPAWN, SAFE_RADIUS) {
            return;
        }
        let guard_count = usize::from(self.harbor.guard_count);
        let hit_by_charge = self.guards[..guard_count].iter().any(|guard| {
            matches!(guard.phase, GuardPhase::Charge(_))
                && swept(
                    previous,
                    self.ship.location,
                    guard.body.location,
                    IMPACT_RADIUS,
                )
        });
        let hit_by_pulse = self.guards[..guard_count]
            .iter()
            .find(|guard| {
                matches!(guard.phase, GuardPhase::Pulse(t) if t >= 12)
                    && self
                        .ship
                        .location
                        .within(guard.body.location, DISRUPTOR_RADIUS)
            })
            .copied();
        if !hit_by_charge && hit_by_pulse.is_none() {
            return;
        }
        if let Some(guard) = hit_by_pulse {
            let knock = direction(offset(self.ship.location.point, guard.body.location.point));
            self.ship.velocity = scaled(knock, Fixed::from_ratio(16, 10));
            self.cancel();
        }
        self.life = self.life.saturating_sub(1);
        self.invulnerable = 60;
        self.fx.shake = 10;
        self.fx.flash = 6;
        let [sx, sz] = self.ship.location.point;
        let sy = self.harbor.height(self.ship.location) + Fixed::ONE;
        self.fx.burst(
            [sx, sy, sz],
            10,
            Fixed::from_ratio(6, 10),
            FxTone::Crimson,
            self.result.ticks,
        );
        self.fx
            .spawn_ring([sx, sy, sz], Fixed::from_int(7), 14, FxTone::Crimson);
        self.cue = Cue::Hit;
        if self.life == 0 {
            self.cancel();
            self.result.revivals = self.result.revivals.saturating_add(1);
            self.combo = 0;
            self.combo_timer = 0;
            self.respawn = 42;
        }
    }
}

impl Body {
    pub(super) fn at(location: crate::world::Location) -> Self {
        Self {
            location,
            velocity: [Fixed::ZERO; 2],
        }
    }

    pub(super) fn slide(
        &mut self,
        harbor: &crate::world::Harbor,
    ) -> (crate::world::Location, bool) {
        let previous = self.location;
        let desired = add(previous.point, self.velocity);
        self.location = harbor.advance(previous, desired);
        let mut bumped = false;
        for (actual, (desired, velocity)) in self
            .location
            .point
            .into_iter()
            .zip(desired.into_iter().zip(&mut self.velocity))
        {
            if actual != desired {
                *velocity = Fixed::ZERO;
                bumped = true;
            }
        }
        (previous, bumped)
    }
}
