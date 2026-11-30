use crate::world::{
    CORES, CoreKind, GUARDS, GuardKind, Harbor, Location, SPAWN, add, direction, dot,
    length_squared, offset, scaled,
};
use mirui::{anim::Tween, types::Fixed};

mod autopilot;
mod entities;
mod fx;

use autopilot::Pilot;
pub(crate) use fx::{FxPool, FxTone};

pub const STEP_MS: u16 = 16;
pub(super) const TETHER_RANGE: Fixed = Fixed::from_int(12);
pub(super) const ROPE_LENGTH: Fixed = Fixed::from_int(6);
pub(super) const GATE_RADIUS: Fixed = Fixed::from_ratio(44, 10);
pub(super) const IMPACT_RADIUS: Fixed = Fixed::from_ratio(34, 10);
pub(super) const SAFE_RADIUS: Fixed = Fixed::from_int(8);
pub(super) const DISRUPTOR_RADIUS: Fixed = Fixed::from_int(9);
const PASSAGE_DISTANCE: Fixed = Fixed::from_int(7);

struct Passage {
    from: Location,
    distance: Fixed,
    motion: Tween,
    arriving: bool,
}

impl Passage {
    fn new(from: Location, distance: Fixed, arriving: bool) -> Self {
        Self {
            from,
            distance,
            motion: Tween::ease_to(Fixed::ZERO, Fixed::ONE, if arriving { 540 } else { 420 }),
            arriving,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) struct PassageFrame {
    pub center: [Fixed; 2],
    pub focus: Fixed,
    pub cover: u8,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Controls {
    pub axis: [Fixed; 2],
    pub magnet: bool,
    pub boost: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Mode {
    #[default]
    Manual,
    Auto,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Session {
    Title,
    Running,
    Paused,
    Departed,
    Results,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Cue {
    #[default]
    None,
    Attach,
    Release,
    Hit,
    Warning,
    Collect,
    Revive,
    Depart,
    Boost,
    Stun,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Banner {
    LongShot,
    GuardStrike,
    Overdrive,
    ChainCombo,
    ExitOpen,
    CleanClear,
}

impl Banner {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::LongShot => "LONG SHOT +60",
            Self::GuardStrike => "GUARD STRIKE +90",
            Self::Overdrive => "SLINGSHOT!",
            Self::ChainCombo => "CHAIN COMBO!",
            Self::ExitOpen => "WARP ARCH OPEN!",
            Self::CleanClear => "CLEAN HARBOR!",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Body {
    pub location: Location,
    pub velocity: [Fixed; 2],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Core {
    pub body: Body,
    pub kind: CoreKind,
    pub stability: u8,
    pub collected: bool,
    pub replenish: u16,
    pub armed: bool,
    pub overdrive: bool,
    pub(super) thrown_from: Location,
}

impl Core {
    pub(super) fn new(at: Location, kind: CoreKind) -> Self {
        let stability = match kind {
            CoreKind::Standard => 3,
            CoreKind::Volatile => 2,
            CoreKind::Heavy => 4,
        };
        Self {
            body: Body::at(at),
            kind,
            stability,
            collected: false,
            replenish: 0,
            armed: false,
            overdrive: false,
            thrown_from: at,
        }
    }

    pub fn active(self) -> bool {
        !self.collected && self.replenish == 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GuardPhase {
    Patrol,
    Warning(u16),
    Charge(u16),
    Pulse(u16),
    Recoil(u16),
    Stunned(u16),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Guard {
    pub body: Body,
    pub kind: GuardKind,
    pub phase: GuardPhase,
    pub aim: [Fixed; 2],
}

impl Guard {
    pub(super) fn new(location: Location, kind: GuardKind) -> Self {
        Self {
            body: Body::at(location),
            kind,
            phase: GuardPhase::Patrol,
            aim: [Fixed::ZERO, Fixed::ONE],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ResultLine {
    pub collected: u8,
    pub score: u32,
    pub revivals: u32,
    pub ticks: u32,
}

pub struct Game {
    pub harbor: Harbor,
    pub ship: Body,
    pub cores: [Core; CORES],
    pub guards: [Guard; GUARDS],
    pub level: u32,
    pub mode: Mode,
    pub session: Session,
    pub result: ResultLine,
    pub total: u32,
    pub life: u8,
    pub invulnerable: u16,
    pub respawn: u16,
    pub heading: [Fixed; 2],
    pub bank: Fixed,
    pub tether: Option<usize>,
    pub tether_charge: u8,
    pub boost_energy: u8,
    pub boost_ticks: u8,
    pub combo: u8,
    pub combo_timer: u16,
    pub(crate) banner: Option<(Banner, u16)>,
    pub(crate) fx: FxPool,
    pub cue: Cue,
    pub best_manual: u32,
    pub best_assisted: u32,
    seed: u32,
    magnet: bool,
    boost_held: bool,
    assisted: bool,
    elapsed: u16,
    passage: Option<Passage>,
    pilot: Pilot,
}

impl Game {
    pub fn new(seed: u32) -> Self {
        let harbor = Harbor::generate(seed, 1);
        let cores = core::array::from_fn(|i| Core::new(harbor.cores[i], harbor.core_kinds[i]));
        let guards = core::array::from_fn(|i| Guard::new(harbor.guards[i], harbor.guard_kinds[i]));
        Self {
            ship: Body::at(SPAWN),
            cores,
            guards,
            harbor,
            level: 1,
            mode: Mode::Manual,
            session: Session::Title,
            result: ResultLine::default(),
            total: 0,
            life: 3,
            invulnerable: 0,
            respawn: 0,
            heading: [Fixed::ZERO, Fixed::ONE],
            bank: Fixed::ZERO,
            tether: None,
            tether_charge: 0,
            boost_energy: 100,
            boost_ticks: 0,
            combo: 0,
            combo_timer: 0,
            banner: None,
            fx: FxPool::default(),
            cue: Cue::None,
            best_manual: 0,
            best_assisted: 0,
            seed,
            magnet: false,
            boost_held: false,
            assisted: false,
            elapsed: 0,
            passage: None,
            pilot: Pilot::default(),
        }
    }

    pub fn start(&mut self) {
        self.level = 1;
        self.total = 0;
        self.assisted = self.mode == Mode::Auto;
        self.restart();
    }

    pub fn restart(&mut self) {
        self.harbor = Harbor::generate(self.seed, self.level);
        self.ship = Body::at(SPAWN);
        self.cores =
            core::array::from_fn(|i| Core::new(self.harbor.cores[i], self.harbor.core_kinds[i]));
        self.guards =
            core::array::from_fn(|i| Guard::new(self.harbor.guards[i], self.harbor.guard_kinds[i]));
        self.result = ResultLine::default();
        self.combo = 0;
        self.combo_timer = 0;
        self.banner = None;
        self.life = 3;
        self.respawn = 0;
        self.invulnerable = 90;
        self.heading = [Fixed::ZERO, Fixed::ONE];
        self.bank = Fixed::ZERO;
        self.boost_energy = 100;
        self.boost_ticks = 0;
        self.tether_charge = 0;
        self.fx.clear();
        self.cancel();
        self.pilot = Pilot::default();
        self.elapsed = 0;
        self.passage = None;
        self.session = Session::Running;
    }

    pub(crate) fn passage_frame(&self) -> Option<PassageFrame> {
        let passage = self.passage.as_ref()?;
        let progress = passage.motion.value();
        let focus = if passage.arriving {
            Fixed::ONE - progress
        } else {
            progress
        };
        let cover = ((focus * 2 - Fixed::ONE).clamp(Fixed::ZERO, Fixed::ONE) * 255)
            .round()
            .to_int() as u8;
        Some(PassageFrame {
            center: self.ship.location.point,
            focus,
            cover,
        })
    }

    pub fn finish(&mut self) {
        if matches!(self.session, Session::Running | Session::Paused) {
            self.commit_score();
        }
        self.cancel();
        self.passage = None;
        self.session = Session::Results;
    }

    pub fn pause(&mut self) {
        self.session = match self.session {
            Session::Running => Session::Paused,
            Session::Paused => Session::Running,
            other => other,
        };
        self.cancel();
        self.elapsed = 0;
    }

    pub fn set_mode(&mut self, mode: Mode) {
        if self.mode != mode {
            self.cancel();
            self.pilot = Pilot::default();
            self.mode = mode;
            self.assisted |= mode == Mode::Auto;
        }
    }

    pub fn cancel(&mut self) {
        self.magnet = false;
        self.boost_held = false;
        self.tether_charge = 0;
        if let Some(slot) = self.tether.take() {
            self.cores[slot].armed = false;
            self.cores[slot].overdrive = false;
        }
    }

    pub fn elapsed_ms(&mut self, delta: u16, input: Controls) {
        self.cue = Cue::None;
        if self.session == Session::Departed {
            self.advance_passage(delta.min(100));
            return;
        }
        if self.session != Session::Running || delta > 100 {
            self.elapsed = 0;
            return;
        }
        self.elapsed += delta;
        while self.elapsed >= STEP_MS {
            self.elapsed -= STEP_MS;
            if self.session != Session::Running {
                break;
            }
            let controls = if self.mode == Mode::Auto {
                let mut pilot = core::mem::take(&mut self.pilot);
                let input = pilot.control(self);
                self.pilot = pilot;
                input
            } else {
                input
            };
            self.step(controls);
        }
    }

    pub fn target(&self) -> Option<usize> {
        self.cores
            .iter()
            .enumerate()
            .filter(|(_, core)| {
                let position = core.body.location;
                core.active()
                    && self.ship.location.within(position, TETHER_RANGE)
                    && dot(
                        offset(position.point, self.ship.location.point),
                        self.heading,
                    ) >= Fixed::from_ratio(-1, 5)
                    && self
                        .harbor
                        .layout
                        .rope_clear(self.ship.location.point, position.point)
            })
            .min_by_key(|(_, core)| {
                length_squared(offset(core.body.location.point, self.ship.location.point))
            })
            .map(|(slot, _)| slot)
    }

    pub fn ready(&self) -> bool {
        self.result.collected == CORES as u8
    }

    pub(super) fn show_banner(&mut self, banner: Banner) {
        self.banner = Some((banner, 105));
    }

    fn step(&mut self, controls: Controls) {
        self.result.ticks = self.result.ticks.saturating_add(1);
        self.fx.tick();
        if let Some((_, timer)) = &mut self.banner {
            *timer = timer.saturating_sub(1);
            if *timer == 0 {
                self.banner = None;
            }
        }
        if self.combo_timer > 0 {
            self.combo_timer -= 1;
            if self.combo_timer == 0 {
                self.combo = 0;
            }
        }
        if self.respawn != 0 {
            self.step_respawn();
            return;
        }
        self.invulnerable = self.invulnerable.saturating_sub(1);

        let axis = controls
            .axis
            .map(|v| v.clamp(Fixed::from_int(-2), Fixed::from_int(2)));
        self.step_steering_and_boost(axis, controls.boost);
        self.step_magnet(controls.magnet);

        let previous = self.step_ship_motion(axis);
        self.move_guards();
        self.move_cores();
        self.check_ship_damage(previous);

        if self.life != 0
            && let Some(dir) = crossed_exit(self.harbor.exit, previous, self.ship.location)
        {
            if self.ready() {
                self.depart(dir);
            } else {
                self.ship.location.point[1] = previous.point[1];
                self.ship.velocity[1] = Fixed::ZERO;
            }
        }
    }

    fn step_respawn(&mut self) {
        self.respawn -= 1;
        if self.respawn == 0 {
            self.ship = Body::at(SPAWN);
            self.life = 3;
            self.invulnerable = 120;
            self.boost_energy = 100;
            self.boost_ticks = 0;
            self.cue = Cue::Revive;
            let h = self.harbor.height(SPAWN);
            self.fx.spawn_ring(
                [SPAWN.point[0], h + Fixed::ONE, SPAWN.point[1]],
                Fixed::from_int(7),
                16,
                FxTone::Cyan,
            );
        }
    }

    fn step_steering_and_boost(&mut self, axis: [Fixed; 2], boost: bool) {
        let prev_heading = self.heading;
        if axis != [Fixed::ZERO; 2] {
            self.heading = direction(axis);
        }
        let turn = prev_heading[0] * self.heading[1] - prev_heading[1] * self.heading[0];
        let target_bank =
            (turn * Fixed::from_int(18)).clamp(Fixed::from_int(-14), Fixed::from_int(14));
        self.bank += (target_bank - self.bank) * Fixed::from_ratio(22, 100);

        if boost && !self.boost_held && self.boost_energy >= 45 && self.boost_ticks == 0 {
            self.boost_energy = self.boost_energy.saturating_sub(45);
            self.boost_ticks = 14;
            self.cue = Cue::Boost;
            let [sx, sz] = self.ship.location.point;
            let sy = self.harbor.height(self.ship.location) + Fixed::ONE;
            self.fx
                .spawn_ring([sx, sy, sz], Fixed::from_int(5), 11, FxTone::Cyan);
            self.fx.burst(
                [sx, sy, sz],
                6,
                Fixed::from_ratio(5, 10),
                FxTone::Gold,
                self.result.ticks,
            );
        }
        self.boost_held = boost;
        if self.boost_ticks > 0 {
            self.boost_ticks -= 1;
        } else if self.result.ticks.is_multiple_of(2) {
            self.boost_energy = self.boost_energy.saturating_add(1).min(100);
        }
    }

    fn step_magnet(&mut self, magnet: bool) {
        if magnet && !self.magnet {
            self.tether = self.target();
            self.tether_charge = 0;
            if let Some(slot) = self.tether {
                self.cores[slot].armed = false;
                self.cores[slot].overdrive = false;
                self.cue = Cue::Attach;
                let loc = self.cores[slot].body.location;
                let cy = self.harbor.height(loc) + Fixed::ONE;
                self.fx.spawn_ring(
                    [loc.point[0], cy, loc.point[1]],
                    Fixed::from_int(4),
                    10,
                    FxTone::Cyan,
                );
            }
        } else if !magnet && let Some(slot) = self.tether.take() {
            let core = &mut self.cores[slot];
            core.armed = true;
            core.thrown_from = core.body.location;
            let charge = self.tether_charge;
            self.tether_charge = 0;
            let speed_boost = match core.kind {
                CoreKind::Volatile => Fixed::from_ratio(72, 100),
                CoreKind::Heavy => Fixed::from_ratio(46, 100),
                CoreKind::Standard => Fixed::from_ratio(58, 100),
            };
            let throw_dir = if length_squared(core.body.velocity) > Fixed::from_ratio(1, 10) {
                direction(add(
                    core.body.velocity,
                    scaled(self.ship.velocity, Fixed::from_ratio(6, 10)),
                ))
            } else {
                self.heading
            };
            let overdrive = self.boost_ticks > 0 || charge >= 24;
            let impulse = if overdrive {
                speed_boost * Fixed::from_ratio(135, 100)
            } else {
                speed_boost
            };
            core.body.velocity = add(core.body.velocity, scaled(throw_dir, impulse));
            core.overdrive = overdrive;
            let core_loc = core.body.location;
            if overdrive && self.boost_ticks > 0 {
                self.show_banner(Banner::Overdrive);
            }
            let cy = self.harbor.height(core_loc) + Fixed::ONE;
            self.fx.burst(
                [core_loc.point[0], cy, core_loc.point[1]],
                if overdrive { 6 } else { 3 },
                Fixed::from_ratio(4, 10),
                if overdrive {
                    FxTone::Gold
                } else {
                    FxTone::Cyan
                },
                self.result.ticks,
            );
            self.cue = Cue::Release;
        }
        self.magnet = magnet;
        if self.tether.is_some() {
            self.tether_charge = self.tether_charge.saturating_add(1).min(30);
        }
    }

    fn step_ship_motion(&mut self, axis: [Fixed; 2]) -> Location {
        let (accel, max_speed) = if self.boost_ticks > 0 {
            (Fixed::from_ratio(42, 100), Fixed::from_ratio(21, 10))
        } else {
            (Fixed::from_ratio(24, 100), Fixed::from_ratio(135, 100))
        };
        let pad_push = self.harbor.flux_pad_boost(self.ship.location);
        if pad_push != [Fixed::ZERO; 2] && self.result.ticks.is_multiple_of(3) {
            let [sx, sz] = self.ship.location.point;
            let sy = self.harbor.height(self.ship.location) + Fixed::HALF;
            self.fx.spawn_spark(
                [sx, sy, sz],
                [-pad_push[0], Fixed::from_ratio(2, 10), -pad_push[1]],
                10,
                FxTone::Cyan,
            );
        }
        let thrust = if axis == [Fixed::ZERO; 2] && self.boost_ticks == 0 {
            Fixed::ZERO
        } else {
            accel
        };
        self.ship.velocity = limited(
            add(
                add(
                    scaled(self.ship.velocity, Fixed::from_ratio(86, 100)),
                    scaled(self.heading, thrust),
                ),
                pad_push,
            ),
            max_speed,
        );
        let (previous, _) = self.ship.slide(&self.harbor);
        if length_squared(self.ship.velocity) > Fixed::from_ratio(3, 10)
            && (self.boost_ticks > 0 || self.result.ticks.is_multiple_of(4))
        {
            let tail = offset(
                self.ship.location.point,
                scaled(self.heading, Fixed::from_int(3)),
            );
            let h = self.harbor.height(self.ship.location);
            let tone = if self.boost_ticks > 0 {
                FxTone::Gold
            } else {
                FxTone::Foam
            };
            self.fx.spawn_spark(
                [tail[0], h + Fixed::HALF, tail[1]],
                [
                    -self.heading[0] * Fixed::from_ratio(2, 10),
                    Fixed::from_ratio(1, 10),
                    -self.heading[1] * Fixed::from_ratio(2, 10),
                ],
                if self.boost_ticks > 0 { 11 } else { 8 },
                tone,
            );
        }
        previous
    }

    fn depart(&mut self, dir: Fixed) {
        let spare = 3200u32.saturating_sub(self.result.ticks) / 10;
        let clean = if self.result.revivals == 0 { 250 } else { 0 };
        if clean > 0 {
            self.show_banner(Banner::CleanClear);
        }
        self.result.score = self.result.score.saturating_add(spare + clean);
        self.commit_score();
        self.cancel();
        self.heading = [Fixed::ZERO, dir];
        self.passage = Some(Passage::new(
            self.ship.location,
            dir * PASSAGE_DISTANCE,
            false,
        ));
        self.session = Session::Departed;
        self.cue = Cue::Depart;
    }

    fn advance_passage(&mut self, delta: u16) {
        let Some(mut passage) = self.passage.take() else {
            return;
        };
        passage.motion.tick(delta);
        self.ship.location.point[1] =
            passage.from.point[1] + passage.distance * passage.motion.value();
        if !passage.motion.is_finished() {
            self.passage = Some(passage);
        } else if passage.arriving {
            self.session = Session::Running;
        } else {
            self.level = self.level.saturating_add(1);
            self.restart();
            let mut entrance = SPAWN;
            entrance.point[1] -= PASSAGE_DISTANCE;
            self.ship = Body::at(entrance);
            self.session = Session::Departed;
            self.passage = Some(Passage::new(entrance, PASSAGE_DISTANCE, true));
        }
    }

    fn commit_score(&mut self) {
        self.total = self.total.saturating_add(self.result.score);
        let best = if self.assisted {
            &mut self.best_assisted
        } else {
            &mut self.best_manual
        };
        *best = (*best).max(self.total);
    }

    pub(crate) fn best_for_run(&self) -> u32 {
        if self.assisted {
            self.best_assisted
        } else {
            self.best_manual
        }
    }
}

fn crossed_exit(exit: Location, from: Location, to: Location) -> Option<Fixed> {
    let exit_z = exit.point[1];
    let from_side = from.point[1] < exit_z;
    if from_side == (to.point[1] < exit_z) {
        return None;
    }
    let forward = (exit_z - from.point[1]) / (to.point[1] - from.point[1]);
    let x = from.point[0] + (to.point[0] - from.point[0]) * forward;
    ((x - exit.point[0]).abs() <= GATE_RADIUS).then_some(if from_side {
        Fixed::ONE
    } else {
        -Fixed::ONE
    })
}

pub(super) fn limited(value: [Fixed; 2], limit: Fixed) -> [Fixed; 2] {
    if length_squared(value) <= limit * limit {
        value
    } else {
        scaled(direction(value), limit)
    }
}

pub(super) fn swept(from: Location, to: Location, target: Location, radius: Fixed) -> bool {
    let delta = offset(to.point, from.point);
    let length = length_squared(delta);
    let scale = if length.is_zero() {
        Fixed::ZERO
    } else {
        (dot(offset(target.point, from.point), delta) / length).clamp(Fixed::ZERO, Fixed::ONE)
    };
    length_squared(offset(add(from.point, scaled(delta, scale)), target.point)) <= radius * radius
}

#[cfg(test)]
#[path = "../tests/unit/gameplay.rs"]
mod tests;
