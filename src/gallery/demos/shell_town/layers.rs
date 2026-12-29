//! Sort a single row of sectors by the point where each object touches
//! the surface. A tall palm can hide the crab, but its leaves can't stop it.
use super::art::*;
use crate::gallery::play::plane::Vec2;
use crate::gallery::play::shell_town::{
    Companion, MAX_FOES, MAX_PICKUPS, Prize, REACH, ReefKind, Town,
};

#[derive(Clone, Copy)]
enum Object {
    Terrain(ReefKind, u8),
    Loose(u8),
    Cache(Prize),
    Enemy(u8),
    Escort(u8),
    Pet,
    Buddy(Companion),
    Crab,
}

#[derive(Clone, Copy)]
struct Contact {
    x: i16,
    y: i16,
    item: Object,
}

// Across 1024 logical units plus the overscan there are at most eleven
// sectors. A sector contributes its landmark and at most one cache.
const CAPACITY: usize = 2 * 11 + MAX_FOES + MAX_PICKUPS + 4 + 2 + 3;
const EMPTY: Contact = Contact {
    x: 0,
    y: 0,
    item: Object::Crab,
};

// The player stays visible while passing behind a canopy. Keep the extent
// of this fade in one place for both clipping and painting.
pub(super) fn cover(g: &Town, x: i32, y: i32, s: i32) -> u8 {
    let (px, py) = xy(g.sea.player.pos);
    if py >= y {
        return 255;
    }
    let inset = ((s / 2 + 16 - (px - x).abs()).min(s * 4 / 5 - (y - py))).clamp(0, 10);
    (255 - inset * 6) as u8
}

