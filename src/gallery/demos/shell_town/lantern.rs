//! Draw the solver's path directly. Its cardinal legs only need narrow
//! rectangular fills, even on a framebuffer without vector support.
use super::art::*;
use super::layout::{Grid, Layout};
use crate::gallery::play::shell_town::{Beacon, Town};
use crate::prelude::Color;

impl Frame<'_, '_, '_> {
    fn light_leg(&mut self, a: (i32, i32), b: (i32, i32), colour: Color) {
        let x = a.0.min(b.0);
        let y = a.1.min(b.1);
        let dx = (a.0 - b.0).abs() + 1;
        let dy = (a.1 - b.1).abs() + 1;
        let r = (self.w.min(self.h) / 210).clamp(1, 3);
        let area = self.bounds(x - 6 * r, y - 6 * r, dx + 12 * r, dy + 12 * r);
        if !self.p.visible(area) {
            return;
        }
        for (n, ink) in [
            (5, colour.scale_alpha(26)),
            (3, colour.scale_alpha(60)),
            (1, colour),
            (0, WHITE),
        ] {
            let k = r * n;
            self.fill(x - k, y - k, dx + 2 * k, dy + 2 * k, ink);
        }
    }

    fn mirror(&mut self, g: &Town, b: &Beacon, grid: Grid, i: u8) {
        let (x, y) = grid.center(i);
        let s = grid.step;
        if !self.p.visible(self.center(x, y, s + 6, s + 6)) {
            return;
        }
        let bit = 1 << i;
        let lit = b.beam.lit & bit != 0;
        let slope = if b.faces & bit != 0 { 1 } else { -1 };
        let normal = if b.spinning == Some(i) {
            4 - i32::from(b.ticks)
        } else {
            4
        };
        let r = (s * 26 / 100).min(32);
        let width = (s / 19).max(2);
        for j in -r..=r {
            let v = y + (j * slope * normal) / 4;
            self.fill(x + j, v - width - 3, 1, width * 2 + 7, INK);
            self.fill(
                x + j,
                v - width - 1,
                1,
                width * 2 + 4,
                Color::rgb(49, 126, 180),
            );
            self.fill(
                x + j,
                v - width - 1,
                1,
                width + 2,
                if lit { WHITE } else { CYAN },
            );
        }
        for j in [-r, r] {
            let v = y + (j * slope * normal) / 4;
            self.dot(x + j, v, width * 4 + 1, INK);
            self.dot(x + j, v, width * 3, GOLD);
            self.dot(x + j - 1, v - 1, width, WHITE);
        }
        if g.pier.hinting() && i == b.suggested && !b.solved {
            self.brackets(x, y, s - 6, GOLD);
        }
    }

    pub(super) fn beacons(&mut self, g: &Town, l: Layout, b: &Beacon) {
        self.sea(2);
        self.sparkle(true);
        let grid = l.grid(4);
        self.sideline(g, grid, l);
        let s = grid.step;
        let end = grid.x + grid.side();
        let (start_y, goal_y) = (grid.center(b.start * 4).1, grid.center(b.end * 4).1);
        let pad = grid.x.min(s - 2);
        let src = (grid.x - pad / 2, start_y);
        let dst = (end + pad / 2, goal_y);
        let colour = if b.solved { CYAN } else { GOLD };
        for i in 0..16 {
            let (x, y) = grid.center(i);
            let glass = b.glass & (1 << i) != 0;
            let active = b.beam.lit & (1 << i) != 0;
            if glass {
                self.socket(
                    x,
                    y,
                    s - 5,
                    if active {
                        Color::rgba(35, 86, 131, 216)
                    } else {
                        Color::rgba(10, 38, 89, 190)
                    },
                    Color::rgba(86, 165, 224, 176),
                );
            } else {
                self.dot(x, y, 4, Color::rgba(125, 207, 252, 125));
            }
        }
        let mut last = src;
        for &index in &b.beam.path[..usize::from(b.beam.len)] {
            let point = grid.center(index);
            self.light_leg(last, point, colour);
            last = point;
        }
        let ex = if let Some(y) = b.beam.shore {
            (dst.0, grid.center(y * 4).1)
        } else {
            let cell = b.beam.path[usize::from(b.beam.len) - 1];
            let prev = if b.beam.len > 1 {
                grid.center(b.beam.path[usize::from(b.beam.len) - 2])
            } else {
                src
            };
            let (mut dx, mut dy) = ((last.0 - prev.0).signum(), (last.1 - prev.1).signum());
            if b.glass & (1 << cell) != 0 {
                let sign = if b.faces & (1 << cell) != 0 { 1 } else { -1 };
                (dx, dy) = (sign * dy, sign * dx);
            }
            (last.0 + dx * (s / 2 - 5), last.1 + dy * (s / 2 - 5))
        };
        self.light_leg(last, ex, colour);
        if !b.solved {
            self.glint(ex.0, ex.1, 4 + wobble(self.t, 50, 1), GOLD);
        }
        for i in 0..16 {
            let bit = 1 << i;
            let (x, y) = grid.center(i);
            if b.glass & bit != 0 {
                self.mirror(g, b, grid, i);
            }
            if b.lamps & bit != 0 {
                let lit = b.beam.lit & bit != 0;
                let glow = if lit { GOLD } else { Color::rgb(80, 151, 202) };
                let r = s * 3 / 10;
                self.dot(x, y, 2 * r, glow.scale_alpha(if lit { 102 } else { 65 }));
                self.ring(x, y, r, glow);
                self.dot(x, y, s * 40 / 100, INK);
                self.item(if lit { 0 } else { 3 }, x, y, s * 9 / 20, 255);
                if lit {
                    self.glint(x + r / 2, y - r / 2, 3 + wobble(self.t, 64, 1), WHITE);
                }
            }
        }
        let step = u32::from(b.beam.len).max(1);
        let n = (self.t / 4 % step) as usize;
        let (x, y) = grid.center(b.beam.path[n]);
        self.glint(x, y, 4, WHITE);
        self.item(8, src.0, src.1, pad, 255);
        let crossing = if b.solved { 35 - i32::from(b.flash) } else { 0 };
        let boat_y = dst.1 + wobble(self.t, 73, 2) - crossing * pad / 80;
        let boat_x = dst.0 - crossing * pad / 65;
        if b.solved {
            self.ring(
                dst.0,
                dst.1,
                4 + crossing * pad / 42,
                CYAN.scale_alpha(((35 - crossing) * 7) as u8),
            );
        } else if b.beam.lit & b.lamps == b.lamps {
            self.ring(dst.0, dst.1, pad / 2 + wobble(self.t, 52, 2), GOLD);
        }
        self.actor(BOAT, boat_x, boat_y, pad);
        self.foam(boat_x, boat_y + pad / 3, (pad / 3).max(7), 136);
        self.glint(
            boat_x,
            boat_y - pad * 2 / 5,
            if b.solved { 8 } else { 4 },
            if b.solved { GOLD } else { CYAN },
        );
        if g.pier.keys {
            let (x, y) = grid.center(g.pier.cursor);
            self.brackets(x, y, s - 8, WHITE);
        }
    }
}
