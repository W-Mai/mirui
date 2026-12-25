//! Bitmap magnification in physical Q8 coordinates. A cell spans two
//! consecutive source sample centers. The first and last cells include a
//! transparent sample beyond the glyph, even at the edge of an atlas.

use super::{GlyphTarget, SwRenderer, scale_opacity};
use crate::{
    render::font::scalar::ScalarField,
    types::{Color, Fixed, Point},
};
use core::ops::Range;

struct Axis {
    cells: Range<i32>,
    pixels: Range<i32>,
    start: i32,
}

impl Axis {
    /// Cull whole cells before fetching any rows. Use wide coordinates only
    /// during setup so a far-off origin cannot overflow the inner loops.
    fn new(origin: Fixed, size: i32, count: u32, pixels: Range<i32>) -> Option<Self> {
        if pixels.is_empty() {
            return None;
        }
        let start = i64::from(origin.to_bits()) - i64::from(size - size / 2);
        let first = i64::from((pixels.start << 8) + 128) - start;
        let last = i64::from((pixels.end << 8) - 128) - start;
        if last < 0 {
            return None;
        }
        // Target extents are u16. Both positive distances fit u32, including
        // the half-texel apron at the most negative representable origin.
        let skip = first.max(0) as u32 / size as u32;
        let end = (last as u32 / size as u32).min(count);
        if skip > end {
            return None;
        }
        Some(Self {
            cells: skip as i32 - 1..end as i32,
            pixels,
            start: (start + i64::from(skip) * i64::from(size)) as i32,
        })
    }

    #[inline]
    fn span(&self, cell: i32, size: i32) -> (i32, Range<i32>) {
        let start = self.start + (cell - self.cells.start) * size;
        // Each destination pixel center belongs to exactly one cell.
        let low = ((start + 127) >> 8).max(self.pixels.start);
        let high = ((start + size + 127) >> 8).min(self.pixels.end);
        (start, low..high)
    }
}

struct Grid {
    x: Axis,
    y: Axis,
    size: i32,
    reciprocal: i32,
}

impl SwRenderer<'_> {
    #[inline(never)]
    pub(super) fn magnify_bitmap(
        &mut self,
        field: &ScalarField<'_>,
        origin: Point,
        texel: Fixed,
        clip: (i32, i32, i32, i32),
        color: &Color,
        opacity: u8,
    ) {
        let size = texel.to_bits();
        let xs = clip.0.max(0)..clip.2.min(i32::from(self.target.width));
        let ys = clip.1.max(0)..clip.3.min(i32::from(self.target.height));
        let Some(x) = Axis::new(origin.x, size, field.width(), xs) else {
            return;
        };
        let Some(y) = Axis::new(origin.y, size, field.height(), ys) else {
            return;
        };
        let grid = Grid {
            x,
            y,
            size,
            reciprocal: ((1 << 24) + size / 2) / size,
        };
        if let Some(mut target) = self.glyph_target(color) {
            if field.bits() == 1 {
                if grid.size < 384 {
                    grid.draw_binary_small(field, &mut target, opacity);
                } else {
                    grid.draw_binary(field, &mut target, opacity);
                }
            } else {
                grid.draw_gray(field, &mut target, opacity);
            }
        }
    }
}

// The four sample bits in reading order are 8, 4, 2, 1.
#[derive(Clone, Copy)]
enum Edge {
    Square,
    Diagonal {
        descending: bool,
    },
    Corner {
        right: bool,
        bottom: bool,
        hollow: bool,
    },
}

impl Edge {
    /// The high four bits of each row hold one sample on either side of
    /// the cell. Only turn a corner if a diagonal continues into a neighbor.
    #[inline]
    fn classify(bits: u32, above: u32, upper: u32, lower: u32, below: u32) -> Self {
        match bits {
            6 | 9 => Self::Diagonal {
                descending: bits == 9,
            },
            1 | 2 | 4 | 8 | 14 | 13 | 11 | 7 => {
                let hollow = bits.count_ones() == 3;
                let corner = if hollow { 15 - bits } else { bits };
                let right = corner & 0b0101 != 0;
                let bottom = corner & 0b0011 != 0;
                let (outer, inner) = if bottom {
                    (below, upper)
                } else {
                    (above, lower)
                };
                let (a, b) = if right { (30, 28) } else { (29, 31) };
                let invert = if hollow { u32::MAX } else { 0 };
                if (((outer ^ invert) >> a) | ((inner ^ invert) >> b)) & 1 != 0 {
                    Self::Corner {
                        right,
                        bottom,
                        hollow,
                    }
                } else {
                    Self::Square
                }
            }
            _ => Self::Square,
        }
    }
}

