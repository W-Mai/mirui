//! Quad coverage with three implementations selected by feature.
//!
//! - **`quad-aa` + `std`** (desktop SDL / SDL GPU): Fixed64 signed-distance
//!   field, smooth 256-step coverage.
//! - **`quad-aa` without `std`** (MCU): 2×2 supersample, coverage
//!   quantised to `{0, 0.25, 0.5, 0.75, 1}`. Each sample test is four
//!   integer adds + sign check per edge, no divide / no sqrt.
//! - **Neither** (`default-features = false` without `quad-aa`): binary
//!   point-in-quad, the v0.9.x fill behaviour — hard-edged but cheapest.
//!   Pick this when an MCU can't spare the supersample cycles.
//!
//! `PreparedEdge` / `EdgeRowState` are shared; only the per-pixel
//! coverage function switches. Caller code uses
//! `quad_pixel_coverage_row`, a cfg alias for the active implementation.
//!
//! Winding: `prepare_quad_edges` normalises to left-hand-inside so
//! positive signed distance means inside regardless of the caller's
//! vertex winding.

#[cfg(all(feature = "quad-aa", feature = "std"))]
use crate::types::Fixed64;
#[cfg(any(
    not(feature = "quad-aa"),
    all(feature = "quad-aa", not(feature = "std"))
))]
use crate::types::fixed::storage;
use crate::types::{Fixed, Point};

/// Half the pixel diagonal extent along any unit normal: √2/2 ≈ 0.707.
/// AA band width is conservatively taken as one full pixel (±0.5) so any
/// pixel straddling an edge gets a linear falloff rather than a step.

#[derive(Clone, Copy)]
pub(super) struct PreparedEdge {
    /// One endpoint of the edge; the edge direction is `rot90_cw(normal)`.
    pub base: Point,
    /// Inward (left-hand) normal `rot90_ccw(edge)` stored in Q.8 raw units
    /// (`i64` avoids 32-bit overflow when vertices sit far outside the viewport).
    pub nx_bits: i64,
    pub ny_bits: i64,
    /// Per-pixel x increment in Q.16 raw units (`nx_bits << 8`).
    pub step_x_q16: i64,
    /// Edge length in Q.16 units (`|normal| * 65536`), `0` for degenerate
    /// zero-length edges. Replaces `inv_len` so huge edges (> 65536 px) never
    /// underflow to zero.
    #[cfg(all(feature = "quad-aa", feature = "std"))]
    pub len_q16: i64,
    /// Half the edge length in Q.16 units, used to skip normalization outside
    /// the ±0.5 px AA band.
    #[cfg(all(feature = "quad-aa", feature = "std"))]
    pub half_len_q16: i64,
    /// Quarter-normal increments in Q.16 raw units (`nx_bits << 6`, `ny_bits << 6`)
    /// used by the no_std 2×2 supersample path.
    #[cfg(all(feature = "quad-aa", not(feature = "std")))]
    pub qx_q16: i64,
    #[cfg(all(feature = "quad-aa", not(feature = "std")))]
    pub qy_q16: i64,
}

