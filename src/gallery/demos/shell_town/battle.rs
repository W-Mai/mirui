use super::art::*;
use crate::gallery::play::shell_town::{Ammo, Effect, Foe, Move, Prize, Route, Town, Weather};
use crate::prelude::{Color, Rect};

impl Frame<'_, '_, '_> {
    pub(super) fn paint_tide_pool(&mut self, g: &Town) {
        self.scenery(g);
        self.steering_pad(g);
        if !g.home.reduce_motion {
            for b in &g.sea.sparks {
                if b.ttl > 0 && (b.effect != Effect::Scuff || g.sea.depth(b.pos) < 4) {
                    self.tracks(b);
                }
            }
        }
        self.ground(g);
        self.supports(g);
        self.volley(g);
        self.signal(g);
        self.bursts(g);
    }

    fn scenery(&mut self, g: &Town) {
        let sea = &g.sea;
        let boss = !g.roaming();
        if boss {
            self.sea(2);
            if !g.home.reduce_motion {
                self.sparkle(true);
            }
        } else {
            let high = match g.trip.route {
                Route::Cove => 9,
                Route::Fjord => 10,
                Route::Caldera => 11,
                Route::Wreck | Route::Mangrove => 12,
                _ if sea.weather == Weather::Moon => 9,
                _ => 1,
            };
            let low = match g.trip.route {
                Route::Shoal | Route::Mill => 0,
                Route::Temple | Route::Cove => 5,
                Route::Fjord => 6,
                Route::Caldera => 7,
                Route::Wreck | Route::Mangrove => 8,
            };
            self.shoreline(g, low, high);
        }
        if sea.weather == Weather::Current {
            let dir = i32::from(sea.current) * if sea.elapsed % 500 < 250 { 1 } else { -1 };
            for i in 0..5 {
                let y = 60 + (i * 61) % (self.h - 73);
                let x = (i * 83 + dir * (self.t % 4096) as i32).rem_euclid(self.w);
                if sea.depth(crate::gallery::play::plane::Vec2::new(x.into(), y.into())) < 5 {
                    continue;
                }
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

    pub(super) fn cargo(
        &mut self,
        g: &Town,
        at: crate::gallery::play::plane::Vec2,
        kind: Prize,
        age: u16,
        frame: u32,
    ) {
        let sea = &g.sea;
        let (x, y) = xy(at);
        let water = sea.depth(at);
        let bob = if water <= 2 {
            0
        } else {
            wobble(frame, 75, if water > 10 { 2 } else { 1 })
        };
        let (icon, s) = match kind {
            Prize::Pearl => {
                if age < 250 || frame % 12 < 8 {
                    let y = y - 3 + bob;
                    self.shade(x, y + 7, 19, 6, 145);
                    self.dot(x, y, 21 + wobble(frame, 65, 3), CYAN.scale_alpha(70));
                    self.dot(x, y, 15, INK);
                    self.dot(x, y, 13, CYAN);
                    self.dot(x, y - 1, 10, WHITE);
                    self.dot(x + 2, y + 1, 6, Color::rgb(195, 161, 255));
                    self.glint(x - 4, y - 5, 3, GOLD);
                }
                return;
            }
            Prize::Heart => (HEART, 18),
            Prize::Logs => (WOOD, 24),
            Prize::Chest => (CHEST, 26),
            Prize::Sailor => (BOAT, 29),
        };
        if water > 3 {
            let surface = y + 5 - water / 6;
            let rect = self.center(x, y - 3 + bob, s, s);
            self.immersed(icon, rect, surface, 255);
            self.foam(x, surface, s * 3 / 8, 145);
        } else {
            self.shade(x, y + 4, s - 2, 7, 117);
            self.actor(icon, x, y - 3, s);
        }
        if kind == Prize::Sailor {
            self.dot(x, y - 26 + bob, 12, RED);
            self.fill(x - 1, y - 30 + bob, 2, 5, WHITE);
            self.fill(x - 1, y - 24 + bob, 2, 2, WHITE);
        } else if frame % 65 < 37 {
            self.glint(x + 3, y - s / 2 - 4 + bob, 3 + wobble(frame, 37, 1), GOLD);
        }
    }

    pub(super) fn foe(&mut self, g: &Town, i: usize) {
        let sea = &g.sea;
        let Some(e) = sea.foes[i] else {
            return;
        };
        let (x, y) = xy(e.pos);
        let water = sea.depth(e.pos);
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
        let tile = URCHIN + (e.kind as u8) * 2 + u8::from(pose) + if e.aim.x < 0 { 32 } else { 0 };
        if water < 5 {
            self.shade(x, y + 4, size - 3, 7, 118);
        }
        if e.rush != 0 {
            self.part(super::fittings::PENNANT, x + 9, y - size / 2 - 6, 18);
        }
        if e.elite {
            self.ring(x, y - 4, size / 2 + 1, GOLD);
        }
        if warn {
            let c = if e.time > 16 { GOLD } else { RED };
            self.ring(x, y - 3, size / 2 + 2 + i32::from(e.time) / 5, c);
            for d in 1..=5 {
                let r = 14 + d * 7;
                let next = e.pos + e.aim * r.into();
                if g.roaming() && !sea.clear_path(e.pos, next) {
                    break;
                }
                let (u, v) = xy(next);
                self.dot(u, v, 3, c);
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
        let area = self.center(x, y - float + bob, size + squish, size - squish);
        let line = if water > 4 {
            y + 6 - water / 4
        } else {
            y + size
        };
        self.immersed(tile, area, line, if e.hurt > 0 { 163 } else { 255 });
        if water > 4 {
            self.foam(
                x,
                line,
                size * 3 / 8,
                if e.mode == Move::Charge { 220 } else { 137 },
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
            // A life ring reads as a bearing even over land. The actual
            // rescue boat retains its own flag and contact shadow.
            self.dot(x, y, 23, INK.scale_alpha(220));
            self.dot(x, y, 18, RED);
            self.fill(x - 2, y - 9, 4, 18, WHITE);
            self.fill(x - 9, y - 2, 18, 4, WHITE);
            self.dot(x, y, 9, INK);
            self.dot(x, y, 5, CYAN.scale_alpha(112));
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
            if g.home.reduce_motion
                && matches!(
                    b.effect,
                    Effect::Scuff
                        | Effect::Ripple
                        | Effect::Wake
                        | Effect::Spray
                        | Effect::Chip
                        | Effect::Shatter
                )
            {
                continue;
            }
            let rise = 22 - i32::from(b.ttl);
            match b.effect {
                Effect::Scuff | Effect::Ripple | Effect::Wake => continue,
                Effect::Shatter => {
                    // Fragments fly on separate arcs and fall back into the
                    // water. Keep the shell and the aiming cue readable.
                    let a = b.ttl * 11;
                    let violet = Color::rgb(130, 84, 213);
                    let ice = Color::rgb(238, 202, 255);
                    if rise < 6 {
                        self.glint(x, y - 6, 10 - rise, ice);
                    }
                    for i in [-1, 1] {
                        for k in 0..3 {
                            let u = x + i * (5 + rise * (5 + k) / 5 + k * 3);
                            let v = y - 3 + rise / 2 - rise * (22 - rise) / (4 + 2 * k) + k * 3;
                            let side = if k == 0 { 6 } else { 4 };
                            self.fill(u - side / 2, v - side / 2, side, side, INK.scale_alpha(a));
                            self.fill(
                                u - side / 2 + 1,
                                v - side / 2,
                                side - 1,
                                side - 1,
                                violet.scale_alpha(a),
                            );
                            self.fill(
                                u - side / 2 + 1,
                                v - side / 2,
                                side - 2,
                                1,
                                ice.scale_alpha(a),
                            );
                        }
                    }
                }
                Effect::Treasure => {
                    let h = rise * (36 - rise) / 8;
                    let opacity = b.ttl.saturating_mul(20);
                    self.sprite(CHEST, x, y - h, 17, 17, opacity);
                    for i in [-1, 1] {
                        self.glint(
                            x + i * (10 + rise / 3),
                            y - h + 3 * i,
                            1 + i32::from(b.ttl / 7),
                            GOLD,
                        );
                    }
                }
                Effect::Chip => {
                    let age = 12 - i32::from(b.ttl);
                    for i in [-1, 1] {
                        let u = x + i * (4 + age);
                        let v = y - age * (12 - age) / 4;
                        self.fill(u - 2, v - 2, 4, 4, INK.scale_alpha(b.ttl * 17));
                        self.fill(u - 2, v - 2, 3, 2, WHITE.scale_alpha(b.ttl * 20));
                        self.fill(u + 3 * i, v - 4, 2, 2, GOLD.scale_alpha(b.ttl * 20));
                    }
                }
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
        let jolt = if boss.hurt > 0 && !g.home.reduce_motion {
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
            let shake =
                if !g.home.reduce_motion && i + 1 == i32::from(boss.locks) && boss.volley < 45 {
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
            for at in g.strikes() {
                let (a, b) = xy(at);
                self.ring(a, b, 24, RED);
                if boss.wing > 12 {
                    let countdown = i32::from(boss.wing - 12);
                    self.ring(
                        a,
                        b,
                        3 + countdown / 2,
                        if countdown <= 12 { WHITE } else { GOLD },
                    );
                    for sign in [-1, 1] {
                        self.fill(a + sign * 23 - 2, b - 1, 5, 3, WHITE);
                        self.fill(a - 1, b + sign * 23 - 2, 3, 5, WHITE);
                    }
                }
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
