//! Axis-aligned SDF sampling for byte atlases. Keep the same Q8 rounding as
//! the general sampler at each product, including negative gradients.

use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use super::GlyphTarget;
use crate::{
    render::font::{FontSurfaceId, scalar::ScalarField, sdf::SignedDistanceField},
    render::texture::pixels::{ROUND_565, blend_565_pixel, blend_565_pixel_fast_a5},
    types::{Fixed, Point},
};

pub(in crate::render::backends::sw) struct ByteSdf<'a> {
    field: ScalarField<'a>,
    step: i32,
    spread: i32,
    low_bound: u8,
    high_bound: u8,
}

impl<'a> ByteSdf<'a> {
    #[inline]
    pub(super) fn supports(field: &SignedDistanceField<'_>, step: Fixed) -> bool {
        let Some((plane, spread)) = field.byte_plane() else {
            return false;
        };
        let step = step.to_bits();
        (1..=8).contains(&spread)
            && (2..=512).contains(&step)
            && plane.width().max(plane.height()) <= u32::from(u16::MAX)
    }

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
        let (low_bound, high_bound) = Self::compute_fast_bounds(spread, step);
        Some(Self {
            field,
            step,
            spread,
            low_bound,
            high_bound,
        })
    }

    /// Precompute exact conservative `[0..=low_bound]` (guaranteed coverage 0)
    /// and `[high_bound..=255]` (guaranteed coverage 256) thresholds so interior
    /// and empty 2×2 SDF cells bypass bilinear interpolation and gradient math
    /// with 100% bit-exactness.
    fn compute_fast_bounds(spread: i32, step: i32) -> (u8, u8) {
        let scale = spread * 2 * step;

        let outside_guaranteed = |m: i32| -> bool {
            if m == 0 {
                return true;
            }
            let outside = (256 - 2 * m) * spread + 1;
            let dx_max = (((m + 1) * scale) >> 8) + 1;
            let edge_sq_max = (2 * ((dx_max * dx_max) >> 8)) << 6;
            i64::from(outside) * i64::from(outside) > i64::from(edge_sq_max)
        };
        let mut lo = 0i32;
        let mut hi = 127i32;
        while lo < hi {
            let mid = (lo + hi + 1) >> 1;
            if outside_guaranteed(mid) {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let low_bound = lo as u8;

        let inside_guaranteed = |m: i32| -> bool {
            if m >= 255 {
                return true;
            }
            if m < 131 {
                return false;
            }
            let outside = (2 * m - 260) * spread + 1;
            let dx_max = (((257 - m) * scale) >> 8) + 1;
            let edge_sq_max = (2 * ((dx_max * dx_max) >> 8)) << 6;
            i64::from(outside) * i64::from(outside) > i64::from(edge_sq_max)
        };
        let mut lo = 131i32;
        let mut hi = 255i32;
        while lo < hi {
            let mid = (lo + hi) >> 1;
            if inside_guaranteed(mid) {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        let high_bound = lo as u8;

        (low_bound, high_bound)
    }

    pub(super) fn draw(
        &self,
        target: &mut GlyphTarget<'_>,
        first: Point,
        xs: Range<i32>,
        ys: Range<i32>,
        opacity: u8,
    ) {
        if opacity == 0 || xs.is_empty() || ys.is_empty() {
            return;
        }
        if target.opaque_565 {
            self.draw_opaque_565(target, first, xs, ys, opacity);
            return;
        }
        let right = self.field.width() as i32 - 1;
        let bottom = self.field.height() as i32 - 1;
        let low_bound = self.low_bound;
        let high_bound = self.high_bound;
        let mut sy = first.y.to_bits();
        for y in ys {
            let v = sy.clamp(0, bottom << 8);
            sy += self.step;
            let vy = v >> 8;
            let fy = v & 255;
            let top = self.field.byte_row(vy as u32);
            let lower = self.field.byte_row((vy + 1).min(bottom) as u32);
            let mut sx = first.x.to_bits();
            for x in xs.clone() {
                let u = sx.clamp(0, right << 8);
                sx += self.step;
                let left = (u >> 8) as usize;
                let next = (left + 1).min(right as usize);
                let (s0, s1, s2, s3) = (top[left], top[next], lower[left], lower[next]);
                if s0.max(s1).max(s2).max(s3) <= low_bound {
                    continue;
                }
                let alpha = if s0.min(s1).min(s2).min(s3) >= high_bound {
                    opacity
                } else {
                    let value = self.coverage([s0, s1, s2, s3], u & 255, fy);
                    ((value * i32::from(opacity)) >> 8) as u8
                };
                if alpha != 0 {
                    target.blend(x, y, alpha);
                }
            }
        }
    }

    fn draw_opaque_565(
        &self,
        target: &mut GlyphTarget<'_>,
        first: Point,
        xs: Range<i32>,
        ys: Range<i32>,
        opacity: u8,
    ) {
        let right = self.field.width() as i32 - 1;
        let bottom = self.field.height() as i32 - 1;
        let low_bound = self.low_bound;
        let high_bound = self.high_bound;
        let stride = target.pixels.stride();
        let src_le = target.src_le_565;
        let [p0, p1] = target.packed_565;
        let swapped = target.swapped_565;
        let fast_565 = target.fast_565;
        let color = target.color;
        let solid_a5 = (u32::from(opacity) + 4) >> 3;
        let buf = target.pixels.bytes_mut();
        let mut sy = first.y.to_bits();

        for y in ys {
            let v = sy.clamp(0, bottom << 8);
            sy += self.step;
            let vy = v >> 8;
            let fy = v & 255;
            let top = self.field.byte_row(vy as u32);
            let lower = self.field.byte_row((vy + 1).min(bottom) as u32);
            let row_base = y as usize * stride;
            let mut sx = first.x.to_bits();
            for x in xs.clone() {
                let u = sx.clamp(0, right << 8);
                sx += self.step;
                let left = (u >> 8) as usize;
                let next = (left + 1).min(right as usize);
                let (s0, s1, s2, s3) = (top[left], top[next], lower[left], lower[next]);
                if s0.max(s1).max(s2).max(s3) <= low_bound {
                    continue;
                }
                let off = row_base + x as usize * 2;
                if s0.min(s1).min(s2).min(s3) >= high_bound {
                    if opacity == 255 {
                        buf[off] = p0;
                        buf[off + 1] = p1;
                    } else if fast_565 {
                        blend_565_pixel_fast_a5(&mut buf[off..off + 2], src_le, solid_a5, swapped);
                    } else {
                        blend_565_pixel(&mut buf[off..off + 2], color, opacity, swapped);
                    }
                    continue;
                }
                let value = self.coverage([s0, s1, s2, s3], u & 255, fy);
                let alpha = ((value * i32::from(opacity)) >> 8) as u8;
                if alpha == 0 {
                    continue;
                }
                if alpha == 255 {
                    buf[off] = p0;
                    buf[off + 1] = p1;
                } else if fast_565 {
                    let a5 = (u32::from(alpha) + 4) >> 3;
                    blend_565_pixel_fast_a5(&mut buf[off..off + 2], src_le, a5, swapped);
                } else {
                    blend_565_pixel(&mut buf[off..off + 2], color, alpha, swapped);
                }
            }
        }
    }

    /// Rasterize a glyph's unclipped coverage mask into `out` (`width * height` bytes)
    /// and return its tight non-zero ink rectangle `(ink_x0, ink_y0, ink_x1, ink_y1)`.
    /// Encoding: `0` = transparent, `255` = full coverage (`256`), `1..=254` = exact Q8 coverage.
    pub(super) fn rasterize_mask(
        &self,
        first: Point,
        width: usize,
        height: usize,
        out: &mut [u8],
    ) -> (usize, usize, usize, usize) {
        let right = self.field.width() as i32 - 1;
        let bottom = self.field.height() as i32 - 1;
        let low_bound = self.low_bound;
        let high_bound = self.high_bound;
        let mut sy = first.y.to_bits();
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (width, height, 0usize, 0usize);
        for row in 0..height {
            let v = sy.clamp(0, bottom << 8);
            sy += self.step;
            let vy = v >> 8;
            let fy = v & 255;
            let top = self.field.byte_row(vy as u32);
            let lower = self.field.byte_row((vy + 1).min(bottom) as u32);
            let dst_row = &mut out[row * width..(row + 1) * width];
            let mut sx = first.x.to_bits();
            for (col, slot) in dst_row.iter_mut().enumerate() {
                let u = sx.clamp(0, right << 8);
                sx += self.step;
                let left = (u >> 8) as usize;
                let next = (left + 1).min(right as usize);
                let (s0, s1, s2, s3) = (top[left], top[next], lower[left], lower[next]);
                let cov = if s0.max(s1).max(s2).max(s3) <= low_bound {
                    0
                } else if s0.min(s1).min(s2).min(s3) >= high_bound {
                    255
                } else {
                    let value = self.coverage([s0, s1, s2, s3], u & 255, fy);
                    if value >= 256 {
                        255
                    } else if value == 255 {
                        254
                    } else {
                        value as u8
                    }
                };
                *slot = cov;
                if cov != 0 {
                    min_x = min_x.min(col);
                    max_x = max_x.max(col + 1);
                    min_y = min_y.min(row);
                    max_y = max_y.max(row + 1);
                }
            }
        }
        (min_x, min_y, max_x, max_y)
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

/// Cache key for one rasterized axis-aligned SDF glyph mask.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::render::backends::sw) struct SdfGlyphKey {
    surface_id: u64,
    reg_x: u16,
    reg_y: u16,
    reg_w: u16,
    reg_h: u16,
    step_bits: u16,
    spread: u8,
    frac_x: u8,
    frac_y: u8,
}

impl SdfGlyphKey {
    #[inline]
    pub(in crate::render::backends::sw) fn new(
        surface_id: FontSurfaceId,
        region: mirx::image::Region,
        spread: u16,
        step: Fixed,
        origin: Point,
    ) -> Option<Self> {
        let step_bits = u16::try_from(step.to_bits()).ok()?;
        let spread = u8::try_from(spread).ok()?;
        Some(Self {
            surface_id: surface_id.value(),
            reg_x: u16::try_from(region.x()).ok()?,
            reg_y: u16::try_from(region.y()).ok()?,
            reg_w: u16::try_from(region.width()).ok()?,
            reg_h: u16::try_from(region.height()).ok()?,
            step_bits,
            spread,
            frac_x: (origin.x.to_bits() & 0xFF) as u8,
            frac_y: (origin.y.to_bits() & 0xFF) as u8,
        })
    }

    #[inline]
    fn hash(self) -> usize {
        let mut h = self.surface_id ^ 0x9E37_79B9_7F4A_7C15;
        let a = (u64::from(self.reg_x) << 48)
            | (u64::from(self.reg_y) << 32)
            | (u64::from(self.reg_w) << 16)
            | u64::from(self.reg_h);
        let b = (u64::from(self.step_bits) << 24)
            | (u64::from(self.spread) << 16)
            | (u64::from(self.frac_x) << 8)
            | u64::from(self.frac_y);
        h = (h ^ a).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h = (h ^ b).wrapping_mul(0x94D0_49BB_1331_11EB);
        (h ^ (h >> 31)) as usize
    }
}

/// Tight ink-trimmed view into a cached SDF glyph coverage mask.
pub(in crate::render::backends::sw) struct CachedSdfMask<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) ink_x0: i32,
    pub(super) ink_y0: i32,
    pub(super) ink_w: usize,
    pub(super) ink_h: usize,
}

#[derive(Clone, Copy)]
struct SdfCacheSlot {
    key: SdfGlyphKey,
    offset: u32,
    len: u32,
    ink_x0: u16,
    ink_y0: u16,
    ink_w: u16,
    ink_h: u16,
    full_w: u16,
    full_h: u16,
    last_used: u32,
    valid: bool,
}

impl SdfCacheSlot {
    const EMPTY: Self = Self {
        key: SdfGlyphKey {
            surface_id: 0,
            reg_x: 0,
            reg_y: 0,
            reg_w: 0,
            reg_h: 0,
            step_bits: 0,
            spread: 0,
            frac_x: 0,
            frac_y: 0,
        },
        offset: 0,
        len: 0,
        ink_x0: 0,
        ink_y0: 0,
        ink_w: 0,
        ink_h: 0,
        full_w: 0,
        full_h: 0,
        last_used: 0,
        valid: false,
    };
}

const SDF_CACHE_SETS: usize = 64;
const SDF_CACHE_WAYS: usize = 4;
const SDF_CACHE_SLOTS: usize = SDF_CACHE_SETS * SDF_CACHE_WAYS;
const MAX_CACHED_GLYPH_BYTES: usize = 16_384;

/// Fixed-budget ring-arena A8 coverage cache for rasterized `ByteSdf` glyphs.
///
/// Trims each rasterized glyph to its tight non-zero ink bounding box before
/// committing to the flat ring arena (~60% smaller entries and ~2x faster blits).
/// Pre-allocates arena and scratch once at configuration time -> zero per-frame allocs.
pub(in crate::render::backends::sw) struct SdfGlyphCache {
    arena: Vec<u8>,
    scratch: Vec<u8>,
    slots: [SdfCacheSlot; SDF_CACHE_SLOTS],
    cursor: usize,
    tick: u32,
    last_texel: Fixed,
    last_step: Fixed,
}

impl SdfGlyphCache {
    pub(in crate::render::backends::sw) fn new(budget_bytes: usize) -> Self {
        let scratch_cap = budget_bytes.min(MAX_CACHED_GLYPH_BYTES);
        Self {
            arena: vec![0u8; budget_bytes],
            scratch: vec![0u8; scratch_cap],
            slots: [SdfCacheSlot::EMPTY; SDF_CACHE_SLOTS],
            cursor: 0,
            tick: 1,
            last_texel: Fixed::ZERO,
            last_step: Fixed::ZERO,
        }
    }

    #[inline]
    pub(in crate::render::backends::sw) fn step_for(&mut self, texel: Fixed) -> Fixed {
        if self.last_texel == texel {
            return self.last_step;
        }
        let step = Fixed::ONE / texel;
        self.last_texel = texel;
        self.last_step = step;
        step
    }

    pub(in crate::render::backends::sw) fn clear(&mut self) {
        self.cursor = 0;
        self.tick = 1;
        for slot in &mut self.slots {
            slot.valid = false;
        }
    }

    /// Fast-path lookup for a cached, tight ink-cropped `ByteSdf` glyph mask.
    /// Avoids constructing `SignedDistanceField` or validating stride/planes on cache hits.
    #[inline]
    pub(in crate::render::backends::sw) fn get_cached(
        &mut self,
        key: SdfGlyphKey,
        width: usize,
        height: usize,
    ) -> Option<CachedSdfMask<'_>> {
        let set_base = (key.hash() & (SDF_CACHE_SETS - 1)) * SDF_CACHE_WAYS;
        let tick = self.tick.wrapping_add(1).max(1);
        for idx in set_base..set_base + SDF_CACHE_WAYS {
            let slot = &mut self.slots[idx];
            if slot.valid
                && slot.key == key
                && usize::from(slot.full_w) == width
                && usize::from(slot.full_h) == height
            {
                self.tick = tick;
                slot.last_used = tick;
                let start = slot.offset as usize;
                let end = start + slot.len as usize;
                return Some(CachedSdfMask {
                    bytes: &self.arena[start..end],
                    ink_x0: i32::from(slot.ink_x0),
                    ink_y0: i32::from(slot.ink_y0),
                    ink_w: usize::from(slot.ink_w),
                    ink_h: usize::from(slot.ink_h),
                });
            }
        }
        None
    }

    /// Look up or rasterize a cached, tight ink-cropped `ByteSdf` glyph mask.
    /// Returns `None` if the glyph exceeds the cache entry size limit or is unsupported.
    pub(in crate::render::backends::sw) fn get_or_rasterize(
        &mut self,
        key: SdfGlyphKey,
        field: &SignedDistanceField<'_>,
        step: Fixed,
        first_unclipped: Point,
        width: usize,
        height: usize,
    ) -> Option<CachedSdfMask<'_>> {
        let full_need = width.checked_mul(height)?;
        if full_need == 0 || full_need > self.scratch.len() || full_need > self.arena.len() {
            return None;
        }
        let set_base = (key.hash() & (SDF_CACHE_SETS - 1)) * SDF_CACHE_WAYS;
        let tick = self.tick.wrapping_add(1).max(1);
        self.tick = tick;

        let mut victim = set_base;
        let mut oldest = u32::MAX;
        for idx in set_base..set_base + SDF_CACHE_WAYS {
            let slot = &mut self.slots[idx];
            if slot.valid
                && slot.key == key
                && usize::from(slot.full_w) == width
                && usize::from(slot.full_h) == height
            {
                slot.last_used = tick;
                let start = slot.offset as usize;
                let end = start + slot.len as usize;
                return Some(CachedSdfMask {
                    bytes: &self.arena[start..end],
                    ink_x0: i32::from(slot.ink_x0),
                    ink_y0: i32::from(slot.ink_y0),
                    ink_w: usize::from(slot.ink_w),
                    ink_h: usize::from(slot.ink_h),
                });
            }
            if !slot.valid {
                victim = idx;
                oldest = 0;
            } else if oldest > 0 && slot.last_used < oldest {
                oldest = slot.last_used;
                victim = idx;
            }
        }

        let sampler = ByteSdf::new(field, step)?;
        let (min_x, min_y, max_x, max_y) = sampler.rasterize_mask(
            first_unclipped,
            width,
            height,
            &mut self.scratch[..full_need],
        );
        let (ink_x0, ink_y0, ink_w, ink_h) = if min_x < max_x && min_y < max_y {
            (min_x, min_y, max_x - min_x, max_y - min_y)
        } else {
            (0, 0, 0, 0)
        };
        let need = ink_w * ink_h;
        let (start, end) = if need == 0 {
            (0usize, 0usize)
        } else {
            if self.cursor + need > self.arena.len() {
                self.cursor = 0;
            }
            let s = self.cursor;
            let e = s + need;
            self.cursor = e;
            let start_u32 = s as u32;
            let end_u32 = e as u32;
            for slot in &mut self.slots {
                if slot.valid && slot.len > 0 {
                    let s0 = slot.offset;
                    let s1 = s0 + slot.len;
                    if s0 < end_u32 && start_u32 < s1 {
                        slot.valid = false;
                    }
                }
            }
            for r in 0..ink_h {
                let src_off = (ink_y0 + r) * width + ink_x0;
                let dst_off = s + r * ink_w;
                self.arena[dst_off..dst_off + ink_w]
                    .copy_from_slice(&self.scratch[src_off..src_off + ink_w]);
            }
            (s, e)
        };

        self.slots[victim] = SdfCacheSlot {
            key,
            offset: start as u32,
            len: need as u32,
            ink_x0: ink_x0 as u16,
            ink_y0: ink_y0 as u16,
            ink_w: ink_w as u16,
            ink_h: ink_h as u16,
            full_w: width as u16,
            full_h: height as u16,
            last_used: tick,
            valid: true,
        };
        Some(CachedSdfMask {
            bytes: &self.arena[start..end],
            ink_x0: ink_x0 as i32,
            ink_y0: ink_y0 as i32,
            ink_w,
            ink_h,
        })
    }
}