/// Prepare the quad's edges into inside-on-the-left orientation. Input
/// `q` may be either winding; pass `cw = shoelace_is_cw(q)` to decide.
pub(super) fn prepare_quad_edges(q: &[Point; 4], cw: bool) -> [PreparedEdge; 4] {
    core::array::from_fn(|i| {
        let (a, b) = if cw {
            (q[i], q[(i + 1) & 3])
        } else {
            (q[(i + 1) & 3], q[i])
        };
        let edge_dx = i64::from(b.x.to_bits()) - i64::from(a.x.to_bits());
        let edge_dy = i64::from(b.y.to_bits()) - i64::from(a.y.to_bits());
        let nx_bits = -edge_dy;
        let ny_bits = edge_dx;
        let step_x_q16 = nx_bits << 8;
        #[cfg(all(feature = "quad-aa", feature = "std"))]
        let (len_q16, half_len_q16) = {
            // |n|² in Q.16 units; shift left 16 to Q.32 so `isqrt()` yields exact Q.16 length.
            let nx_abs = i128::from(nx_bits).unsigned_abs();
            let ny_abs = i128::from(ny_bits).unsigned_abs();
            let len_sq_q16 = nx_abs * nx_abs + ny_abs * ny_abs;
            let len = (len_sq_q16 << 16).isqrt() as i64;
            (len, len >> 1)
        };
        #[cfg(all(feature = "quad-aa", not(feature = "std")))]
        let (qx_q16, qy_q16) = (nx_bits << 6, ny_bits << 6);
        PreparedEdge {
            base: a,
            nx_bits,
            ny_bits,
            step_x_q16,
            #[cfg(all(feature = "quad-aa", feature = "std"))]
            len_q16,
            #[cfg(all(feature = "quad-aa", feature = "std"))]
            half_len_q16,
            #[cfg(all(feature = "quad-aa", not(feature = "std")))]
            qx_q16,
            #[cfg(all(feature = "quad-aa", not(feature = "std")))]
            qy_q16,
        }
    })
}

/// Pre-computed corner data for quad rounding. `center` is the circle
/// center (sits `radius` inward from the vertex along both incident
/// edges); `ua` / `ub` are the two inward unit vectors that define the
/// wedge; `radius` is cached raw for the inner loop.
#[derive(Clone, Copy)]
pub(super) struct PreparedCorner {
    pub center: Point,
    pub ua: Point,
    pub ub: Point,
    pub radius: Fixed,
}

/// Per-row state for incremental edge evaluation: raw signed distance in Q.16
/// units (`dx_q8 * nx_q8 + dy_q8 * ny_q8`) at the first pixel of the row.
/// Stepping right by one pixel is a single `raw += step_x_q16` add.
pub(super) struct EdgeRowState {
    pub raw: [i64; 4],
}

impl EdgeRowState {
    pub(super) fn new(edges: &[PreparedEdge; 4], cx_start: Fixed, cy: Fixed) -> Self {
        let mut raw = [0i64; 4];
        let cx_bits = i128::from(cx_start.to_bits());
        let cy_bits = i128::from(cy.to_bits());
        for i in 0..4 {
            let e = &edges[i];
            let dx = cx_bits - i128::from(e.base.x.to_bits());
            let dy = cy_bits - i128::from(e.base.y.to_bits());
            let dot = dx * i128::from(e.nx_bits) + dy * i128::from(e.ny_bits);
            raw[i] = dot.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64;
        }
        Self { raw }
    }

    #[inline]
    pub(super) fn step(&mut self, edges: &[PreparedEdge; 4]) {
        for (raw, e) in self.raw.iter_mut().zip(edges.iter()) {
            *raw = raw.saturating_add(e.step_x_q16);
        }
    }

    /// Advances all four edge accumulators by `n` pixels in `O(1)`, matching `n`
    /// consecutive [`Self::step`] calls bit-for-bit.
    #[inline]
    pub(super) fn advance(&mut self, edges: &[PreparedEdge; 4], n: i32) {
        if n == 0 {
            return;
        }
        let steps = i128::from(n);
        for (raw, e) in self.raw.iter_mut().zip(edges.iter()) {
            let next = i128::from(*raw) + steps * i128::from(e.step_x_q16);
            *raw = next.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64;
        }
    }