impl Frame<'_, '_, '_> {
    pub(super) fn ground(&mut self, g: &Town) {
        let sea = &g.sea;
        let shore = &sea.coast;
        let (px, py) = xy(sea.player.pos);
        for b in (shore.y - 54).div_euclid(REACH)..=(shore.y + self.h + 100).div_euclid(REACH) {
            let start = b * REACH - shore.y;
            let end = start + REACH - 1;
            if !self
                .p
                .visible(self.bounds(-60, start - 100, self.w + 120, REACH + 154))
            {
                continue;
            }
            let width = self.w;
            let mut queue = [EMPTY; CAPACITY];
            let mut used = 0;
            let mut add = |x: i32, y: i32, item: Object| {
                if !(start..=end).contains(&y) || x < -56 || x > width + 56 {
                    return;
                }
                let mut k = used;
                while k > 0 && queue[k - 1].y > y as i16 {
                    queue[k] = queue[k - 1];
                    k -= 1;
                }
                queue[k] = Contact {
                    x: x as i16,
                    y: y as i16,
                    item,
                };
                used += 1;
            };
            if g.roaming() {
                for reef in shore.reefs(-44, start, self.w + 44, end) {
                    let (x, y) = xy(reef.base);
                    add(x, y, Object::Terrain(reef.kind, reef.side as u8));
                    if let Some((kind, at)) = reef.cache {
                        let (x, y) = xy(at);
                        add(x, y, Object::Cache(kind));
                    }
                }
            }
            for &rock in sea.rocks.iter().flatten() {
                let (x, y) = xy(rock);
                add(x, y, Object::Terrain(ReefKind::Cracked, 27));
            }
            for (i, entry) in sea.loot.iter().enumerate() {
                if let Some(item) = entry {
                    let (x, y) = xy(item.pos);
                    add(x, y, Object::Loose(i as u8));
                }
            }
            for (i, at) in sea.escorts.iter().enumerate() {
                if let Some(at) = at {
                    let (x, y) = xy(*at);
                    add(x, y, Object::Escort(i as u8));
                }
            }
            for (i, e) in sea.foes.iter().enumerate() {
                if let Some(e) = e {
                    let (x, y) = xy(e.pos);
                    add(x, y, Object::Enemy(i as u8));
                }
            }
            if g.home.befriended >= 3 && (start - 18..=end + 18).contains(&py) {
                let pet = g.pet();
                let (x, y) = xy(pet);
                add(x, y, Object::Pet);
            }
            if let Some(fish) = g.sailing_with() {
                // Friends face the shell. Their water bubble keeps them
                // aloft on sand and dips beneath the waves in deep water.
                let side = i32::from(sea.wake_side);
                let x = (px + side + wobble(self.t, 124, 2)).clamp(11, width - 11);
                let y = py + 4 + wobble(self.t, 156, 5) - (31 - side.abs());
                add(x, y, Object::Buddy(fish));
            }
            if sea.player.skim == 0 {
                add(px, py, Object::Crab);
            }
            for c in &queue[..used] {
                let (x, y) = (i32::from(c.x), i32::from(c.y));
                if !self.p.visible(self.bounds(x - 60, y - 100, 120, 156)) {
                    continue;
                }
                match c.item {
                    Object::Crab => self.crab(g, x, y, 64),
                    Object::Enemy(i) => self.foe(g, i as usize),
                    Object::Buddy(fish) => {
                        self.bubble(g, fish, x, y);
                    }
                    Object::Pet => {
                        self.dot(x, y, 19, CYAN.scale_alpha(120));
                        let wet = sea.depth(Vec2::new(x.into(), y.into())) >= 5;
                        if wet {
                            self.immersed(URCHIN, self.center(x, y - 2, 16, 16), y + 2, 255);
                            self.foam(x, y + 2, 7, 142);
                        } else {
                            self.actor(URCHIN, x, y, 16);
                        }
                        self.glint(x + 6, y - 6, 2, CYAN);
                    }
                    Object::Escort(i) => {
                        let hull = self.center(x, y - 9 + wobble(self.t, 88, 2), 30, 30);
                        self.immersed(BOAT + 32 * i, hull, y + 1, 255);
                        self.foam(x, y + 1, 12, 179);
                    }
                    Object::Loose(i) => {
                        let Some(item) = sea.loot[usize::from(i)] else {
                            continue;
                        };
                        let t = self.t.wrapping_add(u32::from(i) * 23);
                        self.cargo(g, item.pos, item.kind, item.age, t);
                    }
                    Object::Cache(kind) => {
                        let pos = Vec2::new(x.into(), y.into());
                        let t = self.t.wrapping_add(((x + shore.x) ^ (y + shore.y)) as u32);
                        self.cargo(g, pos, kind, 0, t);
                    }
                    Object::Terrain(kind, side) => self.terrain(g, kind, x, y, i32::from(side)),
                }
            }
        }
        // A sail jump lifts the entire shell above the reef, even when
        // takeoff and landing straddle two sector rows.
        if sea.player.skim > 0 {
            self.crab(g, px, py, 64);
        }
    }

    fn bubble(&mut self, g: &Town, fish: Companion, x: i32, y: i32) {
        let trained = g.ledger.trained & fish.bit() != 0;
        let age = self.t.wrapping_add(31 * fish as u32);
        let at = Vec2::new(x.into(), y.into());
        let water = g.can_dive(at);
        let height = if water { 2 } else { 11 };
        let mid = y - height + wobble(age, 63, 2);
        self.shade(x, y, 21, 6, 78);
        self.item(3, x, mid, 24, if water { 118 } else { 184 });
        let icon = self.center(x, mid, 19, 19);
        let line = self.bounds(x, y + 1, 1, 1).y;
        // Half-size left/right poses start after eighteen full tiles.
        let pose = 72 + (fish as u8) * 2 + u8::from(g.sea.wake_side < 0);
        self.art
            .school
            .split(&mut self.p, pose, icon, line, [255, 123]);
        if water {
            self.foam(x, y + 1, 10, 186);
        } else {
            self.fill(x - 6, mid - 8, 4, 1, WHITE);
        }
        if trained || age % 113 < 10 {
            self.glint(x - 7, mid - 6, 2, if trained { GOLD } else { CYAN });
        }
    }

    fn terrain(&mut self, g: &Town, kind: ReefKind, x: i32, y: i32, s: i32) {
        let front = g.sea.flooded(x, y);
        let p = Vec2::new(x.into(), y.into());
        let wet = g.sea.depth(p);
        let alpha = cover(g, x, y, s);
        match kind {
            ReefKind::Island(id) => {
                let rect = self.center(x, y - s / 3, s, s);
                if !self.p.visible(self.bounds(x - s / 2, y - s, s, s + s / 4)) {
                    return;
                }
                self.shade(x, y + 1, s * 4 / 5, s / 4, 91);
                let water = if front {
                    y - s / 10
                } else if wet > 3 {
                    y + s / 16
                } else {
                    y + s / 4
                };
                let cut = self.bounds(x, water, 1, 1).y;
                self.art
                    .outcrops
                    .split(&mut self.p, id, rect, cut, [alpha, 72]);
                if wet > 3 {
                    self.foam(x, water, s * 3 / 8, 132);
                }
            }
            ReefKind::Cracked => {
                let image = self.center(x, y - 6, s, s);
                if !self.p.visible(self.bounds(x - 15, y - 21, 31, 33)) {
                    return;
                }
                self.shade(x, y + 4, s, 10, 94);
                let water = if front {
                    y - 1
                } else if wet > 3 {
                    y + 3
                } else {
                    y + 12
                };
                self.immersed(ROCK, image, water, alpha);
                if wet > 3 {
                    self.foam(x, water, 11, 147);
                }
            }
            ReefKind::Shoal => {
                // The exposed crown stays solid blue. Only the wash moves.
                let water = y + if front { 0 } else { 3 };
                self.shade(x, y + 2, s, 12, 146);
                let crown = self.center(x + 2, y - 5, s - 3, 35);
                let cut = self.bounds(x, water, 1, 1).y;
                self.art.strand.split(&mut self.p, 5, crown, cut, [255, 83]);
                let ledge = self.center(x - 9, y - 1, 18, 17);
                self.art.strand.split(&mut self.p, 5, ledge, cut, [255, 83]);
                let surf = self.center(x, water + wobble(self.t, 87, 2), s, 14);
                self.art.strand.overlay(&mut self.p, 13, surf, 169);
                self.foam(x, water + 1, 13, 195);
            }
        }
    }
}