#[inline(always)]
fn blend_565_native_pair_solid(dst4: &mut [u8], sp_a5_r: u32, inv: u32) {
    let w = u32::from_le_bytes([dst4[0], dst4[1], dst4[2], dst4[3]]);
    let d0 = w & 0xFFFF;
    let d1 = w >> 16;
    let dp0 = (d0 | (d0 << 16)) & 0x07E0_F81F;
    let dp1 = (d1 | (d1 << 16)) & 0x07E0_F81F;
    let o0 = ((sp_a5_r + dp0 * inv) >> 5) & 0x07E0_F81F;
    let o1 = ((sp_a5_r + dp1 * inv) >> 5) & 0x07E0_F81F;
    let p0 = (o0 | (o0 >> 16)) & 0xFFFF;
    let p1 = (o1 | (o1 >> 16)) & 0xFFFF;
    dst4.copy_from_slice(&(p0 | (p1 << 16)).to_le_bytes());
}

#[inline(always)]
fn blend_565_pixel_fast_sp<const SWAPPED: bool>(
    pixel: &mut [u8],
    sp: u32,
    packed: [u8; 2],
    a5: u32,
) {
    if a5 == 0 {
        return;
    }
    if a5 >= 32 {
        pixel[0] = packed[0];
        pixel[1] = packed[1];
        return;
    }
    let inv = 32 - a5;
    let raw = if SWAPPED {
        u16::from_be_bytes([pixel[0], pixel[1]])
    } else {
        u16::from_le_bytes([pixel[0], pixel[1]])
    };
    let d = u32::from(raw);
    let dp = (d | (d << 16)) & 0x07E0_F81F;
    let out = ((sp * a5 + dp * inv + ROUND_565) >> 5) & 0x07E0_F81F;
    let out16 = (out | (out >> 16)) as u16;
    let bytes = if SWAPPED {
        out16.to_be_bytes()
    } else {
        out16.to_le_bytes()
    };
    pixel[0] = bytes[0];
    pixel[1] = bytes[1];
}