    /// Returns the maximal contiguous integer pixel span `[int_x0, int_x1) ⊆ [x_l_px, x_r_px)`
    /// where `quad_pixel_coverage_row(edges, None, ..., row) == Fixed::ONE` at every pixel.
    #[inline]
    pub(super) fn interior_span(
        &self,
        edges: &[PreparedEdge; 4],
        x_l_px: i32,
        x_r_px: i32,
    ) -> (i32, i32) {
        let len = x_r_px - x_l_px;
        if len <= 0 {
            return (x_l_px, x_l_px);
        }
        let mut lo = 0i128;
        let mut hi = i128::from(len);
        for (e, &raw_i64) in edges.iter().zip(self.raw.iter()) {
            #[cfg(all(feature = "quad-aa", feature = "std"))]
            if e.len_q16 == 0 {
                continue;
            }
            #[cfg(not(all(feature = "quad-aa", feature = "std")))]
            if e.nx_bits == 0 && e.ny_bits == 0 {
                continue;
            }
            if raw_i64 == i64::MAX || raw_i64 == i64::MIN {
                return (x_l_px, x_l_px);
            }
            #[cfg(not(feature = "quad-aa"))]
            let thresh = 0i128;
            #[cfg(all(feature = "quad-aa", not(feature = "std")))]
            let thresh = i128::from(e.qx_q16).abs() + i128::from(e.qy_q16).abs();
            #[cfg(all(feature = "quad-aa", feature = "std"))]
            let thresh = i128::from(e.half_len_q16);

            let r0 = i128::from(raw_i64);
            let step = i128::from(e.step_x_q16);
            if step == 0 {
                if r0 < thresh {
                    return (x_l_px, x_l_px);
                }
            } else if step > 0 {
                if r0 < thresh {
                    let k_min = (thresh - r0 + step - 1) / step;
                    if k_min > lo {
                        lo = k_min;
                    }
                }
            } else {
                if r0 < thresh {
                    return (x_l_px, x_l_px);
                }
                let neg_step = -step;
                let k_max = (r0 - thresh) / neg_step + 1;
                if k_max < hi {
                    hi = k_max;
                }
            }
            if lo >= hi {
                return (x_l_px, x_l_px);
            }
        }
        (x_l_px + lo as i32, x_l_px + hi as i32)
    }
}

#[cfg(not(feature = "quad-aa"))]
pub(super) use quad_pixel_coverage_row_binary as quad_pixel_coverage_row;
/// Cfg alias: picks the SDF coverage with `quad-aa + std`, the
/// supersample coverage with `quad-aa` on `no_std`, or the binary
/// point-in-quad test when `quad-aa` is disabled. Callers never select
/// directly.
#[cfg(all(feature = "quad-aa", feature = "std"))]
pub(super) use quad_pixel_coverage_row_sdf as quad_pixel_coverage_row;
#[cfg(all(feature = "quad-aa", not(feature = "std")))]
pub(super) use quad_pixel_coverage_row_supersample as quad_pixel_coverage_row;

/// Binary coverage — the v0.9.x hard-edge fill. Returns `Fixed::ONE` if
/// the pixel center is inside all four edges, else `Fixed::ZERO`. No
/// rounded-corner support here either; the corner disk still takes a
/// sample, just a binary one.
#[cfg(not(feature = "quad-aa"))]
#[inline]
pub(super) fn quad_pixel_coverage_row_binary(
    edges: &[PreparedEdge; 4],
    corners: Option<&[PreparedCorner; 4]>,
    cx: Fixed,
    cy: Fixed,
    row: &EdgeRowState,
) -> Fixed {
    // Any non-degenerate edge with a negative raw signed distance at the pixel
    // center excludes this pixel.
    for (e, &raw) in edges.iter().zip(row.raw.iter()) {
        if e.nx_bits == 0 && e.ny_bits == 0 {
            continue;
        }
        if raw < 0 {
            return Fixed::ZERO;
        }
    }
    // Rounded corner: pixel center inside the outward wedge AND outside
    // the disk means it's clipped off.
    if let Some(corner_arr) = corners {
        for c in corner_arr {
            let dx = cx - c.center.x;
            let dy = cy - c.center.y;
            let proj_a = dx * c.ua.x + dy * c.ua.y;
            let proj_b = dx * c.ub.x + dy * c.ub.y;
            if proj_a < Fixed::ZERO && proj_b < Fixed::ZERO {
                let dx_raw = i64::from(storage::to_i32(dx));
                let dy_raw = i64::from(storage::to_i32(dy));
                let dist_sq = dx_raw * dx_raw + dy_raw * dy_raw;
                let r_raw = i64::from(storage::to_i32(c.radius));
                if dist_sq > r_raw * r_raw {
                    return Fixed::ZERO;
                }
                break;
            }
        }
    }
    Fixed::ONE
}

