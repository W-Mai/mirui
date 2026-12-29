//! A seeded shoreline and a floating origin. Only nearby actors use
//! fixed-point positions. Crossing a screen never grows the map in memory.
use super::sea::{pos, within};
use super::{Arena, Prize, Route, Sea, Town, Vec2};
use crate::types::Fixed;

pub(crate) const TILE: i32 = 64;
pub(crate) const REACH: i32 = TILE * 2;
const SITES: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Sector(i16, i16);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReefKind {
    Island(u8),
    Shoal,
    Cracked,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Reef {
    pub(crate) sector: Sector,
    pub(crate) base: Vec2,
    pub(crate) kind: ReefKind,
    pub(crate) side: i32,
    pub(crate) cache: Option<(Prize, Vec2)>,
}

#[derive(Debug)]
pub(crate) struct Coast {
    pub(crate) x: i32,
    pub(crate) y: i32,
    seed: u32,
    route: Route,
    first: bool,
    // A tide lasts at most 4,500 ticks. Even on a diagonal under sail,
    // 128 different caches span more than a full tide of travel.
    claimed: [Sector; SITES],
    count: u8,
}

fn variation(seed: u32, x: i32, y: i32) -> u32 {
    let a = (x as u32).wrapping_mul(0x1f123bb5);
    let b = (y as u32).wrapping_mul(0x58f38ded);
    let k = (seed ^ a ^ b).wrapping_add(0xa91c32e7);
    let k = (k ^ (k >> 16)).wrapping_mul(0x7feb352d);
    let k = (k ^ (k >> 15)).wrapping_mul(0x846ca68b);
    k ^ (k >> 16)
}

impl Coast {
    pub(super) fn new(seed: u32, route: Route, start: Vec2, first: bool) -> Self {
        Self {
            x: 111 - start.x.round().to_int(),
            y: 140 - start.y.round().to_int(),
            route,
            seed,
            first,
            claimed: [Sector::default(); SITES],
            count: 0,
        }
    }

    // Adjacent tiles evaluate the same two corner heights, including west
    // and north of the origin. One bit per corner chooses a pre-baked shore.
    fn dry(&self, x: i32, y: i32) -> u8 {
        if self.first && (0..=4).contains(&x) && (0..=4).contains(&y) {
            return u8::from((-1..=0).contains(&(x - y)));
        }
        let height = |a, b| (variation(self.seed, a, b) >> 24) as i32;
        let near = height(x - 1, y) + height(x + 1, y) + height(x, y - 1) + height(x, y + 1);
        let bias = match self.route {
            Route::Fjord => 72,
            Route::Cove | Route::Wreck => -54,
            _ => 0,
        };
        u8::from(height(x, y) * 3 + near + bias > 940)
    }

    pub(crate) fn tile(&self, x: i32, y: i32) -> u8 {
        self.dry(x, y)
            | self.dry(x + 1, y) << 1
            | self.dry(x, y + 1) << 2
            | self.dry(x + 1, y + 1) << 3
    }

    pub(crate) fn variant(&self, x: i32, y: i32) -> u32 {
        variation(self.seed ^ 0x4472, x, y)
    }

    fn reef(&self, a: i32, b: i32, loot: bool) -> Option<Reef> {
        let sector = Sector(a as i16, b as i16);
        let r = variation(self.seed ^ 0x842a, a, b);
        let local = |x, y| pos(x - self.x, y - self.y);
        if self.first && (0..=1).contains(&a) && (0..=1).contains(&b) {
            let (x, y, sprite, side) = [
                (21, 57, 0, 71),
                (241, 99, 1, 64),
                (12, 199, 2, 57),
                (251, 252, 0, 51),
            ][(b * 2 + a) as usize];
            return Some(Reef {
                sector,
                base: local(x, y),
                kind: ReefKind::Island(sprite),
                side,
                cache: None,
            });
        }
        // Leave a channel between the widest neighbouring footprints, even
        // when both centres jitter towards their shared edge.
        let x = a * REACH + 43 + ((r >> 4) % 42) as i32;
        let y = b * REACH + 40 + ((r >> 12) % 56) as i32;
        if (x - 111).abs() < 50 && (y - 140).abs() < 60 {
            return None;
        }
        if self.first
            && [(21, 57), (241, 99), (12, 199), (251, 252)]
                .iter()
                .any(|&(u, v)| (x - u).abs() < 84 && (y - v).abs() < 54)
        {
            return None;
        }
        let base = local(x, y);
        let taken = || {
            self.count as usize == SITES || self.claimed[..self.count as usize].contains(&sector)
        };
        if r & 7 == 0 {
            let low = r & 8 != 0 && self.lagoon(base);
            if !low && taken() {
                return None;
            }
            return Some(Reef {
                sector,
                base,
                kind: if low {
                    ReefKind::Shoal
                } else {
                    ReefKind::Cracked
                },
                side: if low { 36 } else { 27 },
                cache: None,
            });
        }
        let options = match self.route {
            Route::Shoal => [0, 1, 2, 3, 0, 1, 14, 2],
            Route::Mill => [15, 0, 6, 15, 3, 2, 14, 0],
            Route::Cove => [4, 5, 1, 5, 7, 2, 4, 5],
            Route::Caldera => [10, 11, 12, 10, 6, 11, 3, 10],
            Route::Fjord => [8, 9, 8, 9, 6, 8, 3, 9],
            Route::Wreck => [12, 3, 12, 13, 0, 12, 2, 14],
            Route::Temple => [6, 7, 0, 6, 7, 2, 1, 7],
            Route::Mangrove => [13, 3, 0, 13, 14, 2, 1, 13],
        };
        let sprite = options[(r >> 21) as usize % 8];
        let side = 40 + ((r >> 24) % 31) as i32;
        let cache = if !loot || ((a == 0 || a == 1) && (b == 0 || b == 1)) || taken() {
            None
        } else {
            let prize = match r >> 28 {
                0 => Some(Prize::Sailor),
                1 => Some(Prize::Heart),
                2..=4 => Some(Prize::Chest),
                5..=10 => Some(Prize::Logs),
                _ => None,
            };
            let offset = if r & 8 == 0 { -22 } else { 22 };
            prize.map(|kind| {
                // A signal belongs in a pool. A dry beach can hold salvage instead.
                let at = local(x + offset, y + 24);
                if kind == Prize::Sailor && !self.lagoon(at) {
                    let other = local(x - offset, y + 24);
                    if self.lagoon(other) {
                        (kind, other)
                    } else {
                        (Prize::Chest, at)
                    }
                } else {
                    (kind, at)
                }
            })
        };
        Some(Reef {
            sector,
            base,
            kind: ReefKind::Island(sprite),
            side,
            cache,
        })
    }

    pub(crate) fn reefs(
        &self,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    ) -> impl Iterator<Item = Reef> + '_ {
        self.sites(left, top, right, bottom, true)
    }

    pub(super) fn sites(
        &self,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        loot: bool,
    ) -> impl Iterator<Item = Reef> + '_ {
        let x0 = (self.x + left).div_euclid(REACH);
        let y0 = (self.y + top).div_euclid(REACH);
        let x1 = (self.x + right).div_euclid(REACH);
        let y1 = (self.y + bottom).div_euclid(REACH);
        (y0..=y1).flat_map(move |j| (x0..=x1).filter_map(move |i| self.reef(i, j, loot)))
    }

    pub(super) fn crowded(&self, p: Vec2) -> bool {
        self.nearby(p, 62).any(|r| {
            r.footprint().contains(p, 14) || r.cache.is_some_and(|(_, at)| within(at - p, 26))
        })
    }

    pub(super) fn claim(&mut self, id: Sector) {
        if let Some(slot) = self.claimed.get_mut(self.count as usize) {
            *slot = id;
            self.count += 1;
        }
    }

    pub(super) fn nearby(&self, at: Vec2, pad: i32) -> impl Iterator<Item = Reef> + '_ {
        let x = at.x.round().to_int();
        let y = at.y.round().to_int();
        self.reefs(x - pad, y - pad, x + pad, y + pad)
    }
}

