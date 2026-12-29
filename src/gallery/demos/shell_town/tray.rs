use super::art::*;
use super::layout::Layout;
use crate::gallery::play::shell_town::{Market, PEARL, Phase, Town};
use crate::prelude::Color;

// Cover both ends of a gesture, including the last falling piece above
// each column. Motion unions this with the previous pose so a released
// cursor, fading spark or completed chain leaves no stray pixels.
pub(super) fn moving_tiles(
    g: &Town,
    l: Layout,
    b: &Market,
    mut mark: impl FnMut(i32, i32, i32, i32),
) {
    let grid = l.grid(5);
    let (x, y, s) = (grid.x, grid.y, grid.step);
    let side = grid.side();
    if y - l.top >= 65 {
        mark(0, l.top, l.w, y - l.top);
        mark(0, y + side, l.w, l.h - y - side);
    }
    let mut tiles = match b.phase {
        Phase::Burst => {
            mark(x - 1, y - 5, side + 2, 5);
            if b.chain > 1 && x >= 17 {
                mark(x - 16, y, 20, side);
            }
            b.clear
        }
        Phase::Drop => {
            for u in 0..5 {
                let mut bottom = 0;
                for v in 0..5 {
                    if b.offsets[v * 5 + u] > 0 {
                        bottom = v as i32 + 1;
                    }
                }
                if bottom > 0 {
                    mark(x + u as i32 * s - 1, y - 1, s + 2, bottom * s + 6);
                }
            }
            0
        }
        Phase::Deal => {
            mark(x - 2, y - 2, side + 4, side + 4);
            return;
        }
        Phase::Waiting if g.pier.hinting() && b.picked.is_none() => {
            (1 << b.suggestion[0]) | (1 << b.suggestion[1])
        }
        _ => 0,
    };
    if matches!(b.phase, Phase::Swap | Phase::Bounce | Phase::Burst) {
        tiles |= (1 << b.pair[0]) | (1 << b.pair[1]);
    }
    if let Some(i) = b.picked {
        tiles |= 1 << i;
    }
    if g.pier.keys {
        tiles |= 1 << g.pier.cursor;
    }
    while tiles != 0 {
        let (u, v) = grid.center(tiles.trailing_zeros() as u8);
        let r = s / 2 + (s / 8).max(5);
        mark(u - r, v - r, r * 2 + 1, r * 2 + 1);
        tiles &= tiles - 1;
    }
}

