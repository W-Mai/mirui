//! Axis-aligned SDF sampling for byte atlases. Keep the same Q8 rounding as
//! the general sampler at each product, including negative gradients.

use core::ops::Range;

use super::label::GlyphTarget;
use crate::{
    render::font::{scalar::ScalarField, sdf::SignedDistanceField},
    types::{Fixed, Point},
};

pub(super) struct ByteSdf<'a> {
    field: ScalarField<'a>,
    step: i32,
    spread: i32,
}

impl<'a> ByteSdf<'a> {
    pub(super) fn new(field: &SignedDistanceField<'a>, step: Fixed) -> Option<Self> {
        let (field, spread) = field.byte_plane()?;
        let step = step.to_bits();
        // |gradient| <= 257 in Q8, so both scaled gradients and their
        // squares fit in i32. Bound the incremental coordinates as well.
        if !(1..=8).contains(&spread)
            || !(2..=512).contains(&step)
            || field.width().max(field.height()) > u32::from(u16::MAX)
        {
            return None;
        }
        Some(Self {
            field,
            step,
            spread,
        })
    }

    pub(super) fn draw(
        &self,
        target: &mut GlyphTarget<'_>,
        first: Point,
        xs: Range<i32>,
        ys: Range<i32>,
        opacity: u8,
    ) {
        let right = self.field.width() as i32 - 1;
        let bottom = self.field.height() as i32 - 1;
        let mut sy = first.y.to_bits();
        for y in ys {
            let v = sy.clamp(0, bottom << 8);
            sy += self.step;
            let top = self.field.byte_row((v >> 8) as u32);
            let lower = self.field.byte_row(((v >> 8) + 1).min(bottom) as u32);
            let mut sx = first.x.to_bits();
            for x in xs.clone() {
                let u = sx.clamp(0, right << 8);
                sx += self.step;
                let left = (u >> 8) as usize;
                let next = (left + 1).min(right as usize);
                let samples = [top[left], top[next], lower[left], lower[next]];
                let value = self.coverage(samples, u & 255, v & 255);
                target.blend(x, y, ((value * i32::from(opacity)) >> 8) as u8);
            }
        }
    }

    #[inline]
    fn coverage(&self, samples: [u8; 4], fx: i32, fy: i32) -> i32 {
        // floor(v * 256 / 255) differs from v only at the upper endpoint.
        let [a, b, c, d] = samples.map(|v| i32::from(v) + i32::from(v == 255));
        let lerp = |a: i32, b: i32, t: i32| ((a * (256 - t)) >> 8) + ((b * t) >> 8);
        let sample = lerp(lerp(a, b, fx), lerp(c, d, fx), fy);
        let distance = (2 * sample - 256) * self.spread;
        if distance == 0 {
            return 128;
        }
        let scale = self.spread * 2 * self.step;
        let dx = (lerp(b - a, d - c, fy) * scale) >> 8;
        let dy = (lerp(c - a, d - b, fx) * scale) >> 8;
        // Half the Q8 gradient length is floor(sqrt(sum * 256 / 4)).
        // Only pixels strictly inside this ramp need a square root.
        let edge_squared = (((dx * dx) >> 8) + ((dy * dy) >> 8)) << 6;
        let outside = distance.abs() + 1;
        if outside * outside > edge_squared {
            return if distance < 0 { 0 } else { 256 };
        }
        let edge = (edge_squared as u32).isqrt() as i32;
        ((distance + edge) << 7) / edge
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sw/label_sdf.rs"]
mod tests;