impl Sea {
    pub(super) fn distant(self, at: Vec2, pad: i32) -> bool {
        at.x < -pad || at.y < -pad || at.x > self.width + pad || at.y > self.height + pad
    }
}

impl Arena {
    // Translate local positions together. Velocities, aim and the finger's
    // on-screen origin are not positions in the world.
    pub(super) fn pan(&mut self, dx: i32, dy: i32) {
        if dx == 0 && dy == 0 {
            return;
        }
        self.coast.x += dx;
        self.coast.y += dy;
        let shift = pos(-dx, -dy);
        self.player.pos += shift;
        self.skills.transform(|p| *p += shift);
        self.boss.sweep += shift;
        for foe in self.foes.iter_mut().flatten() {
            foe.pos += shift
        }
        for shot in self.shots.iter_mut().flatten() {
            shot.pos += shift
        }
        for puff in &mut self.sparks {
            if puff.ttl > 0 {
                puff.pos += shift
            }
        }
        for item in &mut self.loot {
            if let Some(p) = item {
                p.pos += shift;
                if self.size.distant(p.pos, 128) {
                    *item = None;
                }
            }
        }
        for boat in self.escorts.iter_mut().flatten() {
            *boat += shift;
        }
        for rock in self.rocks.iter_mut().flatten() {
            *rock += shift
        }
    }
}

impl Town {
    pub(crate) fn roaming(&self) -> bool {
        !(self.trip.leg == 2 && self.sea.high)
    }

    pub(super) fn follow(&mut self) {
        if !self.roaming() {
            return;
        }
        let p = self.sea.player.pos;
        let s = self.sea.size;
        let axis = |value: Fixed, center: i32, dead: i32| {
            let delta = value.round().to_int() - center;
            let excess = (delta.abs() - dead).max(0);
            delta.signum() * ((excess + 2) / 5)
        };
        // Leave room ahead of a held heading. The shell's filtered facing
        // keeps a reversal gentle, and a tap still aims at the same world point.
        let lead = if self.steering.target.is_none() && !within(self.steering.direction, 0) {
            self.sea.player.sway * Fixed::from_int(24)
        } else {
            Vec2::default()
        };
        let dx = axis(p.x + lead.x, s.width / 2, (s.width / 17).min(40));
        let dy = axis(p.y + lead.y, s.height / 2 + 13, (s.height / 18).min(36));
        if let Some(target) = self.steering.target.as_mut() {
            *target = *target - pos(dx, dy);
        }
        self.sea.pan(dx, dy);
    }

    // This is independent of the fixed pool of loose items. A beach full of
    // driftwood must not prevent rescuing a sailor or opening a chest.
    pub(super) fn take_cache(&mut self, reach: i32) -> Option<super::Pickup> {
        if !self.roaming() {
            return None;
        }
        let p = self.sea.player.pos;
        let (id, kind, pos) = self.sea.coast.nearby(p, reach + 26).find_map(|reef| {
            let (kind, at) = reef.cache?;
            (within(p - at, reach) && self.sea.clear_path(p, at)).then_some((reef.sector, kind, at))
        })?;
        self.sea.coast.claim(id);
        Some(super::Pickup {
            kind,
            pos,
            age: 0,
            towed: true,
        })
    }
}