#[allow(clippy::too_many_arguments)]
fn blit_cached_565_fast<const SWAPPED: bool, const OPAQUE: bool>(
    mask: &[u8],
    ink_w: usize,
    col_start: usize,
    col_end: usize,
    row_start: usize,
    row_end: usize,
    dst_x0: usize,
    dst_y0: i32,
    buf: &mut [u8],
    stride: usize,
    src_le: u16,
    packed: [u8; 2],
    opacity: u8,
) {
    let [p0, p1] = packed;
    let quad = [p0, p1, p0, p1];
    let solid_a5 = (u32::from(opacity) + 4) >> 3;
    let inv_solid = 32 - solid_a5;
    let s32 = u32::from(src_le);
    let sp = (s32 | (s32 << 16)) & 0x07E0_F81F;
    let sp_solid_r = sp * solid_a5 + ROUND_565;
    let len = col_end - col_start;
    let dst_row_bytes = len * 2;

    for r in row_start..row_end {
        let py = (dst_y0 + (r - row_start) as i32) as usize;
        let dst_row_base = py * stride + dst_x0 * 2;
        let dst_row = &mut buf[dst_row_base..dst_row_base + dst_row_bytes];
        let src_row = &mask[r * ink_w + col_start..r * ink_w + col_end];
        let mut i = 0usize;

        // 4-pixel word fast loop: skips 4 transparent pixels in 1 check and blasts
        // 4 solid interior pixels in 2 u32 stores (opaque) or 2 u32 SWAR pairs (faded).
        while i + 4 <= len {
            let word =
                u32::from_ne_bytes([src_row[i], src_row[i + 1], src_row[i + 2], src_row[i + 3]]);
            if word == 0 {
                i += 4;
                continue;
            }
            let off = i * 2;
            if word == u32::MAX {
                if OPAQUE {
                    dst_row[off..off + 4].copy_from_slice(&quad);
                    dst_row[off + 4..off + 8].copy_from_slice(&quad);
                } else if !SWAPPED && solid_a5 > 0 {
                    if solid_a5 >= 32 {
                        dst_row[off..off + 4].copy_from_slice(&quad);
                        dst_row[off + 4..off + 8].copy_from_slice(&quad);
                    } else {
                        blend_565_native_pair_solid(
                            &mut dst_row[off..off + 4],
                            sp_solid_r,
                            inv_solid,
                        );
                        blend_565_native_pair_solid(
                            &mut dst_row[off + 4..off + 8],
                            sp_solid_r,
                            inv_solid,
                        );
                    }
                } else {
                    for k in 0..4 {
                        blend_565_pixel_fast_sp::<SWAPPED>(
                            &mut dst_row[off + k * 2..off + k * 2 + 2],
                            sp,
                            packed,
                            solid_a5,
                        );
                    }
                }
                i += 4;
                continue;
            }
            for k in 0..4 {
                blend_cached_565_pixel::<SWAPPED, OPAQUE>(
                    &mut dst_row[off + k * 2..off + k * 2 + 2],
                    src_row[i + k],
                    sp,
                    packed,
                    solid_a5,
                    opacity,
                );
            }
            i += 4;
        }

        while i < len {
            blend_cached_565_pixel::<SWAPPED, OPAQUE>(
                &mut dst_row[i * 2..i * 2 + 2],
                src_row[i],
                sp,
                packed,
                solid_a5,
                opacity,
            );
            i += 1;
        }
    }
}

