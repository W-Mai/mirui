//! The land mask comes from the world lattice. A shared rounded pixel
//! boundary on either side of each tile also keeps fractional scales watertight.
use super::art::*;
use crate::gallery::play::shell_town::{Notice, Prize, RIPPLE, SWELL, TILE, Town};
use crate::prelude::Rect;

impl Frame<'_, '_, '_> {
    pub(super) fn shoreline(&mut self, g: &Town, low: usize, flooded: usize) {
        let chart = &g.sea.coast;
        let high = g.sea.high;
        let front = g.sea.front();
        for row in chart.y.div_euclid(TILE)..=(chart.y + self.h - 1).div_euclid(TILE) {
            let y = row * TILE - chart.y;
            for column in chart.x.div_euclid(TILE)..=(chart.x + self.w - 1).div_euclid(TILE) {
                let x = column * TILE - chart.x;
                let area = self.bounds(x, y, TILE, TILE);
                if !self.p.visible(area) {
                    continue;
                }
                let index = i32::from(chart.tile(column, row));
                let mut paint = |col: i32, width: i32, cut: i32| {
                    for (plate, start, height) in [(low, 0, cut), (flooded, cut, TILE - cut)] {
                        if height == 0 {
                            continue;
                        }
                        let src = Rect::new(
                            index % 4 * TILE + col,
                            index / 4 * TILE + start,
                            width,
                            height,
                        );
                        let dst = self.bounds(x + col, y + start, width, height);
                        self.art.water[plate].region(&mut self.p, src, dst);
                    }
                };
                if let Some(line) = front.filter(|&v| v > y - SWELL && v < y + TILE + SWELL) {
                    // Coalesce strips that share a height, especially at the top
                    // and bottom of the row. Unaffected tiles still cost one blit.
                    let cut = |u| (g.sea.crest(x + u, line) - y).clamp(0, TILE);
                    let mut start = 0;
                    let mut previous = cut(0);
                    for u in (RIPPLE..TILE).step_by(RIPPLE as usize) {
                        let next = cut(u);
                        if next != previous {
                            paint(start, u - start, previous);
                            previous = next;
                            start = u;
                        }
                    }
                    paint(start, TILE - start, previous);
                } else {
                    let wet = high && front.is_none_or(|line| y >= line);
                    paint(0, TILE, if wet { 0 } else { TILE });
                }
            }
        }
        self.seabed(g);
        drift(g, |sprite, x, y, side, alpha| {
            if let Some(slot) = sprite {
                if slot >= 14 {
                    self.shade(x - 5, y + 20, side, 7, 59);
                }
                let dst = self.center(x, y, side, side);
                self.art.strand.overlay(&mut self.p, slot, dst, alpha);
            } else {
                self.glint(x, y, side, if high { CYAN } else { WHITE });
            }
        });
        if let Some(line) = front {
            self.breaker(&g.sea, line);
        }
    }

    fn seabed(&mut self, g: &Town) {
        let chart = &g.sea.coast;
        for j in (chart.y - 15).div_euclid(TILE)..=(chart.y + self.h + 15).div_euclid(TILE) {
            for i in (chart.x - 15).div_euclid(TILE)..=(chart.x + self.w + 15).div_euclid(TILE) {
                let r = chart.variant(i, j);
                if r % 5 >= 3 {
                    continue;
                }
                let x = i * TILE - chart.x + 4 + (r >> 18) as i32 % 24;
                let y = j * TILE - chart.y + 4 + (r >> 10) as i32 % 24;
                let high = g.sea.flooded(x, y);
                let level = chart.height(x, y);
                let dry = !high && level > 0;
                if !high && level.abs() < 136 {
                    continue;
                }
                // Reserve rock silhouettes for solid, interactive relief.
                let id = if dry {
                    ((r >> 5) % 3) as u8
                } else {
                    6 + ((r >> 5) & 1) as u8
                };
                let s = if dry { 10 } else { 16 } + ((r >> 8) % 9) as i32;
                let area = self.center(x, y, s, s);
                let a = if high {
                    85
                } else if dry {
                    206
                } else {
                    140
                };
                self.art.strand.overlay(&mut self.p, id, area, a);
            }
        }
    }
}

