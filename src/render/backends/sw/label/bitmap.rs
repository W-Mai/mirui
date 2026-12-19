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
                grid.draw_binary(field, &mut target, opacity);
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

    fn draw_binary(&self, field: &ScalarField<'_>, target: &mut GlyphTarget<'_>, opacity: u8) {
        // Each 25-bit window covers 22 cells and three neighboring samples.
        // Roll four such rows through the glyph without unpacking its atlas.
        let size = self.size;
        let half = size / 2;
        let small = size < 384;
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
                    let edge = if small {
                        Edge::Square
                    } else {
                        Edge::classify(bits, above << shift, a, b, below << shift)
                    };
                    let sample = |bit| if bits & bit != 0 { 255 } else { 0 };
                    let (tl, tr, bl, br) = (sample(8), sample(4), sample(2), sample(1));
                    for py in ys.clone() {
                        let v = (py << 8) + 128 - top;
                        let fy = (v + 128 - (size - half)).clamp(0, 256);
                        let l = (tl << 8) + (bl - tl) * fy;
                        let r = (tr << 8) + (br - tr) * fy;
                        if matches!(edge, Edge::Square) {
                            if l == 0 && r == 0 {
                                continue;
                            }
                            if !small && l == r {
                                let row_alpha = scale_opacity(opacity, ((l + 128) >> 8) as u8);
                                target.fill_rect(xs.clone(), py..py + 1, row_alpha);
                                continue;
                            }
                        }
                        for px in xs.clone() {
                            let u = (px << 8) + 128 - left;
                            let alpha = match edge {
                                Edge::Square => {
                                    let fx = (u + 128 - (size - half)).clamp(0, 256);
                                    if small {
                                        small_coverage(bits, fx, fy)
                                    } else {
                                        (l * 256 + (r - l) * fx + 32768) >> 16
                                    }
                                }
                                Edge::Diagonal { descending } => {
                                    let d = if descending { u - v } else { u + v - size };
                                    edge_coverage(half - d.abs(), u, v, size)
                                }
                                Edge::Corner {
                                    right,
                                    bottom,
                                    hollow,
                                } => {
                                    let x = if right { size - u } else { u };
                                    let y = if bottom { size - v } else { v };
                                    // A bilinear correction bends the diagonal toward the
                                    // original square while keeping its endpoints fixed.
                                    let bend = (((x.min(half) * self.reciprocal + 32768) >> 16)
                                        * y.min(half)
                                        * 5)
                                        >> 10;
                                    let a = edge_coverage(half - x - y + bend, u, v, size);
                                    if hollow { 255 - a } else { a }
                                }
                            };
                            target.blend(px, py, scale_opacity(opacity, alpha as u8));
                        }
                    }
                }
                (above, upper, lower) = (upper, lower, below);
            }
            tile = end;
        }
    }
}