#[inline(always)]
fn blend_cached_565_pixel<const SWAPPED: bool, const OPAQUE: bool>(
    dst_px: &mut [u8],
    cov: u8,
    sp: u32,
    packed: [u8; 2],
    solid_a5: u32,
    opacity: u8,
) {
    if cov == 0 {
        return;
    }
    if OPAQUE {
        if cov == 255 {
            dst_px[0] = packed[0];
            dst_px[1] = packed[1];
        } else {
            let alpha = cov - 1;
            if alpha != 0 {
                let a5 = (u32::from(alpha) + 4) >> 3;
                blend_565_pixel_fast_sp::<SWAPPED>(dst_px, sp, packed, a5);
            }
        }
    } else if cov == 255 {
        blend_565_pixel_fast_sp::<SWAPPED>(dst_px, sp, packed, solid_a5);
    } else {
        let alpha = ((u16::from(cov) * u16::from(opacity)) >> 8) as u8;
        if alpha != 0 {
            let a5 = (u32::from(alpha) + 4) >> 3;
            blend_565_pixel_fast_sp::<SWAPPED>(dst_px, sp, packed, a5);
        }
    }
}

/// Blit a cached, tight ink-cropped `ByteSdf` coverage mask clipped to `(xs, ys)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn blit_cached_mask(
    cached: &CachedSdfMask<'_>,
    gx0: i32,
    gy0: i32,
    xs: Range<i32>,
    ys: Range<i32>,
    target: &mut GlyphTarget<'_>,
    opacity: u8,
) {
    if opacity == 0 || cached.ink_w == 0 || cached.ink_h == 0 || xs.is_empty() || ys.is_empty() {
        return;
    }
    let ix0 = gx0 + cached.ink_x0;
    let iy0 = gy0 + cached.ink_y0;
    let vx0 = xs.start.max(ix0);
    let vy0 = ys.start.max(iy0);
    let vx1 = xs.end.min(ix0 + cached.ink_w as i32);
    let vy1 = ys.end.min(iy0 + cached.ink_h as i32);
    if vx0 >= vx1 || vy0 >= vy1 {
        return;
    }
    let col_start = (vx0 - ix0) as usize;
    let col_end = (vx1 - ix0) as usize;
    let row_start = (vy0 - iy0) as usize;
    let row_end = (vy1 - iy0) as usize;
    let mask = cached.bytes;
    let ink_w = cached.ink_w;

    if target.opaque_565 {
        let stride = target.pixels.stride();
        let src_le = target.src_le_565;
        let packed = target.packed_565;
        let swapped = target.swapped_565;
        let fast_565 = target.fast_565;
        let color = target.color;
        let buf = target.pixels.bytes_mut();

        if fast_565 {
            match (swapped, opacity == 255) {
                (false, true) => blit_cached_565_fast::<false, true>(
                    mask,
                    ink_w,
                    col_start,
                    col_end,
                    row_start,
                    row_end,
                    vx0 as usize,
                    vy0,
                    buf,
                    stride,
                    src_le,
                    packed,
                    opacity,
                ),
                (false, false) => blit_cached_565_fast::<false, false>(
                    mask,
                    ink_w,
                    col_start,
                    col_end,
                    row_start,
                    row_end,
                    vx0 as usize,
                    vy0,
                    buf,
                    stride,
                    src_le,
                    packed,
                    opacity,
                ),
                (true, true) => blit_cached_565_fast::<true, true>(
                    mask,
                    ink_w,
                    col_start,
                    col_end,
                    row_start,
                    row_end,
                    vx0 as usize,
                    vy0,
                    buf,
                    stride,
                    src_le,
                    packed,
                    opacity,
                ),
                (true, false) => blit_cached_565_fast::<true, false>(
                    mask,
                    ink_w,
                    col_start,
                    col_end,
                    row_start,
                    row_end,
                    vx0 as usize,
                    vy0,
                    buf,
                    stride,
                    src_le,
                    packed,
                    opacity,
                ),
            }
            return;
        }

        let [p0, p1] = packed;
        for r in row_start..row_end {
            let py = (vy0 + (r - row_start) as i32) as usize;
            let dst_row_base = py * stride + vx0 as usize * 2;
            let src_row = &mask[r * ink_w + col_start..r * ink_w + col_end];
            for (i, &cov) in src_row.iter().enumerate() {
                if cov == 0 {
                    continue;
                }
                let off = dst_row_base + i * 2;
                if cov == 255 && opacity == 255 {
                    buf[off] = p0;
                    buf[off + 1] = p1;
                } else {
                    let alpha = if cov == 255 {
                        opacity
                    } else {
                        ((u16::from(cov) * u16::from(opacity)) >> 8) as u8
                    };
                    if alpha != 0 {
                        blend_565_pixel(&mut buf[off..off + 2], color, alpha, swapped);
                    }
                }
            }
        }
        return;
    }

    for r in row_start..row_end {
        let py = vy0 + (r - row_start) as i32;
        let src_row = &mask[r * ink_w + col_start..r * ink_w + col_end];
        for (i, &cov) in src_row.iter().enumerate() {
            if cov == 0 {
                continue;
            }
            let alpha = if cov == 255 {
                opacity
            } else {
                ((u16::from(cov) * u16::from(opacity)) >> 8) as u8
            };
            if alpha != 0 {
                target.blend(vx0 + i as i32, py, alpha);
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/unit/render/backends/sw/label/sdf.rs"]
mod tests;