/// 2×2 supersample coverage for the pixel whose row state is `row`.
/// Returns a `Fixed` in `{0, 0.25, 0.5, 0.75, 1}`. Hot path is four
/// add-and-sign-test per sample per edge, no divides — used on targets
/// where Fixed64 multiply is a software i64 shim.
#[cfg(all(feature = "quad-aa", not(feature = "std")))]
#[inline]
pub(super) fn quad_pixel_coverage_row_supersample(
    edges: &[PreparedEdge; 4],
    corners: Option<&[PreparedCorner; 4]>,
    cx: Fixed,
    cy: Fixed,
    row: &EdgeRowState,
) -> Fixed {
    // Per sample, test all four edges (left-hand signed distance > 0
    // means inside that edge; inside all four = inside the quad).
    // Early-abort on the first edge that excludes the sample: most
    // samples bail after one or two edge checks on the hot path.
    let s00 = sample_inside(edges, row, -1, -1);
    let s10 = sample_inside(edges, row, 1, -1);
    let s01 = sample_inside(edges, row, -1, 1);
    let s11 = sample_inside(edges, row, 1, 1);
    let mut hit = s00 as u32 + s10 as u32 + s01 as u32 + s11 as u32;

    // Rounded corners: inside the outward wedge, override with a disk
    // hit test (sub-sample distance² < r²). `break` keeps the loop at
    // O(1) — wedges don't overlap.
    if let Some(corner_arr) = corners {
        for c in corner_arr {
            let dx = cx - c.center.x;
            let dy = cy - c.center.y;
            let proj_a = dx * c.ua.x + dy * c.ua.y;
            let proj_b = dx * c.ub.x + dy * c.ub.y;
            if proj_a < Fixed::ZERO && proj_b < Fixed::ZERO {
                hit = corner_sample_hit(c, cx, cy);
                break;
            }
        }
    }

    match hit {
        0 => Fixed::ZERO,
        1 => Fixed::from_ratio(1, 4),
        2 => Fixed::HALF, // 0.5
        3 => Fixed::from_ratio(3, 4),
        _ => Fixed::ONE,
    }
}

/// Sample at offset (sx, sy) × 0.25 pixel from the row anchor. `sx` /
/// `sy` are `-1` or `+1`. Returns `true` if the sample is inside all
/// four edges.
#[cfg(all(feature = "quad-aa", not(feature = "std")))]
#[inline(always)]
fn sample_inside(edges: &[PreparedEdge; 4], row: &EdgeRowState, sx: i64, sy: i64) -> bool {
    for (e, &raw_center) in edges.iter().zip(row.raw.iter()) {
        if e.nx_bits == 0 && e.ny_bits == 0 {
            continue;
        }
        let raw = raw_center
            .saturating_add(e.qx_q16 * sx)
            .saturating_add(e.qy_q16 * sy);
        if raw < 0 {
            return false;
        }
    }
    true
}

