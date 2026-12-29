//! Motion runs in tide-pool units. Enlarging one dimension reveals more sea.
//! Reflow moves centres with the shoreline, never stretches circles or speeds.
use super::progress::next_seed;
use super::{Coast, Gear, Home, Port, Trip, Vec2};
use crate::types::Fixed;

pub(crate) const HZ: u16 = 50;
pub(crate) const PERIOD: u16 = 45 * HZ;
pub(crate) const MAX_FOES: usize = 8;
pub(crate) const MAX_PICKUPS: usize = 10;
pub(crate) const MAX_SHOTS: usize = 16;
pub(crate) const MAX_SPARKS: usize = 12;
pub(crate) const GUARD: u8 = 23;
pub(crate) const DASH: u8 = 10;

pub(super) fn pos(x: i32, y: i32) -> Vec2 {
    Vec2::new(Fixed::from_int(x), Fixed::from_int(y))
}

pub(super) fn unit(delta: Vec2) -> Vec2 {
    let length = delta.length();
    if length.is_zero() {
        Vec2::default()
    } else {
        delta / length
    }
}

pub(super) fn within(delta: Vec2, radius: i32) -> bool {
    delta.x.abs() <= radius
        && delta.y.abs() <= radius
        && delta.dot(delta) <= Fixed::from_int(radius * radius)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sea {
    pub(crate) width: i32,
    pub(crate) height: i32,
}

impl Sea {
    pub(crate) fn new((w, h): (u16, u16)) -> Self {
        let short = i32::from(w.min(h)).max(1);
        let span = |size| ((i32::from(size) * 256 + short / 2) / short).clamp(256, 1024);
        Self {
            width: span(w),
            height: span(h),
        }
    }

    pub(crate) fn at(self, x: i32, y: i32) -> Vec2 {
        Vec2::new(
            Fixed::from_ratio(x * self.width, 256),
            Fixed::from_ratio(y * self.height, 256),
        )
    }

    pub(super) fn edge(self, point: Vec2, top: i32, pad: i32) -> Vec2 {
        Vec2::new(
            point.x.clamp(pad.into(), (self.width - pad).into()),
            point.y.clamp(top.into(), (self.height - pad).into()),
        )
    }

    pub(super) fn inside(self, p: Vec2) -> bool {
        p.x >= -8 && p.x <= self.width + 8 && p.y >= 10 && p.y <= self.height + 8
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Route {
    #[default]
    Shoal,
    Mill,
    Cove,
    Caldera,
    Fjord,
    Wreck,
    Temple,
    Mangrove,
}

impl Route {
    pub(crate) const ALL: [Self; 8] = [
        Self::Shoal,
        Self::Mill,
        Self::Cove,
        Self::Caldera,
        Self::Fjord,
        Self::Wreck,
        Self::Temple,
        Self::Mangrove,
    ];

    pub(crate) fn chart(home: &Home) -> [Self; 3] {
        if home.towns() == 0 {
            return [Self::Shoal, Self::Mill, Self::Cove];
        }
        let choose = |offset: u32| Self::ALL[((home.seed >> 12).wrapping_add(offset) % 8) as usize];
        let mut options = [choose(0), choose(3), choose(6)];
        if !options.contains(&Self::Cove) && home.plans & Gear::Lamp.bit() == 0 {
            options[2] = Self::Cove;
        }
        options
    }

    pub(super) fn next(self, seed: u32) -> Self {
        Self::ALL[(self as usize + 1 + seed as usize % 7) % 8]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Weather {
    #[default]
    Sun,
    Current,
    Squall,
    Moon,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Foe {
    #[default]
    Urchin,
    Jelly,
    Puffer,
    Ray,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Move {
    #[default]
    Swim,
    Warn,
    Charge,
    Stun,
    Thrown,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Enemy {
    pub(crate) kind: Foe,
    pub(crate) mode: Move,
    pub(crate) hp: u8,
    pub(crate) time: u8,
    pub(crate) hurt: u8,
    pub(crate) pos: Vec2,
    pub(crate) aim: Vec2,
    pub(crate) elite: bool,
    pub(crate) rush: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Prize {
    #[default]
    Logs,
    Heart,
    Chest,
    Sailor,
    Pearl,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Pickup {
    pub(super) towed: bool,
    pub(crate) kind: Prize,
    pub(crate) pos: Vec2,
    pub(crate) age: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Ammo {
    #[default]
    Spine,
    Spark,
    Fire,
    Return,
    Friend,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Shot {
    pub(crate) kind: Ammo,
    pub(crate) pos: Vec2,
    pub(crate) velocity: Vec2,
    pub(crate) ttl: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Effect {
    #[default]
    Spray,
    Gold,
    Plank,
    Break,
    Shield,
    Zap,
    Hit,
    Heart,
    Dodge,
    Scuff,
    Ripple,
    Wake,
    Chip,
    Shatter,
    Treasure,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Burst {
    pub(crate) effect: Effect,
    pub(crate) heading: [i8; 2],
    pub(crate) pos: Vec2,
    pub(crate) ttl: u8,
}

#[derive(Debug, Default)]
pub(crate) struct Crab {
    pub(crate) pos: Vec2,
    pub(crate) velocity: Vec2,
    pub(crate) facing: Vec2,
    pub(crate) sway: Vec2,
    pub(crate) dash: u8,
    pub(crate) guard: u8,
    pub(crate) ready: u8,
    pub(crate) stored: u8,
    pub(crate) fire: bool,
    pub(super) protection: u8,
    pub(crate) flash: u8,
    pub(crate) pinch: u8,
    pub(crate) recoil: u8,
    pub(crate) feet: u16,
    pub(crate) draft: u8,
    pub(crate) skim: u8,
    pub(crate) airtime: u8,
    pub(crate) impact: u8,
    pub(crate) charged: u8,
    pub(super) distance: Fixed,
    pub(super) thrown: Option<usize>,
    pub(super) combo: u8,
}

#[derive(Debug, Default)]
pub(crate) struct Kraken {
    pub(crate) locks: u8,
    pub(crate) volley: u16,
    pub(crate) hurt: u8,
    pub(crate) wing: u8,
    pub(crate) sweep: Vec2,
    pub(super) paired: bool,
}

#[derive(Debug)]
pub(crate) struct Arena {
    pub(crate) size: Sea,
    pub(crate) coast: Coast,
    pub(crate) weather: Weather,
    pub(crate) high: bool,
    pub(crate) elapsed: u16,
    pub(crate) player: Crab,
    pub(crate) skills: super::skills::Skills,
    pub(super) buddy: Option<super::Companion>,
    pub(crate) wake_side: i8,
    pub(crate) foes: [Option<Enemy>; MAX_FOES],
    pub(crate) loot: [Option<Pickup>; MAX_PICKUPS],
    pub(crate) shots: [Option<Shot>; MAX_SHOTS],
    pub(crate) sparks: [Burst; MAX_SPARKS],
    pub(crate) rocks: [Option<Vec2>; 4],
    pub(crate) escorts: [Option<Vec2>; 2],
    pub(crate) boss: Kraken,
    pub(crate) caught: u16,
    pub(crate) kills: u16,
    pub(crate) current: i8,
    pub(super) spawn: u16,
    pub(super) rng: u32,
    next_burst: usize,
}

impl Weather {
    pub(crate) fn forecast(home: &Home, trip: &Trip) -> Self {
        match trip.route {
            Route::Mill => Weather::Current,
            Route::Cove => Weather::Moon,
            Route::Caldera => Weather::Squall,
            _ if home.voyages == 0 && trip.cleared == 0 => Weather::Sun,
            _ => [
                Weather::Sun,
                Weather::Moon,
                Weather::Current,
                Weather::Squall,
            ][(trip.seed >> 20) as usize % 4],
        }
    }
}

impl Arena {
    pub(super) fn new(size: Sea, home: &Home, trip: &Trip) -> Self {
        let route = trip.route;
        let weather = Weather::forecast(home, trip);
        let player = size.at(111, 140);
        let mut sea = Self {
            size,
            coast: Coast::new(
                trip.seed,
                route,
                player,
                home.voyages == 0 && trip.cleared == 0,
            ),
            weather,
            high: false,
            elapsed: 0,
            buddy: None,
            wake_side: -31,
            skills: Default::default(),
            player: Crab {
                pos: player,
                facing: pos(1, 0),
                sway: pos(1, 0),
                ..Crab::default()
            },
            foes: [None; MAX_FOES],
            shots: [None; MAX_SHOTS],
            loot: [None; MAX_PICKUPS],
            sparks: [Burst::default(); MAX_SPARKS],
            rocks: [None; 4],
            escorts: [None; 2],
            boss: Kraken::default(),
            caught: 0,
            kills: 0,
            current: if trip.seed & 1 == 0 { 1 } else { -1 },
            spawn: 0,
            next_burst: 0,
            rng: trip.seed,
        };
        sea.player.draft = sea.depth(player) as u8;
        // Two log bundles along the diagonal teach relative steering.
        sea.drop_at(Prize::Logs, size.at(154, 161));
        sea.drop_at(Prize::Logs, size.at(191, 183));
        if home.built != 0 || trip.cleared != 0 {
            for _ in 0..3 {
                sea.wash_up(Prize::Logs);
            }
            sea.lay_reef(trip, home);
        }
        sea
    }

    pub(super) fn lay_reef(&mut self, trip: &Trip, home: &Home) {
        let corners = [(51, 89), (179, 83), (67, 190), (206, 164)];
        let start = self.roll(4);
        for i in 0..if trip.route == Route::Wreck { 4 } else { 2 } {
            let (x, y) = corners[(start + i) % 4];
            let pos = self
                .size
                .at(x + self.roll(23) as i32 - 11, y + self.roll(19) as i32 - 9);
            if !within(pos - self.player.pos, 34)
                && !self.coast.crowded(pos)
                && !self
                    .loot
                    .iter()
                    .flatten()
                    .any(|entry| within(entry.pos - pos, 22))
            {
                self.rocks[i] = Some(pos);
            }
        }
        if home.aided_by(Port::Beacon) || trip.route == Route::Wreck {
            self.wash_up(Prize::Chest);
        }
    }

    pub(crate) fn seconds(&self) -> u16 {
        PERIOD.saturating_sub(self.elapsed).div_ceil(HZ)
    }

    pub(crate) fn kraken(&self) -> Vec2 {
        let dx = Fixed::sin_deg(Fixed::from_int(i32::from(self.elapsed) * 2));
        Vec2::new(
            self.size.at(128, 0).x + dx * 13,
            Fixed::from_int(79 + (self.size.height - 256) / 7),
        )
    }

    pub(super) fn roll(&mut self, count: usize) -> usize {
        self.rng = next_seed(self.rng);
        (self.rng >> 8) as usize % count
    }

    pub(super) fn burst(&mut self, effect: Effect, pos: Vec2) {
        self.sparks[self.next_burst] = Burst {
            effect,
            heading: [0; 2],
            pos,
            ttl: match effect {
                Effect::Spray | Effect::Chip => 12,
                Effect::Scuff => 42,
                Effect::Wake => 27,
                _ => 22,
            },
        };
        self.next_burst = (self.next_burst + 1) % MAX_SPARKS;
    }

    // Two signed components fit the padding in a particle. A wake stays
    // aligned with the step which made it when the player turns around.
    pub(super) fn wake(&mut self, at: Vec2, step: Vec2) {
        let id = self.next_burst;
        self.burst(Effect::Wake, at);
        let n = unit(step);
        self.sparks[id].heading =
            [n.x, n.y].map(|v| (v * 32).round().to_int().clamp(-32, 32) as i8);
    }

    // Keep a landing spot for each reward. The small fan also works on
    // narrow screens, where shooting from a corner can pile up drops.
    fn landing(&self, origin: Vec2, replaced: usize, kind: Prize) -> Option<Vec2> {
        let mut best = None;
        let mut clearance = -Fixed::ONE;
        for ring in 0_i32..=4 {
            for y in -ring..=ring {
                for x in -ring..=ring {
                    if x.abs().max(y.abs()) != ring {
                        continue;
                    }
                    let point = self.size.edge(origin + pos(x * 30, y * 30), 60, 19);
                    if self.boss.locks == 0
                        && (self.coast.crowded(point)
                            || (kind == Prize::Sailor && self.depth(point) < 7))
                    {
                        continue;
                    }
                    if self.rocks.iter().flatten().any(|r| within(*r - point, 25)) {
                        continue;
                    }
                    let distance = |p: Vec2| {
                        let d = p - point;
                        if d.x.abs() > 1024 || d.y.abs() > 1024 {
                            Fixed::MAX
                        } else {
                            d.dot(d)
                        }
                    };
                    let nearest = self
                        .loot
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != replaced)
                        .filter_map(|(_, slot)| slot.map(|p| distance(p.pos)))
                        .chain(self.rocks.iter().flatten().map(|&r| distance(r)))
                        .min()
                        .unwrap_or(Fixed::MAX);
                    if nearest >= 27 * 27 {
                        return Some(point);
                    }
                    if nearest > clearance {
                        clearance = nearest;
                        best = Some(point);
                    }
                }
            }
        }
        best
    }

    pub(super) fn drop_at(&mut self, kind: Prize, pos: Vec2) -> bool {
        let slot = self.loot.iter().position(Option::is_none).or_else(|| {
            (kind != Prize::Logs)
                .then(|| {
                    self.loot
                        .iter()
                        .position(|p| p.is_some_and(|p| p.kind == Prize::Logs && !p.towed))
                })
                .flatten()
        });
        if let Some(i) = slot {
            let Some(pos) = self.landing(pos, i, kind) else {
                return false;
            };
            self.loot[i] = Some(Pickup {
                kind,
                pos,
                towed: false,
                age: 0,
            });
            return true;
        }
        false
    }

    pub(super) fn wash_up(&mut self, kind: Prize) {
        for _ in 0..12 {
            let x = 24 + self.roll(207) as i32;
            let y = 68 + self.roll(161) as i32;
            let p = self.size.at(x, y);
            if within(p - self.player.pos, 36)
                || self.rocks.iter().flatten().any(|&r| within(p - r, 26))
                || self
                    .loot
                    .iter()
                    .flatten()
                    .any(|entry| within(p - entry.pos, 26))
            {
                continue;
            }
            if self.drop_at(kind, p) {
                break;
            }
        }
    }

    pub(super) fn reflow(&mut self, to: Sea, roaming: bool) {
        let from = self.size;
        if from == to {
            return;
        }
        if roaming {
            let player = self.player.pos;
            let shift = pos(
                to.width / 2 - from.width / 2,
                to.height / 2 - from.height / 2,
            );
            let kept = to.edge(player + shift, 62, 21);
            self.size = to;
            self.pan(
                (player.x - kept.x).round().to_int(),
                (player.y - kept.y).round().to_int(),
            );
            return;
        }
        let map = |v: &mut Vec2| {
            v.x = v.x * to.width / from.width;
            v.y = v.y * to.height / from.height;
        };
        map(&mut self.player.pos);
        self.skills.transform(map);
        for boat in self.escorts.iter_mut().flatten() {
            map(boat);
        }
        map(&mut self.boss.sweep);
        for foe in self.foes.iter_mut().flatten() {
            map(&mut foe.pos);
            foe.pos = to.edge(foe.pos, 42, 13);
            map(&mut foe.aim);
            foe.aim = unit(foe.aim);
        }
        for entry in self.loot.iter_mut().flatten() {
            map(&mut entry.pos);
            entry.pos = to.edge(entry.pos, 60, 19);
        }
        for shot in self.shots.iter_mut().flatten() {
            map(&mut shot.pos);
            let speed = shot.velocity.length();
            map(&mut shot.velocity);
            shot.velocity = unit(shot.velocity) * speed;
        }
        for puff in &mut self.sparks {
            map(&mut puff.pos)
        }
        for rock in self.rocks.iter_mut().flatten() {
            map(rock);
            *rock = to.edge(*rock, 62, 18);
        }
        self.size = to;
        let top = if self.boss.locks == 0 {
            62
        } else {
            self.kraken().y.to_int() + 49
        };
        self.player.pos = to.edge(self.player.pos, top, 18);
    }
}