// A tide pool is large enough for a whole school. Derive its motion from
// the same lattice and clock during clipping and drawing, with no actor slots.
pub(super) fn drift(g: &Town, mut draw: impl FnMut(Option<u8>, i32, i32, i32, u8)) {
    if g.home.reduce_motion {
        return;
    }
    let chart = &g.sea.coast;
    let s = g.sea.size;
    let t = g.frame_time();
    let high = g.sea.high;
    for row in (chart.y - 32).div_euclid(TILE)..=(chart.y + s.height + 32).div_euclid(TILE) {
        for col in (chart.x - 32).div_euclid(TILE)..=(chart.x + s.width + 32).div_euclid(TILE) {
            let seed = chart.variant(col, row);
            let clock = t.wrapping_add(seed >> 5);
            let x = col * TILE - chart.x;
            let y = row * TILE - chart.y;
            let high = g.sea.flooded(x, y);
            let flash = (clock % 143) as i32;
            let phase = (clock % 202) as i32;
            if flash >= 23 && (high || phase >= 91) {
                continue;
            }
            // The corner is guaranteed to have water on all four sides.
            let mask = chart.tile(col, row);
            if mask & 1 == 0 || high {
                if flash < 23 {
                    let radius = 1 + (11 - (flash - 11).abs()) / 4;
                    draw(None, x + (seed % 30) as i32 - 15, y - 6, radius, 255);
                }
                if !high && phase < 91 && (seed >> 11) % 3 == 0 {
                    let fish = 8 + ((seed >> 23) & 3) as u8;
                    let fade = phase.min(90 - phase).min(18) * 9;
                    let x = x - 21 + phase / 2;
                    let y = y - 7 + wobble(clock, 70, 3);
                    let length = if fish == 11 { 19 } else { 14 };
                    if chart.height(x, y) < -134 {
                        draw(Some(fish), x, y, length, fade as u8);
                    }
                }
            }
            // Whitecaps travel a few pixels along the edge of the wet sand.
            if !high && phase < 68 && (mask == 1 || mask == 14) {
                let rise = phase / 12;
                let alpha = (phase.min(67 - phase) * 5) as u8;
                let (x, y) = (x + 22 + rise, y + 21 + rise);
                if chart.height(x, y) < 16 {
                    draw(Some(13), x, y, 26, alpha);
                }
            }
        }
    }
    if high {
        return;
    }
    // The flock flies over the islands. Its higher plane crosses the field
    // slightly faster when the camera changes direction.
    let dx = chart.x * 9 / 8;
    let dy = chart.y * 9 / 8 + (t % 640) as i32;
    for j in (dy - 48).div_euclid(640)..=(dy + s.height + 48).div_euclid(640) {
        for i in (dx - 48).div_euclid(480)..=(dx + s.width + 48).div_euclid(480) {
            let seed = chart.variant(i, 121);
            let x = i * 480 - dx + 60 + (seed % 340) as i32;
            let y = j * 640 - dy + 105 + (seed % 360) as i32;
            for (ox, oy, size) in [(0, 0, 26), (-21, 15, 18)] {
                let clock = t.wrapping_add(oy as u32);
                let id = if clock % 37 < 9 { 15 } else { 14 };
                draw(Some(id), x + ox + wobble(clock, 320, 25), y + oy, size, 240);
            }
        }
    }
}

// Project the nearest rescue onto the inner edge of the playable area.
// A thumb covering that point moves the beacon along the same edge.
pub(super) fn distress(g: &Town) -> Option<(i32, i32, i32, i32)> {
    let sea = &g.sea;
    if !g.awake
        || sea.high
        || g.home.built == 0
        || matches!(g.notice, Notice::Safe | Notice::Rescue | Notice::Vitality)
    {
        return None;
    }
    let (w, h) = (sea.size.width, sea.size.height);
    let (cx, cy) = xy(sea.player.pos);
    let boats = sea
        .loot
        .iter()
        .flatten()
        .filter(|p| p.kind == Prize::Sailor)
        .map(|p| p.pos);
    let near = sea
        .coast
        .reefs(-132, -132, w + 132, h + 132)
        .filter_map(|r| r.cache)
        .filter_map(|(prize, p)| (prize == Prize::Sailor).then_some(p));
    let (x, y) = boats
        .chain(near)
        .map(xy)
        .filter(|&(x, y)| (-128..=w + 128).contains(&x) && (-128..=h + 128).contains(&y))
        .min_by_key(|(x, y)| (x - cx).pow(2) + (y - cy).pow(2))?;
    if (8..=w - 8).contains(&x) && (41..=h - 41).contains(&y) {
        return None;
    }
    let (dx, dy) = (x - cx, y - cy);
    let scale = |d: i32, edge: i32| edge.max(1) * 1024 / d.abs().max(1);
    let sx = scale(dx, if dx < 0 { cx - 18 } else { w - 18 - cx });
    let sy = scale(dy, if dy < 0 { cy - 47 } else { h - 64 - cy });
    let k = sx.min(sy);
    let mut px = (cx + dx * k / 1024).clamp(18, w - 18);
    let mut py = (cy + dy * k / 1024).clamp(47, h - 64);
    let (ax, ay) = if sx < sy {
        (dx.signum(), 0)
    } else {
        (0, dy.signum())
    };
    if let Some((pad, _)) = g.pad() {
        let (u, v) = xy(pad);
        if (u - px).abs() < 48 && (v - py).abs() < 48 {
            let avoid = |at, thumb, low, high| {
                if thumb + 48 > high || (at < thumb && thumb - 48 >= low) {
                    thumb - 48
                } else {
                    thumb + 48
                }
            };
            if sx < sy {
                py = avoid(py, v, 47, h - 64)
            } else {
                px = avoid(px, u, 18, w - 18)
            }
        }
    }
    Some((px, py, ax, ay))
}