/// Count how many of a corner's four sub-samples sit inside the disk.
/// Used only for pixels that fall in the corner's outward wedge.
#[cfg(all(feature = "quad-aa", not(feature = "std")))]
#[inline]
fn corner_sample_hit(c: &PreparedCorner, cx: Fixed, cy: Fixed) -> u32 {
    let r = c.radius;
    let r_raw = i64::from(storage::to_i32(r));
    let r_sq_raw = r_raw * r_raw;
    let quarter = Fixed::from_ratio(1, 4);
    let offsets = [
        (-quarter, -quarter),
        (quarter, -quarter),
        (-quarter, quarter),
        (quarter, quarter),
    ];
    let mut hit = 0u32;
    for (dx, dy) in offsets {
        let sx = (cx + dx) - c.center.x;
        let sy = (cy + dy) - c.center.y;
        // |sample − center|² < r²: done as i64 to avoid Fixed overflow
        // on big corners; each multiply is a single RV32M `mulh` pair,
        // roughly the cost of a Fixed split multiply.
        let sx_raw = i64::from(storage::to_i32(sx));
        let sy_raw = i64::from(storage::to_i32(sy));
        if sx_raw * sx_raw + sy_raw * sy_raw < r_sq_raw {
            hit += 1;
        }
    }
    hit
}

/// SDF coverage for the pixel whose row state is `row`. Returns a
/// continuous `Fixed` in `[0, 1]`. Uses Fixed64 to normalise raw signed
/// distance to pixel units, which gives smooth 256-step coverage but
/// pays an i64 shim on RV32 targets — only enabled on `std` builds.
#[cfg(all(feature = "quad-aa", feature = "std"))]
#[inline]
pub(super) fn quad_pixel_coverage_row_sdf(
    edges: &[PreparedEdge; 4],
    corners: Option<&[PreparedCorner; 4]>,
    cx: Fixed,
    cy: Fixed,
    row: &EdgeRowState,
) -> Fixed {
    let mut min_sdf = Fixed::MAX;
    for (e, &raw) in edges.iter().zip(row.raw.iter()) {
        if e.len_q16 == 0 {
            continue;
        }
        if raw >= e.half_len_q16 || raw <= -e.half_len_q16 {
            // Safely inside or outside the ±0.5 band.
            if raw < 0 {
                return Fixed::ZERO;
            }
            continue;
        }
        let d_bits = ((i128::from(raw) << 8) / i128::from(e.len_q16)) as i32;
        let d = Fixed::from_bits(d_bits);
        if d < min_sdf {
            min_sdf = d;
        }
    }

    if let Some(corner_arr) = corners {
        for c in corner_arr {
            let dx = cx - c.center.x;
            let dy = cy - c.center.y;
            let proj_a = dx * c.ua.x + dy * c.ua.y;
            let proj_b = dx * c.ub.x + dy * c.ub.y;
            if proj_a < Fixed::ZERO && proj_b < Fixed::ZERO {
                let dx_b = i64::from(dx.to_bits());
                let dy_b = i64::from(dy.to_bits());
                let dist_sq = Fixed64::from_bits(dx_b * dx_b + dy_b * dy_b);
                let dist = dist_sq.sqrt().to_fixed();
                let corner_sdf = c.radius - dist;
                if corner_sdf < min_sdf {
                    min_sdf = corner_sdf;
                }
                break;
            }
        }
    }

    if min_sdf >= Fixed::HALF {
        Fixed::ONE
    } else if min_sdf <= -Fixed::HALF {
        Fixed::ZERO
    } else {
        min_sdf + Fixed::HALF
    }
}

/// Twice the signed area of `q` in Q.16 raw units (`i128` never overflows across
/// the full Q24.8 coordinate range). Positive = clockwise in screen (y-down)
/// coordinates; `0` = degenerate zero-area quad.
#[inline]
pub(super) fn shoelace_signed_area2(q: &[Point; 4]) -> i128 {
    let mut sum = 0i128;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) & 3];
        sum += i128::from(a.x.to_bits()) * i128::from(b.y.to_bits())
            - i128::from(b.x.to_bits()) * i128::from(a.y.to_bits());
    }
    sum
}

/// Positive shoelace = clockwise in screen (y-down) coordinates.
#[cfg(test)]
#[inline]
pub(super) fn shoelace_is_cw(q: &[Point; 4]) -> bool {
    shoelace_signed_area2(q) > 0
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sw/quad_aa.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../../proofs/kani/render/backends/sw/quad_aa.rs"]
mod kani_proofs;
