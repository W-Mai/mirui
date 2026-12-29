//! Support gear is attached to the same moving shell as the basic weapon.
use super::art::*;
use crate::gallery::play::shell_town::{Fitting, Pair, Tool, Town};
use crate::prelude::*;

fn heading(x: i32, y: i32) -> u8 {
    if x.abs() * 5 < y.abs() * 2 {
        if y > 0 { 2 } else { 6 }
    } else if y.abs() * 5 < x.abs() * 2 {
        if x >= 0 { 0 } else { 4 }
    } else {
        match (x >= 0, y >= 0) {
            (true, true) => 1,
            (false, true) => 3,
            (false, false) => 5,
            _ => 7,
        }
    }
}

impl Frame<'_, '_, '_> {
    fn arc_flash(&mut self, (a, b): (i32, i32), (x, y): (i32, i32)) {
        let n = ((x - a).abs().max((y - b).abs()) / 9).clamp(2, 14);
        let mut from = (a, b);
        for j in 1..=n {
            let k = if j == n {
                0
            } else if (self.t / 3 + j as u32) & 1 == 0 {
                3
            } else {
                -3
            };
            let to = (
                a + (x - a) * j / n + k * (y - b).signum(),
                b + (y - b) * j / n - k * (x - a).signum(),
            );
            // Basic strip displays have no path stroker. March a short,
            // stepped highlight through each kink of the discharge.
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let steps = (dx.abs().max(dy.abs()) + 1) / 2;
            for i in 0..steps {
                let x = from.0 + dx * i / steps;
                let y = from.1 + dy * i / steps;
                self.fill(x - 1, y - 1, 4, 4, CYAN);
                self.fill(x, y, 2, 2, WHITE);
            }
            from = to;
        }
    }

    pub(super) fn demo(
        &mut self,
        pair: Pair,
        (a, b): (i32, i32),
        (x, y): (i32, i32),
        d: i32,
        t: u32,
    ) {
        let elapsed = (t % 105) as i32;
        let tick = (elapsed - 22).clamp(0, 35);
        let u = a + (x - a) * tick / 35;
        let v = b + (y - b) * tick / 35;
        let r = (d / 3).max(10);
        let hit = if (57..67).contains(&elapsed) {
            (67 - elapsed) / 2
        } else {
            0
        };
        let side = (x - a).signum();
        let bob = wobble(t + 19, 52, 2);
        let origin = (a + side * r, b - r / 3);
        self.actor(URCHIN, x + side * hit, y + bob - hit, d / 2);
        if let Some(tr) = pair.trigger {
            self.part(tr as u8, origin.0, origin.1, r);
        }
        if (15..32).contains(&elapsed) {
            self.glint(origin.0, origin.1, (32 - elapsed) / 2, GOLD);
        }
        if (22..57).contains(&elapsed) {
            match pair.tool {
                Some(Tool::Whistle) => {
                    for i in -1..=1 {
                        let n = if pair.matched() {
                            (tick - 17) * r * i / 24
                        } else {
                            r * i / 3
                        };
                        self.part(
                            56 + heading(x - a, y - b) + ((t / 4) % 3) as u8 * 8,
                            u - (y - b).signum() * n,
                            v + side * n,
                            r * 3 / 4,
                        );
                    }
                }
                Some(Tool::Barbs) => {
                    self.ring(
                        a,
                        b,
                        ((x - a).abs().max((y - b).abs()) * tick / 35).max(1),
                        CYAN,
                    );
                }
                Some(Tool::Coil) => self.arc_flash(origin, (x, y)),
                Some(Tool::Oil) => {
                    for k in 0..=tick / 9 {
                        self.part(
                            52 + ((t / 5 + k as u32) % 4) as u8,
                            a + (x - a) * k / 4,
                            b + (y - b) * k / 4,
                            r,
                        );
                    }
                }
                Some(Tool::Raft) => {
                    let angle = Fixed::from_int((tick - 35) * 10);
                    let rx = Fixed::cos_deg(angle) * (x - a) - Fixed::sin_deg(angle) * (y - b);
                    let ry = Fixed::sin_deg(angle) * (x - a) + Fixed::cos_deg(angle) * (y - b);
                    self.part(
                        80 + ((t / 2) % 16) as u8,
                        a + rx.round().to_int(),
                        b + ry.round().to_int(),
                        r,
                    );
                }
                _ => {
                    let count = if pair.tool.is_some() { 1 } else { 0 };
                    for j in -count..=count {
                        self.dot(u, v + j * tick * (35 - tick) / 30, 6, INK);
                        self.dot(u, v + j * tick * (35 - tick) / 30, 4, GOLD);
                    }
                }
            }
        }
        self.glint(x, y, hit * 2, WHITE);
    }

    pub(super) fn mounts(&mut self, g: &Town, x: i32, y: i32) {
        let sea = &g.sea;
        self.crab(g, x, y, 64);
        for (i, &pair) in g.outfit.active.iter().enumerate() {
            if pair == Pair::default() {
                continue;
            }
            let dir = if i == 0 { -1 } else { 1 };
            let x = x + dir * 21;
            let y = y - 17 + wobble(self.t, 50, 1);
            let hue = if i == 0 { CYAN } else { GOLD };
            let part = pair
                .tool
                .map(Fitting::Tool)
                .or_else(|| pair.trigger.map(Fitting::Trigger));
            let Some(part) = part else {
                continue;
            };
            let r = self.center(x, y, 16, 16);
            self.p.fill(r, INK, Fixed::from_int(3));
            self.part(part.index(), x, y, 14);
            if pair == g.outfit.rig.sides[i] {
                self.p.border(r, hue, Fixed::ONE, Fixed::from_int(3));
            } else {
                for k in [-6, -2, 2, 6] {
                    self.fill(x + k - 1, y - 8, 2, 1, hue);
                    self.fill(x + k - 1, y + 7, 2, 1, hue);
                }
            }
            if sea.high {
                let n = sea.skills.sides[i].fraction(pair, sea.elapsed);
                self.fill(x - 8, y + 9, 16, 3, INK);
                if n > 0 {
                    self.fill(x - 8, y + 10, n, 1, hue);
                }
            }
        }
    }

    pub(super) fn supports(&mut self, g: &crate::gallery::play::shell_town::Town) {
        use super::fittings::PENNANT;
        let sea = &g.sea;
        if sea.skills.chase.visible() {
            let (x, y) = xy(sea.skills.chase.at);
            self.ring(x, y, 15 + wobble(self.t, 30, 3), RED);
            self.part(PENNANT, x, y - 6 + wobble(self.t, 22, 1), 24);
        }
        if !sea.high || (!g.roaming() && sea.boss.locks == 0) {
            return;
        }
        let (cx, cy) = xy(sea.player.pos);
        for (i, &pair) in g.outfit.active.iter().enumerate() {
            if pair == Pair::default() {
                continue;
            }
            let sign = if i == 0 { -1 } else { 1 };
            let side = &sea.skills.sides[i];
            let e = &side.effect;
            let x = cx + sign * 21;
            let y = cy - 15;
            let hue = if i == 0 { CYAN } else { GOLD };
            if e.life != 0 && e.age < 10 {
                self.glint(x, y - 4, 6 - i32::from(e.age) / 2, hue);
            }
            if e.life == 0 {
                continue;
            }
            let (a, b) = xy(e.origin);
            let age = i32::from(e.age);
            let t = u32::from(e.age);
            match pair.tool {
                None | Some(Tool::Fan) => {
                    for (j, q) in e.targets().enumerate() {
                        let (u, v) = xy(q);
                        let skew = if e.count == 2 {
                            if j == 0 { -1 } else { 1 }
                        } else {
                            0
                        };
                        let step = |k: i32| {
                            let bias = skew * k * (11 - k) / 4;
                            let x = a + (u - a) * k / 11 - bias * (v - b).signum();
                            let y = b + (v - b) * k / 11 + bias * (u - a).signum();
                            (x, y)
                        };
                        for tail in (0..if g.home.reduce_motion { 1 } else { 4 }).rev() {
                            let (x, y) = step((age - tail).max(0));
                            let d = 5 - tail;
                            self.dot(x, y - 4, d + 1, INK);
                            self.dot(x, y - 4, d, if tail == 0 { WHITE } else { hue });
                        }
                    }
                }
                Some(Tool::Coil) => {
                    let mut prev = (a, b - 3);
                    for q in e.targets() {
                        let (x, y) = xy(q);
                        self.arc_flash(prev, (x, y - 3));
                        self.glint(x, y - 3, 4 - age / 4, hue);
                        prev = (x, y - 3);
                    }
                }
                Some(Tool::Oil) => {
                    for (j, q) in e.targets().enumerate() {
                        let (x, y) = xy(q);
                        let d = if pair.matched() { 22 } else { 34 };
                        let alpha = if e.life - e.age < 6 { 112 } else { 210 };
                        self.dot(x, y, d, RED.scale_alpha(alpha / 2));
                        self.ring(x, y, d / 2, GOLD.scale_alpha(alpha));
                        self.part(52 + ((t / 4 + j as u32) % 4) as u8, x, y - d / 4, d);
                    }
                }
                Some(Tool::Raft) => {
                    for k in 0..e.count {
                        if e.gone & (1 << k) != 0 {
                            continue;
                        }
                        let (x, y) = xy(e.raft(k));
                        let turn = (t * 16 / u32::from(e.life) + 4) as u8 % 16;
                        self.shade(x, y + 1, 18, 6, 120);
                        self.part(80 + turn, x, y - 2, 20);
                        self.foam(x, y + 4, 6, 168);
                    }
                }
                Some(Tool::Barbs) => {
                    let tick = age % 25;
                    if tick < 16 {
                        let limit = if pair.matched() { 32 } else { 38 };
                        for k in 0..8 {
                            let angle = Fixed::from_int(k * 45);
                            let r = 10 + tick * (limit - 10) / 15;
                            let x = a + (Fixed::cos_deg(angle) * r).round().to_int();
                            let y = b + (Fixed::sin_deg(angle) * r).round().to_int();
                            self.dot(x, y, 5, INK);
                            self.dot(x, y, 3, WHITE);
                        }
                        self.ring(a, b, (tick + 2) * limit / 17, Color::rgb(255, 152, 253));
                    }
                }
                Some(Tool::Whistle) => {
                    for k in 0..usize::from(e.count) {
                        if e.gone & (1 << k) != 0 {
                            continue;
                        }
                        let (x, y) = xy(e.points[k + 2] - e.points[k]);
                        for j in -1..=1i32 {
                            let (u, v) =
                                xy(e.school(k, e.age.saturating_sub(2 * j.unsigned_abs() as u8)));
                            let f = t / 3 + (1 + j) as u32;
                            let b = (7 + wobble(f, 8, 1)) * j;
                            let x0 = u - y.signum() * b;
                            let y0 = v + x.signum() * b;
                            self.part(
                                56 + heading(x, y) + (f % 3) as u8 * 8,
                                x0,
                                y0 - 3,
                                if j == 0 { 16 } else { 11 },
                            );
                            self.dot(x0 - x.signum() * 8, y0 - y.signum() * 8, 2, WHITE);
                        }
                    }
                }
            }
        }
    }
}
