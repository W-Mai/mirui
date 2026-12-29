use super::art::*;
use crate::gallery::play::shell_town::{
    Ammo, Effect, Foe, Hull, Move, Prize, Route, Town, Weather,
};
use crate::prelude::{Color, Rect};

impl Frame<'_, '_, '_> {
    pub(super) fn paint_tide_pool(&mut self, g: &Town) {
        self.scenery(g);
        self.steering_pad(g);
        self.driftwood(g);
        self.escorts(g);
        self.foes(g);
        let (x, y) = xy(g.sea.player.pos);
        self.crab(g, x, y, 64);
        self.volley(g);
        self.signal(g);
        self.bursts(g);
    }

    fn scenery(&mut self, g: &Town) {
        let sea = &g.sea;
        let boss = !g.roaming();
        let plate = if boss {
            2
        } else if sea.high {
            match g.trip.route {
                Route::Cove => 9,
                Route::Fjord => 10,
                Route::Caldera => 11,
                Route::Wreck | Route::Mangrove => 12,
                _ if sea.weather == Weather::Moon => 9,
                _ => 1,
            }
        } else {
            match g.trip.route {
                Route::Shoal | Route::Mill => 0,
                Route::Temple | Route::Cove => 5,
                Route::Fjord => 6,
                Route::Caldera => 7,
                Route::Wreck | Route::Mangrove => 8,
            }
        };
        if boss {
            self.sea(plate);
            self.sparkle(true);
        } else {
            self.shoreline(g, plate);
        }
        if sea.weather == Weather::Current {
            let dir = i32::from(sea.current) * if sea.elapsed % 500 < 250 { 1 } else { -1 };
            for i in 0..5 {
                let y = 60 + (i * 61) % (self.h - 73);
                let x = (i * 83 + dir * (self.t % 4096) as i32).rem_euclid(self.w);
                self.fill(x, y, 11, 1, WHITE.scale_alpha(191));
                self.fill(x + dir * 5, y + 3, 6, 1, WHITE.scale_alpha(145));
            }
        }
        if boss {
            self.octopus(g);
        }
        if sea.high && sea.weather == Weather::Squall && !boss && sea.elapsed % 291 >= 232 {
            let (x, y) = xy(sea.boss.sweep);
            self.ring(x, y, 23, RED);
            self.ring(x, y, i32::from(291 - sea.elapsed % 291) / 3 + 3, GOLD);
            self.actor(BOLT, x, y - 12, 16);
        }
    }

    fn driftwood(&mut self, g: &Town) {
        let sea = &g.sea;
        for &p in sea.rocks.iter().flatten() {
            let (x, y) = xy(p);
            if x < -24 || y < -24 || x > self.w + 24 || y > self.h + 24 {
                continue;
            }
            self.shade(x, y + 4, 28, 11, 123);
            self.actor(ROCK, x, y - 6, 27);
        }
        for (i, item) in sea.loot.iter().enumerate() {
            let Some(item) = item else { continue };
            let (x, y) = xy(item.pos);
            let frame = self.t.wrapping_add(i as u32 * 23);
            let bob = wobble(frame, 75, if sea.high { 2 } else { 1 });
            let (icon, s) = match item.kind {
                Prize::Pearl => {
                    if item.age < 250 || frame % 12 < 8 {
                        let y = y - 3 + bob;
                        self.shade(x, y + 7, 19, 6, 145);
                        self.dot(x, y, 21 + wobble(frame, 65, 3), CYAN.scale_alpha(70));
                        self.dot(x, y, 15, INK);
                        self.dot(x, y, 13, CYAN);
                        self.dot(x, y - 1, 10, WHITE);
                        self.dot(x + 2, y + 1, 6, Color::rgb(195, 161, 255));
                        self.glint(x - 4, y - 5, 3, GOLD);
                    }
                    continue;
                }
                Prize::Heart => (HEART, 18),
                Prize::Logs => (WOOD, if i == 0 { 21 } else { 29 }),
                Prize::Chest => (CHEST, 26),
                Prize::Sailor => (BOAT, 29),
            };
            self.shade(x, y + 4, s - 2, 7, 117);
            self.actor(icon, x, y - 3 + bob, s);
            if item.kind == Prize::Sailor {
                self.dot(x, y - 26 + bob, 12, RED);
                self.fill(x - 1, y - 30 + bob, 2, 5, WHITE);
                self.fill(x - 1, y - 24 + bob, 2, 2, WHITE);
            } else if frame % 65 < 37 {
                self.glint(x + 3, y - s / 2 - 4 + bob, 3 + wobble(frame, 37, 1), GOLD);
            }
        }
    }

    fn escorts(&mut self, g: &Town) {
        let sea = &g.sea;
        if g.home.towns() > 0 {
            for i in 0..if g.home.hull() == Hull::Fleet { 2 } else { 1 } {
                let (x, y) = xy(g.boat(i));
                self.shade(x, y + 2, 27, 6, 89);
                self.actor(BOAT + 32 * i as u8, x, y - 10 + wobble(self.t, 88, 2), 30);
            }
        }
        if g.home.befriended >= 3 {
            let (x, y) = xy(sea.player.pos);
            let a = x + wobble(self.t, 181, 34);
            let b = y - 3 + wobble(self.t.wrapping_add(45), 181, 18);
            self.dot(a, b, 19, CYAN.scale_alpha(150));
            self.actor(URCHIN, a, b, 16);
            self.glint(a + 6, b - 6, 2, CYAN);
        }
    }

    fn foes(&mut self, g: &Town) {
        let sea = &g.sea;
        for (i, e) in sea.foes.iter().enumerate() {
            let Some(e) = e else { continue };
            let (x, y) = xy(e.pos);
            let t = self.t.wrapping_add(i as u32 * 15);
            let warn = e.mode == Move::Warn;
            let size = match e.kind {
                Foe::Urchin => 27,
                Foe::Jelly => 30,
                Foe::Puffer => 33,
                Foe::Ray => 32,
            } + if e.elite { 6 } else { 0 };
            let bob = wobble(t, if e.kind == Foe::Ray { 27 } else { 70 }, 2);
            let pose = if e.kind == Foe::Ray {
                t % 26 >= 13
            } else {
                warn || (e.kind == Foe::Jelly && t % 40 < 15)
            };
            let tile =
                URCHIN + (e.kind as u8) * 2 + u8::from(pose) + if e.aim.x < 0 { 32 } else { 0 };
            self.shade(x, y + 4, size - 3, 7, 118);
            if e.elite {
                self.ring(x, y - 4, size / 2 + 1, GOLD);
            }
            if warn {
                let c = if e.time > 16 { GOLD } else { RED };
                self.ring(x, y - 3, size / 2 + 2 + i32::from(e.time) / 5, c);
                for d in 1..=5 {
                    let r = 14 + d * 7;
                    self.dot(x + (e.aim.x * r).to_int(), y + (e.aim.y * r).to_int(), 3, c);
                }
            }
            let squish = if warn {
                wobble(t, 8, 2)
            } else if e.mode == Move::Charge {
                3
            } else {
                bob
            };
            let float = if e.kind == Foe::Jelly { 7 } else { 4 };
            self.sprite(
                tile,
                x,
                y - float + bob,
                size + squish,
                size - squish,
                if e.hurt > 0 { 163 } else { 255 },
            );
        }
    }

    fn volley(&mut self, g: &Town) {
        let sea = &g.sea;
        for shot in sea.shots.iter().flatten() {
            let (x, mut y) = xy(shot.pos);
            // Lift the volley to the deck at launch, then let it descend.
            if shot.kind == Ammo::Spine {
                y -= i32::from(shot.ttl.saturating_sub(84)) * 4;
            }
            let (ink, id, size) = match shot.kind {
                Ammo::Spark => (CYAN, BOLT, 16),
                Ammo::Fire => (GOLD, INCOMING, 22),
                Ammo::Return => (WHITE, FIRE, 24),
                Ammo::Friend => (CYAN, 0, 5),
                Ammo::Spine => (Color::rgb(232, 120, 255), 0, 4),
            };
            for i in 1..=4 {
                self.dot(
                    x - (shot.velocity.x * i).to_int(),
                    y - (shot.velocity.y * i).to_int(),
                    6 - i,
                    ink.scale_alpha((241 - i * 50) as u8),
                );
            }
            if id > 0 {
                self.actor(if shot.velocity.x < 0 { id + 32 } else { id }, x, y, size);
            } else {
                self.dot(x, y, size + 2, ink);
                self.dot(x, y, size - 1, WHITE);
            }
        }
    }

    fn signal(&mut self, g: &Town) {
        if let Some((x, y, dx, dy)) = super::shoreline::distress(g) {
            self.dot(x, y, 25, INK.scale_alpha(213));
            self.actor(BOAT, x, y, 21);
            self.dot(x + 7, y - 8, 9, RED);
            self.fill(x + 6, y - 11, 2, 3, WHITE);
            self.fill(x + 6, y - 7, 2, 2, WHITE);
            let n = 12 + wobble(self.t, 52, 1);
            for (size, ink) in [(5, INK), (3, WHITE)] {
                for i in 0..=size {
                    let r = size - i;
                    let tip = n + i + i32::from(size == 3);
                    self.fill(
                        x + tip * dx - r * dy.abs(),
                        y + tip * dy - r * dx.abs(),
                        1 + 2 * r * dy.abs(),
                        1 + 2 * r * dx.abs(),
                        ink,
                    );
                }
            }
        }
    }

    fn steering_pad(&mut self, g: &Town) {
        if let Some((anchor, direction)) = g.pad() {
            let (x, y) = xy(anchor);
            let knob = xy(anchor + direction * crate::types::Fixed::from_int(21));
            self.dot(x, y, 44, INK.scale_alpha(73));
            self.ring(x, y, 21, WHITE.scale_alpha(144));
            self.dot(knob.0, knob.1, 13, INK.scale_alpha(175));
            self.dot(knob.0, knob.1, 10, WHITE.scale_alpha(214));
        }
    }

    fn bursts(&mut self, g: &Town) {
        for b in &g.sea.sparks {
            if b.ttl == 0 {
                continue;
            }
            let (x, y) = xy(b.pos);
            let rise = 22 - i32::from(b.ttl);
            match b.effect {
                Effect::Spray => {
                    let r = 14 - i32::from(b.ttl);
                    for side in [-1, 1] {
                        self.dot(x + r * side, y - r / 2, 3, WHITE.scale_alpha(b.ttl * 14));
                    }
                }
                Effect::Plank | Effect::Heart => {
                    self.actor(
                        if b.effect == Effect::Heart {
                            HEART
                        } else {
                            WOOD
                        },
                        x,
                        y - rise * 2,
                        14,
                    );
                    self.glint(x - 10, y - rise * 2, 2, GOLD);
                }
                Effect::Zap => {
                    self.actor(BOLT, x, y, 26 + rise);
                }
                Effect::Dodge => self.shade(x, y, 20, 6, b.ttl * 3),
                _ => {
                    let color = match b.effect {
                        Effect::Shield => CYAN,
                        Effect::Hit => RED,
                        _ => GOLD,
                    };
                    let r = 7 + rise;
                    self.ring(x, y, r, color.scale_alpha(b.ttl * 10));
                    for side in [-1, 1] {
                        self.glint(
                            x + side * r,
                            y - (rise * (22 - rise)) / 6,
                            1 + i32::from(b.ttl / 7),
                            color,
                        );
                    }
                }
            }
        }
    }

    fn octopus(&mut self, g: &Town) {
        let boss = &g.sea.boss;
        let (x, y) = xy(g.sea.kraken());
        let jaw = if boss.volley <= 30 {
            (30 - i32::from(boss.volley)) / 3
        } else {
            0
        };
        let bob = wobble(self.t, 109, 2);
        let jolt = if boss.hurt > 0 {
            wobble(self.t, 8, 4)
        } else {
            0
        };
        let height = 104 + bob + jaw;
        let rect = self.center(x + jolt, y - 6, 190 + jaw, height);
        let src = Rect::new(0, 0, 252, 143);
        if self.p.visible(rect) {
            self.art.boss.region(&mut self.p, src, rect);
        }
        for i in 0..i32::from(boss.locks) {
            let shake = if i + 1 == i32::from(boss.locks) && boss.volley < 45 {
                wobble(self.t, 7, 2)
            } else {
                0
            };
            self.actor(
                LOCK,
                x + (i - 1) * 31 + shake,
                y - 9 + (1 - (i - 1).abs()) * 5,
                17,
            );
        }
        if boss.volley < 35 {
            self.actor(INCOMING, x, y + 19, 9 + jaw);
            self.ring(x, y + 19, 9 + i32::from(boss.volley / 4), GOLD);
        }
        if boss.wing > 0 {
            let (a, b) = xy(boss.sweep);
            self.ring(a, b, 24, RED);
            if boss.wing <= 23 {
                let r = self.center(a, b - 13, 50, 41);
                self.art.boss.region(
                    &mut self.p,
                    Rect::new(if boss.wing > 12 { 0 } else { 84 }, 144, 84, 84),
                    r,
                );
            }
        }
    }

    pub(super) fn school(&mut self, x: i32, y: i32, d: i32) {
        let dx = wobble(self.t, 300, 20);
        let dir = if (75..225).contains(&(self.t % 300)) {
            -d
        } else {
            d
        };
        let ink = Color::rgba(0, 36, 104, 180);
        for (i, (ox, oy)) in [(2, 4), (-10, 9), (12, 0), (-4, -3), (12, 11)]
            .iter()
            .enumerate()
        {
            let x = x + ox + dx * d;
            let y = y + oy + wobble(self.t.wrapping_add(i as u32 * 15), 81, 2);
            self.fill(x - 2, y, 5, 2, ink);
            self.fill(x - 3 * dir, y, 1, 3, ink);
        }
    }

    pub(super) fn sparkle(&mut self, dark: bool) {
        for i in 0..10 {
            let t = self.t.wrapping_add(41 * i);
            let drift = t % 107;
            if drift < 27 {
                let x = (37 + 73 * i as i32) % self.w;
                let y = 26 + (87 + 51 * i as i32) % (self.h - 26).max(1);
                self.glint(
                    x,
                    y,
                    1 + (13 - (13 - drift as i32).abs()) / 5,
                    if dark { CYAN } else { WHITE },
                );
            }
        }
    }
}