/// At less than 1.5x a narrow diagonal can vanish when two fractional
/// coverages multiply. Use min for intersection and max for union.
#[inline]
fn small_coverage(bits: u32, fx: i32, fy: i32) -> i32 {
    let x = (fx * 255 + 128) >> 8;
    let y = (fy * 255 + 128) >> 8;
    let (left, top) = (255 - x, 255 - y);
    match bits {
        8 => left.min(top),
        4 => x.min(top),
        2 => left.min(y),
        1 => x.min(y),
        7 => x.max(y),
        11 => left.max(y),
        13 => x.max(top),
        14 => left.max(top),
        9 => left.min(top).max(x.min(y)),
        6 => x.min(top).max(left.min(y)),
        12 => top,
        3 => y,
        10 => left,
        5 => x,
        _ => 255, // Empty cells were skipped.
    }
}

/// Integrate a 45-degree edge over a destination pixel. Near a cell
/// boundary, approach the adjacent straight edge's linear coverage to
/// avoid a jump as the glyph moves across fractional pixel positions.
#[inline]
fn edge_coverage(distance: i32, u: i32, v: i32, size: i32) -> i32 {
    let r = (256 - distance.abs()).max(0);
    let triangle = (r * r * 255 + 65536) >> 17;
    let diagonal = if distance < 0 {
        triangle
    } else {
        255 - triangle
    };
    let straight = (distance + 128).clamp(0, 255);
    let weight = u.min(size - u).min(v).min(size - v).min(128);
    straight + (((diagonal - straight) * weight + 64) >> 7)
}

impl Grid {
    /// Keep the interpolation signed until the last step. Clamping the
    /// samples first would bring back the wide blur of a bilinear ramp.
    #[inline(never)]
    fn draw_gray(&self, field: &ScalarField<'_>, target: &mut GlyphTarget<'_>, opacity: u8) {
        // Triple the slope about a fixed coverage of 88/255 and bound
        // overshoot on the bright side. A glyph made entirely of faint
        // samples would only lose ink. Decide once for the whole glyph,
        // independently of which part is being repainted.
        const PIVOT: u8 = 88;
        let boost = (0..field.height()).any(|y| field.byte_row(y).iter().any(|&a| a >= PIVOT));
        let row = |y: i32| {
            if (y as u32) < field.height() {
                field.byte_row(y as u32)
            } else {
                &[]
            }
        };
        let sample = |row: &[u8], x: i32| {
            let value = i32::from(row.get(x as usize).copied().unwrap_or(0));
            if boost {
                (3 * value - 2 * i32::from(PIVOT)).min(352)
            } else {
                value
            }
        };
        let weight = |p: i32, origin: i32| {
            let distance = (p << 8) + 128 - origin;
            ((distance * self.reciprocal + 32768) >> 16).min(256)
        };
        for sy in self.y.cells.clone() {
            let (top, ys) = self.y.span(sy, self.size);
            let (upper, lower) = (row(sy), row(sy + 1));
            let mut a = sample(upper, self.x.cells.start);
            let mut b = sample(lower, self.x.cells.start);
            for sx in self.x.cells.clone() {
                let (tl, bl) = (a, b);
                a = sample(upper, sx + 1);
                b = sample(lower, sx + 1);
                if tl.max(bl).max(a).max(b) <= 0 {
                    continue;
                }
                let (left, xs) = self.x.span(sx, self.size);
                for y in ys.clone() {
                    let fy = weight(y, top);
                    let l = (tl << 8) + (bl - tl) * fy;
                    let r = (a << 8) + (b - a) * fy;
                    if l <= 0 && r <= 0 {
                        continue;
                    }
                    for x in xs.clone() {
                        let fx = weight(x, left);
                        let coverage = (l * 256 + (r - l) * fx + 32768) >> 16;
                        let alpha = scale_opacity(opacity, coverage.clamp(0, 255) as u8);
                        target.blend(x, y, alpha);
                    }
                }
            }
        }
    }