impl Frame<'_, '_, '_> {
    pub(super) fn market(&mut self, g: &Town, l: Layout, b: &Market) {
        self.sea(4);
        let grid = l.grid(5);
        self.sideline(g, grid, l);
        let edge = grid.step;
        let side = grid.side();
        let half = edge / 2;
        let (x, y) = (grid.x, grid.y);
        if !self
            .p
            .visible(self.bounds(x - 16, y - 8, side + 24, side + 16))
        {
            return;
        }
        self.fill(x - 6, y - 5, side + 12, side + 12, INK);
        self.fill(x - 4, y - 3, side + 8, side + 6, Color::rgb(179, 107, 62));
        self.fill(x - 3, y - 2, side + 6, side + 4, Color::rgb(255, 202, 122));
        self.fill(x - 2, y - 1, side + 4, side + 2, INK);
        self.fill(x, y - 4, side, 3, INK);
        let mark = side * i32::from(b.score.min(b.goal)) / i32::from(b.goal);
        if mark > 0 {
            self.fill(x, y - 4, mark, 3, if mark >= side { GOLD } else { CYAN });
        }
        for i in 0..25u8 {
            let (u, v) = grid.center(i);
            let selected = b.picked == Some(i);
            let hint = g.pier.hinting()
                && b.phase == Phase::Waiting
                && b.picked.is_none()
                && b.suggestion.contains(&i);
            let hot = b.phase == Phase::Burst && (b.clear >> i) & 1 == 1;
            let (ink, rim) = if selected {
                (Color::rgb(30, 130, 157), WHITE)
            } else if hot {
                (Color::rgb(30, 111, 166), CYAN)
            } else if hint {
                (Color::rgb(33, 82, 126), GOLD)
            } else if i % 2 == 0 {
                (Color::rgb(16, 39, 91), Color::rgb(39, 76, 133))
            } else {
                (Color::rgb(17, 48, 105), Color::rgb(45, 84, 144))
            };
            self.socket(u, v, edge - 1, ink, rim);
        }

        let length = i32::from(b.duration());
        let left = i32::from(b.ticks);
        let elapsed = length - left;
        for i in 0..25u8 {
            let n = i as usize;
            let (mut u, mut v) = grid.center(i);
            let selected = b.picked == Some(i);
            let mut size = edge * 4 / 5;
            let mut alpha = 255;
            match b.phase {
                Phase::Swap | Phase::Bounce if b.pair.contains(&i) => {
                    let next = if i == b.pair[0] { b.pair[1] } else { b.pair[0] };
                    let (nx, ny) = grid.center(next);
                    let (dx, dy) = (nx - u, ny - v);
                    let t = elapsed * elapsed * (3 * length - 2 * elapsed);
                    let arc = 2 * elapsed * left * half / (length * length);
                    // Offset perpendicular to the swap, even for vertical swipes.
                    u += dx * t / (length * length * length) + dy.signum() * arc;
                    v += dy * t / (length * length * length) - dx.signum() * arc;
                    size -= arc / 2;
                    if b.phase == Phase::Bounce {
                        self.brackets(u, v, edge - 7, RED);
                    }
                }
                Phase::Burst if b.clear & (1 << i) != 0 => {
                    let beam = b.sweep & (1 << i) != 0;
                    let radius = 3 + (edge / 2 - 2) * elapsed / length;
                    let colour = if beam { GOLD } else { CYAN };
                    self.ring(u, v, radius, colour.scale_alpha((left * 19) as u8));
                    for (dx, dy) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
                        self.glint(
                            u + dx * radius * 2 / 3,
                            v + dy * radius * 2 / 3,
                            (left / 4).max(1),
                            colour,
                        );
                    }
                    size = (size + 5) * left / length;
                    alpha = (left * 255 / length) as u8;
                }
                Phase::Drop if b.offsets[n] > 0 => {
                    let fall = i32::from(b.offsets[n]) * edge;
                    let time = (length - 2).min(elapsed);
                    v -= fall - fall * time * time / ((length - 2) * (length - 2));
                    if left <= 2 {
                        v += left;
                    }
                    if v < grid.y + 3 {
                        continue;
                    }
                    if v < grid.y + half {
                        size = size.min((v - grid.y) * 2);
                    }
                }
                Phase::Deal => size = size * elapsed / length,
                Phase::Waiting if selected => {
                    v -= 2 + wobble(self.t, 50, 1);
                    size = edge * 9 / 10;
                }
                Phase::Waiting
                    if g.pier.hinting() && b.picked.is_none() && b.suggestion.contains(&i) =>
                {
                    let a = grid.center(b.suggestion[0]);
                    let z = grid.center(b.suggestion[1]);
                    let wave = if i == b.suggestion[0] { 1 } else { -1 };
                    let shift = (2 + wobble(self.t, 30, 2)) * wave;
                    u += (z.0 - a.0).signum() * shift;
                    v += (z.1 - a.1).signum() * shift;
                }
                _ => {}
            }
            if size >= 3 && self.p.visible(self.center(u, v, size + 8, size + 8)) {
                self.shade(u, v + size / 3, size * 7 / 8, (size / 4).max(2), 123);
                self.item(b.tiles[n], u, v, size, alpha);
                if b.tiles[n] == PEARL {
                    self.glint(u + size / 4, v - size / 4, 3, WHITE);
                }
            }
        }
        for i in [b.picked, (g.pier.keys).then_some(g.pier.cursor)]
            .into_iter()
            .flatten()
        {
            let (u, v) = grid.center(i);
            self.brackets(
                u,
                v,
                edge - 5,
                if b.picked == Some(i) { GOLD } else { WHITE },
            );
        }
        if b.chain > 1 && grid.x >= 17 && b.phase == Phase::Burst {
            for s in 0..b.chain.min(5) {
                self.item(0, grid.x - 6, grid.y + half + edge * i32::from(s), 16, 255);
            }
        }
    }
}
