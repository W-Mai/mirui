//! The same artwork identifies the pier attraction, its board and the item
//! packed for a crossing. The shelf and album use the actual fish records.
use super::art::*;
use super::layout::Layout;
use crate::gallery::play::shell_town::{Board, Game, Town};
use crate::prelude::{Color, Fixed, Rect};

impl Frame<'_, '_, '_> {
    pub(super) fn item(&mut self, id: u8, x: i32, y: i32, s: i32, alpha: u8) {
        let r = self.center(x, y, s, s);
        self.art.pier.overlay(&mut self.p, id, r, alpha);
    }

    pub(super) fn socket(&mut self, x: i32, y: i32, s: i32, ink: Color, rim: Color) {
        let r = self.center(x, y, s, s);
        if self.p.visible(r) {
            let radius = Fixed::from_int((s / 8).max(3));
            self.p.fill(r, ink, radius);
            self.p.border(r, rim, Fixed::ONE, radius);
        }
    }

    pub(super) fn brackets(&mut self, x: i32, y: i32, s: i32, ink: Color) {
        let r = s / 2;
        let length = (s / 4).clamp(6, 18);
        for dx in [-1, 1] {
            for dy in [-1, 1] {
                let (a, b) = (x + dx * r, y + dy * r);
                let (u, v) = (
                    a - if dx == 1 { length - 1 } else { 0 },
                    b - if dy == 1 { length - 1 } else { 0 },
                );
                self.fill(u - 1, b - 2, length + 2, 5, INK);
                self.fill(a - 2, v - 1, 5, length + 2, INK);
                self.fill(u, b - 1, length, 3, ink);
                self.fill(a - 1, v, 3, length, ink);
            }
        }
    }

    pub(super) fn play(&mut self, g: &Town, l: Layout) {
        match &g.pier.board {
            Board::Shells(b) => self.market(g, l, b),
            Board::Rod(f) => self.fishery(g, l, f),
            Board::Lights(b) => self.beacons(g, l, b),
            Board::Closed => self.fill(0, 0, self.w, self.h, INK),
        }
    }

    pub(super) fn pier_view(&mut self, g: &Town, l: Layout) {
        let (x, y, w, h) = l.preview(g.page);
        self.fill(0, 0, self.w, self.h, INK);
        let s = w.min(h);
        let (cx, cy) = (x + w / 2, y + h / 2);
        let glass = g.pier.chosen;
        let index = glass as usize;
        let plate = [4, 3, 2][index];
        let span = w.max(h);
        let u = Fixed::from_ratio(256 * w, span);
        let v = Fixed::from_ratio(256 * h, span);
        let origin = Fixed::from_int(128);
        let dest = self.bounds(x, y, w, h);
        self.art.water[plate].region(
            &mut self.p,
            Rect::new(origin - u / 2, origin - v / 2, u, v),
            dest,
        );
        let scale = (s * 79 / 100).clamp(38, 98).min(w * 2 / 5);
        let bob = wobble(self.t, 94, 2);
        let ring = (w / 4).min(129);
        let tall = h >= 156;
        let cy = if tall && glass == Game::Market {
            y + h * 61 / 100
        } else {
            cy
        };
        let left = cx - ring;
        let right = cx + ring;
        self.shade(cx, cy + scale * 7 / 20, scale, scale / 5, 145);
        if tall && glass != Game::Market {
            self.coast(
                if glass == Game::Fishing { 0 } else { 7 },
                cx + ring / 2,
                cy - h / 3,
                s.min(268) / 3,
            );
            self.school(cx, cy + h / 4, 1);
            self.coast(6, cx - ring / 2, cy + h / 3, s.min(258) / 4);
        }
        match glass {
            Game::Market => {
                if tall {
                    self.crab(g, left, cy, scale * 3 / 4);
                    let len = (scale / 3).min(30);
                    for (i, id) in [4, 3, 1].into_iter().enumerate() {
                        let v =
                            cy - len * 3 / 4 + wobble(self.t.wrapping_add(13 * i as u32), 104, 3);
                        let x = right - len / 2 + (i as i32 % 2) * len;
                        self.item(id, x, v + i as i32 * len / 3, len, 255);
                    }
                }
                let cy = if tall { cy + scale * 2 / 5 } else { cy };
                for (i, dx) in [(0, -1), (2, 1)] {
                    let pos = cx + ring * dx;
                    self.item(i, pos, cy + bob * dx, scale / 2, 255);
                    self.glint(pos + scale / 6, cy - scale / 7, 2 + bob * dx, WHITE);
                }
            }
            Game::Fishing => {
                let fish = 9 + (self.t / 130 % 9) as u8;
                self.school(left, cy, 1);
                self.item(fish, right, cy + bob * 2, scale * 3 / 5, 255);
                self.foam(right, cy + scale / 5, scale / 4, 160);
            }
            Game::Beacon => {
                let drift = if tall { scale / 3 } else { 0 };
                self.actor(BOAT, left, cy + bob + drift, scale / 2);
                self.foam(left, cy + scale / 5 + drift, scale / 5, 155);
                let v = cy - scale / 5 + bob;
                self.fill(cx, v - 3, ring, 7, GOLD.scale_alpha(57));
                self.fill(cx, v, ring, 2, GOLD);
                self.glint(right, v, 6 + bob, WHITE);
            }
        }
        self.item(
            6 + index as u8,
            cx,
            cy + bob - 3,
            scale + i32::from(g.changed) / 2,
            255,
        );
        if tall && h >= 300 {
            let x = cx + wobble(self.t, 394, w / 3);
            let gull = self.center(x, y + h / 7, 38, 30);
            self.art.strand.overlay(
                &mut self.p,
                if self.t % 42 < 21 { 14 } else { 15 },
                gull,
                244,
            );
        }
    }

    /// Extra portrait space gives the player a view of the pier beyond
    /// the board. The board itself never changes its logical dimensions.
    pub(super) fn sideline(&mut self, g: &Town, grid: super::layout::Grid, l: Layout) {
        let head = grid.y - l.top;
        if head < 65 {
            return;
        }
        let (w, h) = (l.w, l.h);
        let side = head.min(w / 3).clamp(40, 100);
        let top = l.top + head / 2;
        let base = h - head / 2;
        let dy = wobble(self.t, 116, 2);
        if g.pier.chosen == Game::Market {
            self.item(6, w / 2, top + head / 8, side * 3 / 4, 255);
            self.crab(g, w / 3, base + side / 4, side * 4 / 5);
            for (offset, id) in [(0, 5), (1, 2), (2, 4)] {
                let s = side / 2;
                self.item(id, w / 2 + s * offset, base + dy * offset, s * 4 / 5, 250);
            }
        } else {
            self.coast(4, w / 3, top + dy, side);
            self.school(w * 3 / 5, top, -1);
            self.coast(6, w * 2 / 3, base + dy, side * 4 / 5);
            self.actor(BOAT, w / 3, base + dy, side / 2);
            self.foam(w / 3, base + side / 5, side / 5, 184);
        }
    }

    pub(super) fn album(&mut self, g: &Town, l: Layout) {
        self.sea(2);
        self.sparkle(true);
        let grid = l.grid(3);
        let s = grid.step;
        let top = grid.y - l.top;
        if top > 65 {
            let y = l.top + top / 2;
            self.item(7, l.w / 2, y, (top * 2 / 3).min(82), 255);
            self.school(l.w / 5, y, 1);
            self.school(l.w * 4 / 5, y, -1);
            let r = (top * 4 / 5).min(123);
            self.item(
                9 + g.selection,
                l.w / 2,
                l.h - top / 2 - l.key,
                r,
                if g.ledger.fish[g.selection as usize] > 0 {
                    255
                } else {
                    97
                },
            );
        }
        for i in 0..9u8 {
            let (x, y) = grid.center(i);
            let known = g.ledger.fish[i as usize] != 0;
            let current = i == g.selection;
            let ink = if current {
                Color::rgb(29, 103, 154)
            } else {
                Color::rgba(8, 32, 84, 198)
            };
            self.socket(
                x,
                y,
                s - 4,
                ink,
                if current { CYAN } else { DIM.scale_alpha(94) },
            );
            let dy = if current { wobble(self.t, 82, 2) } else { 0 };
            self.item(9 + i, x, y + dy, s * 4 / 5, if known { 255 } else { 60 });
            if !known {
                self.actor(LOCK, x + s / 4, y + s / 4, s / 3);
            } else {
                if g.ledger.buddy.is_some_and(|fish| fish as u8 == i) {
                    self.item(3, x - s * 3 / 10, y - s * 3 / 10, s / 4, 255);
                }
                if g.ledger.trained & (1 << i) != 0 {
                    self.item(0, x + s * 3 / 10, y - s * 3 / 10, s / 4, 255);
                }
            }
            if current {
                self.brackets(x, y, s - 6, GOLD);
            }
        }
    }
}
