//! Sample the same four corner heights and fine contour as the shore atlas.
//! Height is in 1/1024 tile units. Only the repeated ripples need ROM.
use super::{Arena, Coast, TILE, Vec2};
use crate::types::Fixed;

const CONTOUR: &[u8; 64 * 64] = include_bytes!("../../demos/assets/shell_town/shore.i8");
const SURF: i32 = 453;
pub(crate) const DEEP: i32 = 16;
pub(crate) const RISE: u16 = 64;
pub(crate) const SWELL: i32 = 32;
pub(crate) const RIPPLE: i32 = 4;

// Sample at texel centres. Mix the linear slope with a smoothstep by 69%.
const WEIGHT: [i32; TILE as usize] = {
    let mut data = [0; TILE as usize];
    let mut i = 0;
    while i < data.len() {
        let x = i as i32 * 16 + 8;
        let curve = (x * x * (3072 - 2 * x) + (1 << 19)) >> 20;
        data[i] = (31 * x + 69 * curve + 50) / 100;
        i += 1;
    }
    data
};

impl Coast {
    pub(crate) fn height(&self, x: i32, y: i32) -> i32 {
        let (x, y) = (x + self.x, y + self.y);
        let tile = self.tile(x.div_euclid(TILE), y.div_euclid(TILE));
        let u = x.rem_euclid(TILE) as usize;
        let v = y.rem_euclid(TILE) as usize;
        let dx = WEIGHT[u];
        let dy = WEIGHT[v];
        let row = |mask: u8| i32::from(mask & 1) * (1024 - dx) + i32::from(mask >> 1 & 1) * dx;
        let level = (row(tile) * (1024 - dy) + row(tile >> 2) * dy + 512) >> 10;
        level - SURF + i32::from(CONTOUR[v * TILE as usize + u] as i8)
    }

    pub(super) fn beach(&self, p: Vec2) -> i32 {
        self.height(p.x.round().to_int(), p.y.round().to_int())
    }

    pub(super) fn lagoon(&self, p: Vec2) -> bool {
        self.beach(p) < -124
    }
}

impl Arena {
    /// The incoming wave covers the near shore first. A point sits in the
    /// wash for several steps before it reaches the depth of high water.
    pub(crate) fn front(&self) -> Option<i32> {
        (self.high && self.elapsed < RISE && self.boss.locks == 0).then(|| {
            self.size.height + SWELL
                - (self.size.height + 2 * SWELL) * i32::from(self.elapsed) / i32::from(RISE)
        })
    }

    // Each small strip has the same crest in the shore blit, the foam and
    // the contact model. Wave phase stays attached to the world. Water
    // runs up deep channels ahead of the sand and wraps around raised banks.
    pub(crate) fn crest(&self, x: i32, front: i32) -> i32 {
        let world = (self.coast.x + x).div_euclid(RIPPLE) * RIPPLE + RIPPLE / 2;
        let time = i32::from(self.elapsed);
        let wave = |offset: i32, period: i32, height: i32| {
            let angle = Fixed::from_int((world + offset).rem_euclid(period) * 360 / period);
            (Fixed::sin_deg(angle) * height).round().to_int()
        };
        let rise = self.coast.height(world - self.coast.x, front) / 88;
        front + wave(time, 205, 12) + wave(-time, 91, 4) + wave(2 * time, 47, 2) + rise.clamp(-8, 8)
    }

    pub(crate) fn flooded(&self, x: i32, y: i32) -> bool {
        self.high && self.front().is_none_or(|front| y >= self.crest(x, front))
    }

    /// Dry sand = 0. The deepest channel = 16. Intermediate values describe
    /// both the depth of the footfall and the bite of the current on the hull.
    pub(crate) fn depth(&self, p: Vec2) -> i32 {
        if self.boss.locks > 0 {
            return DEEP;
        }
        let h = self.coast.beach(p);
        let low = ((38 - h) / 21).clamp(0, DEEP);
        if !self.high {
            return low;
        }
        let high = (DEEP - h.max(0) / 132).max(11);
        if let Some(line) = self.front() {
            let dy = p.y.round().to_int() - line;
            if dy.abs() > SWELL + 12 {
                return if dy < 0 { low } else { high };
            }
            let crest = self.crest(p.x.round().to_int(), line);
            let amount = (p.y.round().to_int() - crest + 12).clamp(0, 24);
            low + ((high - low) * amount + 12) / 24
        } else {
            high
        }
    }
}