    #[inline(never)]
    fn draw_binary_small(
        &self,
        field: &ScalarField<'_>,
        target: &mut GlyphTarget<'_>,
        opacity: u8,
    ) {
        let size = self.size;
        let half = size / 2;
        let mut tile = self.x.cells.start;
        while tile < self.x.cells.end {
            let end = (tile + 22).min(self.x.cells.end);
            let row = |y| field.binary_window(tile - 1, y);
            let first = self.y.cells.start;
            let (mut upper, mut lower) = (row(first), row(first + 1));
            for sy in self.y.cells.clone() {
                let (top, ys) = self.y.span(sy, size);
                for sx in tile..end {
                    let shift = sx - tile;
                    let bits = (((upper << shift) >> 27) & 12) | (((lower << shift) >> 29) & 3);
                    if bits == 0 {
                        continue;
                    }
                    let (left, xs) = self.x.span(sx, size);
                    if bits == 15 {
                        target.fill_rect(xs, ys.clone(), opacity);
                        continue;
                    }
                    for py in ys.clone() {
                        let v = (py << 8) + 128 - top;
                        let fy = (v + 128 - (size - half)).clamp(0, 256);
                        if (fy == 0 && (bits & 12) == 0) || (fy == 256 && (bits & 3) == 0) {
                            continue;
                        }
                        for px in xs.clone() {
                            let u = (px << 8) + 128 - left;
                            let fx = (u + 128 - (size - half)).clamp(0, 256);
                            let alpha = small_coverage(bits, fx, fy);
                            if alpha > 0 {
                                target.blend(px, py, scale_opacity(opacity, alpha as u8));
                            }
                        }
                    }
                }
                (upper, lower) = (lower, row(sy + 2));
            }
            tile = end;
        }
    }

