//! Little scenes between crossings. Only the illustration repaints while
//! the log is open. The game underneath stays at the exact point of pause.
use super::art::*;
use super::scene::{coast_id, port_id};
use crate::gallery::play::shell_town::{GUIDE_PAGES, Game, Job, Page, Town};
use crate::prelude::Rect;

impl Frame<'_, '_, '_> {
    pub(super) fn postcard(&mut self, g: &Town) {
        let (w, h) = (self.w, self.h);
        let dark = matches!(g.page, Page::Wreck | Page::Guide)
            || (g.page == Page::Prize
                && (g.pier.receipt.stars == 0 || g.pier.chosen == Game::Beacon));
        let plate = if dark { 2 } else { 3 };
        let height = (256 * h / w).clamp(16, 256);
        let window = self.bounds(5, 3, w - 10, h - 8);
        self.art.water[plate].region(
            &mut self.p,
            Rect::new(0, (256 - height) / 2, 256, height),
            window,
        );
        self.fill(
            5,
            3,
            w - 10,
            h - 8,
            INK.scale_alpha(if dark { 60 } else { 95 }),
        );
        for y in [2, h - 5] {
            self.fill(5, y, w - 10, 2, INK);
            self.fill(6, y + 1, w - 12, 1, DIM.scale_alpha(136));
        }
        let s = (h * 3 / 5).min(99).min(w / 3);
        let t = self.t as i32;
        let bob = wobble(self.t, 88, 2);
        let y = h / 2;
        let phase = t.min(30);
        for i in 0..6 {
            let local = (t + i * 17) % 84;
            if local < 24 {
                self.glint(
                    14 + (i * 89) % (w - 28),
                    15 + (37 + i * 59) % (h - 30),
                    1 + (12 - (local - 12).abs()) / 4,
                    WHITE,
                );
            }
        }

        match g.page {
            Page::Guide => self.lesson(g, s),
            Page::Prize => self.payout(g, s),
            Page::Landfall => {
                let beacon = g.trip.leg == 2;
                // Keep both wakes on the water throughout the approach. The
                // equipment strip and the frame are outside the moving scene.
                let equipped = g.outfit.rig.filled();
                let icon = (s / 3).clamp(16, 28);
                let left = if equipped { 7 + icon + 8 + 4 } else { 8 };
                let water = w - left - 8;
                let middle = left + water / 2;
                let port = left + water * 4 / 5;
                let s = s.min(water * 5 / 16);
                let id = if beacon {
                    port_id(g.home.berth as u8)
                } else {
                    coast_id(g.trip.route)
                };
                self.shade(port, y + s / 3, s, s / 4, 123);
                self.coast(id, port, y + bob, s * 5 / 4);
                let u = left + water / 7 + (water / 4 - water / 7) * phase / 30;
                let v = y + bob - if beacon { s / 8 } else { 0 };
                self.ship(g, u, v, s * 7 / 8);
                self.foam(u, v + s / 4, s / 3, 220);
                if beacon {
                    let escort_x = u - s / 7;
                    let escort_y = v + 3 * s / 5;
                    self.actor(BOAT, escort_x, escort_y, s / 2);
                    self.foam(escort_x, escort_y + 3 * s / 20, s / 5, 161);
                }
                if beacon && let Some(fish) = g.ledger.buddy {
                    let d = s * 3 / 5;
                    let cy = y - s / 7 + bob;
                    self.item(3, middle, cy, d + 9, 248);
                    self.item(9 + fish as u8, middle, cy, d, 255);
                    if g.ledger.trainee().is_none() {
                        self.item(0, middle + d / 3, cy - d / 3, d / 2, 255);
                        self.glint(middle + d / 2, cy - d / 2, 4, WHITE);
                    }
                    if g.order.complete() {
                        self.item(0, u - s / 6, v - s / 3, s / 3, 255);
                    }
                } else if g.order.complete() {
                    let size = s / 2 + phase * (30 - phase) * s / 1100;
                    self.dot(middle, y - s / 7, size + 6, INK);
                    self.item(0, middle, y - s / 7, size, 255);
                    self.glint(middle + size / 3, y - s / 7 - size / 3, 4, WHITE);
                } else {
                    self.actor(if beacon { HEART } else { CHEST }, middle, y - s / 7, s / 2);
                }
                if equipped {
                    let d = icon;
                    let area = self.bounds(7, 6, d + 8, h - 14);
                    self.art.faces.case(&mut self.p, Face::Inset as u8, area);
                    for (k, pair) in g.outfit.rig.sides.into_iter().enumerate() {
                        let cy = h / 2 + (2 * k as i32 - 1) * (h - 14) / 4;
                        if let Some(part) = pair
                            .tool
                            .map(crate::gallery::play::shell_town::Fitting::Tool)
                            .or_else(|| {
                                pair.trigger
                                    .map(crate::gallery::play::shell_town::Fitting::Trigger)
                            })
                        {
                            self.part(part.index(), 11 + d / 2, cy, d);
                        } else {
                            self.ring(11 + d / 2, cy, d / 3, DIM);
                        }
                    }
                    let mark = self.center(11 + d / 2, h / 2, 16, 16);
                    self.art
                        .marks
                        .draw(&mut self.p, super::finish::Mark::Swap as u8, mark);
                    if g.focus == Some(crate::gallery::play::shell_town::Command::Loadout) {
                        self.p.border(
                            area,
                            GOLD,
                            crate::types::Fixed::ONE,
                            crate::types::Fixed::ZERO,
                        );
                    }
                }
                for i in 0..3 {
                    let x = middle + (i - 1) * 14;
                    let y = h * 4 / 5 - 3;
                    self.dot(x, y, 12, INK);
                    self.dot(
                        x,
                        y,
                        8,
                        if i <= i32::from(g.trip.leg) {
                            GOLD
                        } else {
                            DIM.scale_alpha(130)
                        },
                    );
                }
            }
            _ => {
                let x = w / 4;
                self.coast(port_id(g.home.berth as u8), x, y + bob, s * 5 / 4);
                let u = w * 7 / 10 - phase * w / 170;
                self.actor(BOAT + 32, u, y - bob, s);
                self.foam(u, y - bob + s / 4, s / 3, 215);
                if g.page == Page::Retreat && g.trip.catch > 0 {
                    self.actor(WOOD, w * 4 / 5, y + s / 5 + bob, s / 2);
                } else if g.page == Page::Wreck {
                    self.actor(0, w * 4 / 5, y + s / 5 + bob, s / 2);
                    self.foam(w * 4 / 5, y + s / 3 + bob, s / 5, 201);
                }
            }
        }
    }

    fn payout(&mut self, g: &Town, s: i32) {
        let r = g.pier.receipt;
        let won = r.stars != 0;
        let (w, h) = (self.w, self.h);
        let x = w / 2;
        let t = self.t as i32;
        let size = s * (80 + t.min(10) * 2) / 100;
        let y = if won { h * 39 / 100 } else { h / 2 };
        let v = y + wobble(self.t, 89, 2);
        let id = if r.game == Game::Fishing && won {
            9 + r.fish
        } else {
            6 + r.game as u8
        };
        for d in [-1, 1] {
            let u = x + w * d / 4;
            if won {
                let piece = match r.game {
                    Game::Beacon => BOLT,
                    Game::Market => WOOD,
                    Game::Fishing => HEART,
                };
                self.actor(piece, u, v - d * 3, s * 2 / 5);
                self.glint(u + s / 8, v - d * 3 - s / 6, 3, WHITE);
            } else {
                self.school(u, y, d);
            }
        }
        self.shade(x, v + size / 3, size, size / 5, 137);
        self.item(id, x, v, size, 255);
        if won {
            let step = (h / 5).min(34);
            for i in 0..3 {
                let x = w / 2 + (step + 5) * (i - 1);
                let y = h - step / 2 - 9;
                let bright = i < i32::from(r.stars) && t >= 5 * i;
                let pop = (t - 5 * i).clamp(0, 14);
                self.dot(x, y, step + 3, INK);
                self.item(
                    0,
                    x,
                    y,
                    if bright {
                        step + pop * (14 - pop) / 7
                    } else {
                        step
                    },
                    if bright { 255 } else { 62 },
                );
            }
        }
    }

    fn lesson(&mut self, g: &Town, s: i32) {
        let (w, h) = (self.w, self.h);
        let frame = (self.t % 160) as i32;
        let (a, b) = (w / 4, w * 3 / 4);
        let v = h / 2 + 5;
        let span = b - a;
        let progress = |start: i32, duration: i32| (frame - start).clamp(0, duration);
        let approach = progress(8, 55);
        let dash = progress(78, 19);
        let bob = wobble(self.t, 62, 2);
        let u = match g.selection {
            0 => a + progress(12, 98) * span / 98,
            1 | 2 => a + dash * span / 24,
            _ => a,
        };
        let mut crab = true;
        let mut shield = false;
        match g.selection {
            0 => {
                for j in 1..=2 {
                    let target = a + j * span / 2;
                    if u < target - 9 {
                        self.actor(WOOD, target, v + bob, s / 2);
                    } else if u < target + 11 {
                        self.glint(target, v, 8, GOLD);
                    }
                }
                self.fill(a, v + s / 3, u - a + 1, 2, CYAN);
                self.dot(u, v + s / 3, 9, WHITE);
            }
            1 => {
                shield = (42..86).contains(&frame);
                let x = b - approach * (span - s / 2) / 55 + dash * span / 29;
                self.actor(URCHIN, x, v + bob, s / 2);
                if (61..76).contains(&frame) {
                    self.glint(a + s / 3, v, 6, GOLD);
                }
            }
            2 => {
                let x = b - s / 4;
                shield = frame < 82;
                if frame < 95 {
                    self.actor(ROCK, x, v, s * 3 / 4);
                } else {
                    for d in [-1, 1] {
                        let dt = progress(95, 25);
                        self.actor(ROCK, x + d * dt, v - d * dt, s * (26 - dt) / 100);
                    }
                    self.actor(CHEST, x, v - s / 4, s / 2);
                }
            }
            3 => {
                shield = (42..86).contains(&frame);
                let box_ = self.center(b, v - 8, s * 3 / 2, s * 9 / 10);
                self.art
                    .boss
                    .region(&mut self.p, Rect::new(0, 0, 252, 143), box_);
                if frame < 113 {
                    self.actor(LOCK, b, v, s / 3);
                    let x =
                        b - approach * (span - s / 2) / 55 + progress(78, 35) * (span - s / 2) / 35;
                    self.actor(if frame < 78 { INCOMING } else { FIRE }, x, v, 23);
                } else {
                    self.glint(b, v, 8, GOLD);
                }
            }
            4 => {
                self.coast(4, b, v - 5, s);
                let x = a + approach * span / 78;
                self.actor(BOAT, x, v + bob, s / 2);
                self.foam(x, v + s / 6, s / 4, 157);
                self.actor(HEART, b, v - s / 3, 20);
            }
            6 => {
                crab = false;
                self.crab(g, w / 2, v + s / 5, s);
                for (x, trigger, tool) in [(a, 3, 11), (b, 4, 10)] {
                    let d = s / 2;
                    for (y, id) in [(v - d / 2 - 8, trigger), (v + d / 2 - 5, tool)] {
                        self.dot(x, y, d, INK);
                        self.part(id, x, y, d);
                    }
                }
            }
            7 => {
                crab = false;
                self.actor(CHEST, b, v, s * 2 / 3);
                for i in 0..3 {
                    let offset = progress(15 + i * 31, 38);
                    if offset < 38 {
                        self.actor(
                            WOOD,
                            a + span * offset / 38,
                            v + (i - 1) * s / 3 + bob,
                            s / 2,
                        );
                    } else if offset == 38 && frame < 68 + i * 31 {
                        self.glint(b, v, 5, GOLD);
                    }
                }
            }
            8 => {
                self.part(4, w / 2, v - 5, s * 2 / 3);
                let drift = progress(15, 56);
                if drift < 56 {
                    self.actor(FIRE, b - drift * span / 112, v - 4, 22);
                } else {
                    self.actor(WOOD, b, v, s / 2);
                    self.part(15, b, v - s / 3, s / 2);
                    self.glint(w / 2, v, (80 - frame).clamp(0, 6), GOLD);
                }
            }
            9 => {
                crab = false;
                self.actor(BOAT, w / 2, v + bob, s);
                self.part(
                    super::fittings::SAIL + 23,
                    w / 2 + s / 9,
                    v - s / 4 + bob,
                    s * 2 / 3,
                );
                self.part(3, a, v, s / 2);
                self.part(11, b, v, s / 2);
            }
            _ => {
                crab = false;
                self.coast(0, w / 2, h / 3, s * 3 / 4);
                let step = s * 2 / 3;
                for job in Job::ALL {
                    let x = w / 2 + (job as i32 * 2 - 3) * step / 2;
                    let y = h * 2 / 3;
                    self.socket(
                        x,
                        y,
                        step - 3,
                        INK,
                        if frame / 40 == job as i32 { GOLD } else { DIM },
                    );
                    self.actor(contract_icon(job), x, y, step - 10);
                }
            }
        }
        if crab {
            self.actor(0, u - 3, v - 9 + bob, s * 7 / 10);
            if !shield {
                self.actor(3, u + 8, v + s / 12, s / 2);
            }
            if shield {
                self.ring(u, v - 5, s * 2 / 5, CYAN);
            }
            self.foam(u, v + s / 5, s / 3, 175);
        }
        for i in 0..i32::from(GUIDE_PAGES) {
            let x = w / 2 + (i * 2 + 1 - i32::from(GUIDE_PAGES)) * 5;
            self.dot(x, h - 11, 6, INK);
            self.dot(
                x,
                h - 11,
                4,
                if i == i32::from(g.selection) {
                    GOLD
                } else {
                    DIM.scale_alpha(117)
                },
            );
        }
    }
}