    #[inline(never)]
    fn draw_binary(&self, field: &ScalarField<'_>, target: &mut GlyphTarget<'_>, opacity: u8) {
        // Each 25-bit window covers 22 cells and three neighboring samples.
        // Roll four such rows through the glyph without unpacking its atlas.
        let size = self.size;
        let half = size / 2;
        let half_scaled_recip = (half * self.reciprocal + 32768) >> 16;
        let mut tile = self.x.cells.start;
        while tile < self.x.cells.end {
            let end = (tile + 22).min(self.x.cells.end);
            let row = |y| field.binary_window(tile - 1, y);
            let first = self.y.cells.start;
            let (mut above, mut upper, mut lower) = (row(first - 1), row(first), row(first + 1));
            for sy in self.y.cells.clone() {
                let below = row(sy + 2);
                let (top, ys) = self.y.span(sy, size);
                for sx in tile..end {
                    let shift = sx - tile;
                    let a = upper << shift;
                    let b = lower << shift;
                    let bits = ((a >> 27) & 12) | ((b >> 29) & 3);
                    if bits == 0 {
                        continue;
                    }
                    let (left, xs) = self.x.span(sx, size);
                    if bits == 15 {
                        target.fill_rect(xs, ys.clone(), opacity);
                        continue;
                    }
                    let edge = Edge::classify(bits, above << shift, a, b, below << shift);
                    match edge {
                        Edge::Square => {
                            let c_x = left + (size - half) - 256;
                            let q = c_x >> 8;
                            let rem = c_x & 255;
                            let left_end = (q + 1).clamp(xs.start, xs.end);
                            let right_start = if rem == 0 {
                                left_end
                            } else {
                                (q + 2).clamp(xs.start, xs.end)
                            };
                            if bits == 10 || bits == 5 {
                                // Pure vertical edge: coverage is independent of `py`.
                                let solid_xs = if bits == 10 {
                                    xs.start..left_end
                                } else {
                                    right_start..xs.end
                                };
                                target.fill_rect(solid_xs, ys.clone(), opacity);
                                if rem != 0 {
                                    let mid_px = q + 1;
                                    if mid_px >= xs.start && mid_px < xs.end {
                                        let mid_fx = 256 - rem;
                                        let alpha = if bits == 10 {
                                            ((255 * 256 * 256 - 255 * 256 * mid_fx + 32768) >> 16)
                                                as u8
                                        } else {
                                            ((255 * 256 * mid_fx + 32768) >> 16) as u8
                                        };
                                        target.fill_rect(
                                            mid_px..mid_px + 1,
                                            ys.clone(),
                                            scale_opacity(opacity, alpha),
                                        );
                                    }
                                }
                            } else {
                                let sample = |bit| if bits & bit != 0 { 255 } else { 0 };
                                let (tl, tr, bl, br) = (sample(8), sample(4), sample(2), sample(1));
                                for py in ys.clone() {
                                    let v = (py << 8) + 128 - top;
                                    let fy = (v + 128 - (size - half)).clamp(0, 256);
                                    let l = (tl << 8) + (bl - tl) * fy;
                                    let r = (tr << 8) + (br - tr) * fy;
                                    if l == 0 && r == 0 {
                                        continue;
                                    }
                                    if l == r {
                                        let row_alpha =
                                            scale_opacity(opacity, ((l + 128) >> 8) as u8);
                                        target.fill_row_span(xs.clone(), py, row_alpha);
                                        continue;
                                    }
                                    if l > 0 && xs.start < left_end {
                                        let la = scale_opacity(opacity, ((l + 128) >> 8) as u8);
                                        target.fill_row_span(xs.start..left_end, py, la);
                                    }
                                    if rem != 0 {
                                        let mid_px = q + 1;
                                        if mid_px >= xs.start && mid_px < xs.end {
                                            let fx = 256 - rem;
                                            let a = ((l * 256 + (r - l) * fx + 32768) >> 16) as u8;
                                            if a > 0 {
                                                target.blend(mid_px, py, scale_opacity(opacity, a));
                                            }
                                        }
                                    }
                                    if r > 0 && right_start < xs.end {
                                        let ra = scale_opacity(opacity, ((r + 128) >> 8) as u8);
                                        target.fill_row_span(right_start..xs.end, py, ra);
                                    }
                                }
                            }
                        }
                        Edge::Corner {
                            right,
                            bottom,
                            hollow,
                        } => {
                            for py in ys.clone() {
                                let v = (py << 8) + 128 - top;
                                let y = if bottom { size - v } else { v };
                                let y_factor = y.min(half) * 5;
                                let bend_max = (half_scaled_recip * y_factor) >> 10;
                                let x_solid_max = half - y - 256;
                                let x_empty_min = half - y + bend_max + 256;
                                let (mid_start, mid_end) = if !right {
                                    let solid_end = (((x_solid_max + left - 128) >> 8) + 1)
                                        .clamp(xs.start, xs.end);
                                    let empty_start = ((x_empty_min + left - 128 + 255) >> 8)
                                        .clamp(solid_end, xs.end);
                                    if !hollow {
                                        if xs.start < solid_end {
                                            target.fill_row_span(xs.start..solid_end, py, opacity);
                                        }
                                    } else if empty_start < xs.end {
                                        target.fill_row_span(empty_start..xs.end, py, opacity);
                                    }
                                    (solid_end, empty_start)
                                } else {
                                    let empty_end = (((size + left - 128 - x_empty_min) >> 8) + 1)
                                        .clamp(xs.start, xs.end);
                                    let solid_start = ((size + left - 128 - x_solid_max + 255)
                                        >> 8)
                                        .clamp(empty_end, xs.end);
                                    if hollow {
                                        if xs.start < empty_end {
                                            target.fill_row_span(xs.start..empty_end, py, opacity);
                                        }
                                    } else if solid_start < xs.end {
                                        target.fill_row_span(solid_start..xs.end, py, opacity);
                                    }
                                    (empty_end, solid_start)
                                };
                                for px in mid_start..mid_end {
                                    let u = (px << 8) + 128 - left;
                                    let x = if right { size - u } else { u };
                                    // A bilinear correction bends the diagonal toward the
                                    // original square while keeping its endpoints fixed.
                                    let bend = (((x.min(half) * self.reciprocal + 32768) >> 16)
                                        * y_factor)
                                        >> 10;
                                    let dist = half - x - y + bend;
                                    let a = if dist >= 256 {
                                        255
                                    } else if dist <= -256 {
                                        0
                                    } else {
                                        edge_coverage(dist, u, v, size)
                                    };
                                    let cov = if hollow { 255 - a } else { a };
                                    if cov > 0 {
                                        target.blend(px, py, scale_opacity(opacity, cov as u8));
                                    }
                                }
                            }
                        }
                        Edge::Diagonal { descending } => {
                            for py in ys.clone() {
                                let v = (py << 8) + 128 - top;
                                let c_d = if descending {
                                    128 - left - v
                                } else {
                                    128 - left + v - size
                                };
                                let aa0_start =
                                    (((-(half + 256) - c_d) >> 8) + 1).clamp(xs.start, xs.end);
                                let aa1_end =
                                    (((half + 256) - c_d + 255) >> 8).clamp(aa0_start, xs.end);
                                let (solid_start, solid_end) = if half >= 256 {
                                    let ss = ((-(half - 256) - c_d + 255) >> 8)
                                        .clamp(aa0_start, aa1_end);
                                    let se = ((((half - 256) - c_d) >> 8) + 1).clamp(ss, aa1_end);
                                    (ss, se)
                                } else {
                                    (aa1_end, aa1_end)
                                };
                                for range in [aa0_start..solid_start, solid_end..aa1_end] {
                                    for px in range {
                                        let u = (px << 8) + 128 - left;
                                        let d = if descending { u - v } else { u + v - size };
                                        let dist = half - d.abs();
                                        let cov = if dist >= 256 {
                                            255
                                        } else if dist <= -256 {
                                            0
                                        } else {
                                            edge_coverage(dist, u, v, size)
                                        };
                                        if cov > 0 {
                                            target.blend(px, py, scale_opacity(opacity, cov as u8));
                                        }
                                    }
                                }
                                if solid_start < solid_end {
                                    target.fill_row_span(solid_start..solid_end, py, opacity);
                                }
                            }
                        }
                    }
                }
                (above, upper, lower) = (upper, lower, below);
            }
            tile = end;
        }
    }
}
