use super::SwRenderer;
#[cfg(test)]
use super::rect_fill::fill_axis_aligned;
use super::rect_fill::fill_axis_aligned_with_quality;
use crate::render::renderer::{RenderError, RenderFeature};
use crate::render::texture::pixels::{blend_565_pixel, blend_565_pixel_fast_packed, pack_565};
use crate::render::texture::{AlphaMode, ColorFormat, TexturePixelsMut};
use crate::types::{Color, Fixed, Point, Rect, Transform};

#[derive(Clone, Copy)]
enum SectorMode {
    FullCircle,
    Convex {
        nx0: i32,
        ny0: i32,
        nx1: i32,
        ny1: i32,
    },
    Reflex {
        nx0: i32,
        ny0: i32,
        nx1: i32,
        ny1: i32,
    },
}

struct ArcGeometry {
    cx_raw: i64,
    cy_raw: i64,
    r_out_raw: i32,
    r_in_raw: i32,
    r_out_aa_sq: u64,
    r_out_solid_sq: u64,
    r_in_aa_sq: u64,
    r_in_solid_sq: u64,
    inv_2r_out: u32,
    inv_2r_in: u32,
    min_dx_raw: i32,
    max_dx_raw: i32,
    min_dy_raw: i32,
    max_dy_raw: i32,
    sector: SectorMode,
    aa: bool,
    fast_blend_565: bool,
}

impl ArcGeometry {
    #[allow(clippy::too_many_arguments)]
    fn from_radii(
        cx_raw: i64,
        cy_raw: i64,
        r_out_raw: i32,
        r_in_raw: i32,
        min_dx_raw: i32,
        max_dx_raw: i32,
        min_dy_raw: i32,
        max_dy_raw: i32,
        sector: SectorMode,
        aa: bool,
        fast_blend_565: bool,
    ) -> Self {
        let aa_half = if aa { 128 } else { 0 };
        let r_out_aa = r_out_raw + aa_half;
        let r_out_solid = (r_out_raw - aa_half).max(0);
        let r_in_aa = if r_in_raw > 0 { r_in_raw + aa_half } else { 0 };
        let r_in_solid = if r_in_raw > 0 {
            (r_in_raw - aa_half).max(0)
        } else {
            0
        };
        // For radii >= 16 px (4096 in Q24.8), `((r_aa^2 - d^2) * inv_2r) >> 32` computes
        // radial AA coverage in 1 multiply with < 2/256 error and exact 0 / 256 endpoints.
        let inv_2r_out = if r_out_raw >= 4096 {
            ((1u64 << 32) / (2 * r_out_raw as u64)) as u32
        } else {
            0
        };
        let inv_2r_in = if r_in_raw >= 4096 {
            ((1u64 << 32) / (2 * r_in_raw as u64)) as u32
        } else {
            0
        };
        Self {
            cx_raw,
            cy_raw,
            r_out_raw,
            r_in_raw,
            r_out_aa_sq: (r_out_aa as u64) * (r_out_aa as u64),
            r_out_solid_sq: (r_out_solid as u64) * (r_out_solid as u64),
            r_in_aa_sq: (r_in_aa as u64) * (r_in_aa as u64),
            r_in_solid_sq: (r_in_solid as u64) * (r_in_solid as u64),
            inv_2r_out,
            inv_2r_in,
            min_dx_raw,
            max_dx_raw,
            min_dy_raw,
            max_dy_raw,
            sector,
            aa,
            fast_blend_565,
        }
    }
}

/// Pure-integer monotonic span tracker for the mid-band (`dy^2 <= r^2 / 2`) of a circle.
/// Stores unclipped maximal `[a_raw, b_raw)` bounds so scanlines advance in O(1) without `isqrt`.
#[derive(Clone, Copy, Default)]
struct MonotonicSpanCursor {
    prev_py: i32,
    prev_dy2: u64,
    a_raw: i32,
    b_raw: i32,
    valid: bool,
}

impl MonotonicSpanCursor {
    #[inline(always)]
    fn step_within(
        &mut self,
        py: i32,
        dy2: u64,
        cx_raw: i64,
        r_sq: u64,
        fallback_dx: impl FnOnce() -> i64,
    ) -> (i32, i32) {
        let (a, mut b) = if self.valid
            && py == self.prev_py + 1
            && self.a_raw < self.b_raw
            && dy2 <= (r_sq >> 1)
            && self.prev_dy2 <= (r_sq >> 1)
        {
            let mut a = self.a_raw;
            let mut b = self.b_raw;
            if dy2 <= self.prev_dy2 {
                while within_radius_sq(a - 1, cx_raw, dy2, r_sq) {
                    a -= 1;
                }
                while within_radius_sq(b, cx_raw, dy2, r_sq) {
                    b += 1;
                }
            } else {
                while a < b && !within_radius_sq(a, cx_raw, dy2, r_sq) {
                    a += 1;
                }
                while b > a && !within_radius_sq(b - 1, cx_raw, dy2, r_sq) {
                    b -= 1;
                }
            }
            (a, b)
        } else {
            let dx = fallback_dx();
            let mut a = ceil_div_256(cx_raw - dx - 128) as i32;
            let mut b = (((cx_raw + dx - 128) >> 8) + 1) as i32;
            while a < b && !within_radius_sq(a, cx_raw, dy2, r_sq) {
                a += 1;
            }
            while b > a && !within_radius_sq(b - 1, cx_raw, dy2, r_sq) {
                b -= 1;
            }
            (a, b)
        };
        if a > b {
            b = a;
        }
        self.prev_py = py;
        self.prev_dy2 = dy2;
        self.a_raw = a;
        self.b_raw = b;
        self.valid = a < b;
        (a, b)
    }

    #[inline(always)]
    fn step_strict_inside(
        &mut self,
        py: i32,
        dy2: u64,
        cx_raw: i64,
        r_sq: u64,
        fallback_dx: impl FnOnce() -> i64,
    ) -> (i32, i32) {
        let (a, mut b) = if self.valid
            && py == self.prev_py + 1
            && self.a_raw < self.b_raw
            && dy2 <= (r_sq >> 1)
            && self.prev_dy2 <= (r_sq >> 1)
        {
            let mut a = self.a_raw;
            let mut b = self.b_raw;
            if dy2 <= self.prev_dy2 {
                while !outside_radius_sq(a - 1, cx_raw, dy2, r_sq) {
                    a -= 1;
                }
                while !outside_radius_sq(b, cx_raw, dy2, r_sq) {
                    b += 1;
                }
            } else {
                while a < b && outside_radius_sq(a, cx_raw, dy2, r_sq) {
                    a += 1;
                }
                while b > a && outside_radius_sq(b - 1, cx_raw, dy2, r_sq) {
                    b -= 1;
                }
            }
            (a, b)
        } else {
            let dx = fallback_dx();
            let mut a = ((cx_raw - dx - 128) >> 8) as i32;
            let mut b = (ceil_div_256(cx_raw + dx - 128) + 1) as i32;
            while a < b && outside_radius_sq(a, cx_raw, dy2, r_sq) {
                a += 1;
            }
            while b > a && outside_radius_sq(b - 1, cx_raw, dy2, r_sq) {
                b -= 1;
            }
            if a < b {
                while !outside_radius_sq(a - 1, cx_raw, dy2, r_sq) {
                    a -= 1;
                }
                while !outside_radius_sq(b, cx_raw, dy2, r_sq) {
                    b += 1;
                }
            }
            (a, b)
        };
        if a > b {
            b = a;
        }
        self.prev_py = py;
        self.prev_dy2 = dy2;
        self.a_raw = a;
        self.b_raw = b;
        self.valid = a < b;
        (a, b)
    }
}

impl SwRenderer<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn arc_needs_path_fallback(
        &self,
        radius: Fixed,
        start_angle: Fixed,
        end_angle: Fixed,
        width: Fixed,
        phys_tf: &Transform,
        color_a: u8,
        opa: u8,
    ) -> bool {
        if radius <= Fixed::ZERO || width <= Fixed::ZERO || opa == 0 {
            return false;
        }
        if end_angle == start_angle {
            return false;
        }
        let effective_opa = ((u16::from(color_a) * u16::from(opa)) / 255) as u8;
        if effective_opa == 0 {
            return false;
        }
        if self.scratch.has_clip_mask()
            || phys_tf.m01 != Fixed::ZERO
            || phys_tf.m10 != Fixed::ZERO
            || phys_tf.m00 != phys_tf.m11
            || phys_tf.m00 <= Fixed::ZERO
        {
            return true;
        }
        let scale = phys_tf.m00;
        let r_mid = radius * scale;
        let half_w = (width * scale) / 2;
        if half_w > r_mid {
            return true;
        }
        (r_mid + half_w).to_bits() > (1 << 20)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_arc_transformed(
        &mut self,
        center: Point,
        radius: Fixed,
        start_angle: Fixed,
        end_angle: Fixed,
        phys_clip: Rect,
        phys_tf: &Transform,
        width: Fixed,
        color: &Color,
        opa: u8,
    ) {
        if radius <= Fixed::ZERO || width <= Fixed::ZERO || opa == 0 {
            return;
        }
        let sweep = end_angle - start_angle;
        if sweep == Fixed::ZERO {
            return;
        }
        let effective_opa = ((color.a as u16 * opa as u16) / 255) as u8;
        if effective_opa == 0 {
            return;
        }

        if !self.scratch.has_clip_mask()
            && phys_tf.m01 == Fixed::ZERO
            && phys_tf.m10 == Fixed::ZERO
            && phys_tf.m00 == phys_tf.m11
            && phys_tf.m00 > Fixed::ZERO
            && let Some(mut geom) = prepare_arc_geometry(
                center,
                radius,
                start_angle,
                end_angle,
                phys_tf,
                width,
                self.rasterizer.quality().arc_aa,
                self.rasterizer.quality().fast_blend_565,
            )
        {
            geom.cx_raw -= i64::from(self.target_origin.0) << 8;
            geom.cy_raw -= i64::from(self.target_origin.1) << 8;
            let local_clip = self.local_rect(phys_clip);
            self.rasterize_analytic_arc(&geom, local_clip, color, effective_opa);
            return;
        }

        self.draw_arc_path_fallback(
            center,
            radius,
            start_angle,
            end_angle,
            phys_clip,
            phys_tf,
            width,
            color,
            opa,
        );
    }

    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn draw_arc_path_fallback(
        &mut self,
        center: Point,
        radius: Fixed,
        start_angle: Fixed,
        end_angle: Fixed,
        phys_clip: Rect,
        phys_tf: &Transform,
        width: Fixed,
        color: &Color,
        opa: u8,
    ) {
        let Some(path_ops) = self.rasterizer.path else {
            self.failure
                .get_or_insert(RenderError::Unsupported(RenderFeature::PathStroke));
            return;
        };
        (path_ops.stroke_arc_fallback)(
            self,
            center,
            radius,
            start_angle,
            end_angle,
            phys_clip,
            phys_tf,
            width,
            color,
            opa,
        );
    }

    /// Rasterize an axis-aligned full-circle ring directly from physical outer/inner
    /// radii `(r_out, r_in)` (`0 < r_in < r_out`, `r_out.to_bits() <= (1 << 20)`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_analytic_circle_ring(
        &mut self,
        center_phys: Point,
        r_out: Fixed,
        r_in: Fixed,
        phys_clip: Rect,
        color: &Color,
        effective_opa: u8,
    ) {
        let quality = self.rasterizer.quality();
        let aa = quality.arc_aa;
        let r_out_raw = r_out.to_bits();
        let r_in_raw = r_in.to_bits();
        let aa_half = if aa { 128 } else { 0 };
        let r_out_aa = r_out_raw + aa_half;
        let geom = ArcGeometry::from_radii(
            center_phys.x.to_bits() as i64,
            center_phys.y.to_bits() as i64,
            r_out_raw,
            r_in_raw,
            -r_out_aa,
            r_out_aa,
            -r_out_aa,
            r_out_aa,
            SectorMode::FullCircle,
            aa,
            quality.fast_blend_565,
        );
        self.rasterize_analytic_arc(&geom, phys_clip, color, effective_opa);
    }

    fn rasterize_analytic_arc(
        &mut self,
        geom: &ArcGeometry,
        phys_clip: Rect,
        color: &Color,
        effective_opa: u8,
    ) {
        #[cfg(feature = "perf")]
        crate::trace_span!("sw.arc_analytic");

        let screen = Rect::new(0, 0, self.target.width(), self.target.height());
        let Some(clip_rect) = phys_clip.intersect(&screen) else {
            return;
        };
        let (clip_x0, clip_y0, clip_x1, clip_y1) = clip_rect.pixel_bounds();
        if clip_x0 >= clip_x1 || clip_y0 >= clip_y1 {
            return;
        }

        let y_min = ((geom.cy_raw + geom.min_dy_raw as i64 - 128) >> 8).max(clip_y0 as i64) as i32;
        let y_max =
            (((geom.cy_raw + geom.max_dy_raw as i64 - 128) >> 8) + 2).min(clip_y1 as i64) as i32;
        let bound_x0 =
            ((geom.cx_raw + geom.min_dx_raw as i64 - 128) >> 8).max(clip_x0 as i64) as i32;
        let bound_x1 =
            (((geom.cx_raw + geom.max_dx_raw as i64 - 128) >> 8) + 2).min(clip_x1 as i64) as i32;
        if y_min >= y_max || bound_x0 >= bound_x1 {
            return;
        }

        let Some(mut target) =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };

        let r_out_aa_sq = geom.r_out_aa_sq;
        let r_out_solid_sq = geom.r_out_solid_sq;
        let has_inner = geom.r_in_raw > 0;
        let r_in_aa_sq = geom.r_in_aa_sq;
        let r_in_solid_sq = geom.r_in_solid_sq;

        let solid_q16: i32 = if geom.aa { 32_768 } else { 0 };
        let nonzero_q16: i32 = if geom.aa { -32_512 } else { 0 };

        let mut ox_cur = MonotonicSpanCursor::default();
        let mut sox_cur = MonotonicSpanCursor::default();
        let mut six_cur = MonotonicSpanCursor::default();
        let mut hx_cur = MonotonicSpanCursor::default();

        for py in y_min..y_max {
            let dy_raw = ((((py as i64) << 8) + 128) - geom.cy_raw) as i32;
            let dy2 = (dy_raw as i64 * dy_raw as i64) as u64;
            if dy2 >= r_out_aa_sq {
                continue;
            }
            let (ox_a, ox_b) = ox_cur.step_within(py, dy2, geom.cx_raw, r_out_aa_sq, || {
                fast_isqrt(r_out_aa_sq - dy2) as i64
            });
            let mut ox0 = ox_a.clamp(bound_x0, bound_x1);
            let mut ox1 = ox_b.clamp(ox0, bound_x1);
            if ox0 >= ox1 {
                continue;
            }

            // Compute sector x-ranges once per scanline before inner-hole or solid-edge work.
            let sec_solid = match geom.sector {
                SectorMode::FullCircle => Some((ox0, ox1)),
                SectorMode::Convex { nx0, ny0, nx1, ny1 } => {
                    let nz0 =
                        halfplane_x_range(nx0, ny0, dy_raw, geom.cx_raw, nonzero_q16, ox0, ox1);
                    let nz1 =
                        halfplane_x_range(nx1, ny1, dy_raw, geom.cx_raw, nonzero_q16, ox0, ox1);
                    let (ax0, ax1) = intersect_range(nz0, nz1);
                    if ax0 >= ax1 {
                        continue;
                    }
                    ox0 = ax0;
                    ox1 = ax1;
                    let s0 = halfplane_x_range(nx0, ny0, dy_raw, geom.cx_raw, solid_q16, ox0, ox1);
                    let s1 = halfplane_x_range(nx1, ny1, dy_raw, geom.cx_raw, solid_q16, ox0, ox1);
                    Some(intersect_range(s0, s1))
                }
                SectorMode::Reflex { .. } => None,
            };

            // Guaranteed-solid outer x-range `[sox0, sox1)` where `dist <= r_out - 0.5`.
            let (sox0, sox1) = if !geom.aa {
                if r_out_solid_sq > 0 {
                    (ox0, ox1)
                } else {
                    (ox0, ox0)
                }
            } else if r_out_solid_sq > 0 && dy2 <= r_out_solid_sq {
                let (a_raw, b_raw) =
                    sox_cur.step_within(py, dy2, geom.cx_raw, r_out_solid_sq, || {
                        fast_isqrt(r_out_solid_sq - dy2) as i64
                    });
                let a = a_raw.clamp(ox0, ox1);
                let b = b_raw.clamp(a, ox1);
                (a, b)
            } else {
                (ox0, ox0)
            };

            if !has_inner || dy2 >= r_in_aa_sq {
                rasterize_radial_band(
                    &mut target,
                    geom,
                    py,
                    dy_raw,
                    dy2,
                    ox0,
                    ox1,
                    sox0,
                    sox1,
                    sec_solid,
                    color,
                    effective_opa,
                );
            } else if !geom.aa {
                // With `!geom.aa`, `r_in_aa_sq == r_in_solid_sq > 0` and `dy2 < r_in_solid_sq`;
                // AA spans are skipped so the inner hole boundary `[hx0, hx1)` suffices directly.
                let (hx_a, hx_b) = hx_cur.step_within(py, dy2, geom.cx_raw, r_in_solid_sq, || {
                    fast_isqrt(r_in_solid_sq - dy2) as i64
                });
                let hx0 = hx_a.clamp(ox0, ox1);
                let hx1 = hx_b.clamp(hx0, ox1);
                if hx0 > ox0 {
                    let left_solid_0 = sox0.clamp(ox0, hx0);
                    let left_solid_1 = sox1.clamp(left_solid_0, hx0);
                    rasterize_radial_band(
                        &mut target,
                        geom,
                        py,
                        dy_raw,
                        dy2,
                        ox0,
                        hx0,
                        left_solid_0,
                        left_solid_1,
                        sec_solid,
                        color,
                        effective_opa,
                    );
                }
                if hx1 < ox1 {
                    let right_solid_0 = sox0.clamp(hx1, ox1);
                    let right_solid_1 = sox1.clamp(right_solid_0, ox1);
                    rasterize_radial_band(
                        &mut target,
                        geom,
                        py,
                        dy_raw,
                        dy2,
                        hx1,
                        ox1,
                        right_solid_0,
                        right_solid_1,
                        sec_solid,
                        color,
                        effective_opa,
                    );
                }
            } else {
                let (six_a, six_b) =
                    six_cur.step_strict_inside(py, dy2, geom.cx_raw, r_in_aa_sq, || {
                        fast_isqrt(r_in_aa_sq - dy2) as i64
                    });
                let six0 = six_a.clamp(ox0, ox1);
                let six1 = six_b.clamp(six0, ox1);

                if r_in_solid_sq > 0 && dy2 < r_in_solid_sq {
                    let (hx_a, hx_b) =
                        hx_cur.step_within(py, dy2, geom.cx_raw, r_in_solid_sq, || {
                            fast_isqrt(r_in_solid_sq - dy2) as i64
                        });
                    let hx0 = hx_a.clamp(ox0, ox1);
                    let hx1 = hx_b.clamp(hx0, ox1);

                    if hx0 > ox0 {
                        let left_solid_0 = sox0.clamp(ox0, hx0);
                        let left_solid_1 = six0.min(sox1).clamp(left_solid_0, hx0);
                        rasterize_radial_band(
                            &mut target,
                            geom,
                            py,
                            dy_raw,
                            dy2,
                            ox0,
                            hx0,
                            left_solid_0,
                            left_solid_1,
                            sec_solid,
                            color,
                            effective_opa,
                        );
                    }
                    if hx1 < ox1 {
                        let right_solid_0 = six1.max(sox0).clamp(hx1, ox1);
                        let right_solid_1 = sox1.clamp(right_solid_0, ox1);
                        rasterize_radial_band(
                            &mut target,
                            geom,
                            py,
                            dy_raw,
                            dy2,
                            hx1,
                            ox1,
                            right_solid_0,
                            right_solid_1,
                            sec_solid,
                            color,
                            effective_opa,
                        );
                    }
                } else {
                    let left_solid_0 = sox0.clamp(ox0, ox1);
                    let left_solid_1 = six0.min(sox1).clamp(left_solid_0, ox1);
                    let right_solid_0 = six1.max(sox0).clamp(left_solid_1, ox1);
                    let right_solid_1 = sox1.clamp(right_solid_0, ox1);
                    let mid_0 = six0.clamp(ox0, ox1);
                    let mid_1 = six1.clamp(mid_0, ox1);
                    if mid_0 > ox0 {
                        rasterize_radial_band(
                            &mut target,
                            geom,
                            py,
                            dy_raw,
                            dy2,
                            ox0,
                            mid_0,
                            left_solid_0,
                            left_solid_1,
                            sec_solid,
                            color,
                            effective_opa,
                        );
                    }
                    if mid_1 > mid_0 {
                        rasterize_radial_band(
                            &mut target,
                            geom,
                            py,
                            dy_raw,
                            dy2,
                            mid_0,
                            mid_1,
                            mid_0,
                            mid_0,
                            sec_solid,
                            color,
                            effective_opa,
                        );
                    }
                    if mid_1 < ox1 {
                        rasterize_radial_band(
                            &mut target,
                            geom,
                            py,
                            dy_raw,
                            dy2,
                            mid_1,
                            ox1,
                            right_solid_0,
                            right_solid_1,
                            sec_solid,
                            color,
                            effective_opa,
                        );
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare_arc_geometry(
    center: Point,
    radius: Fixed,
    start_angle: Fixed,
    end_angle: Fixed,
    phys_tf: &Transform,
    width: Fixed,
    aa: bool,
    fast_blend_565: bool,
) -> Option<ArcGeometry> {
    let scale = phys_tf.m00;
    let r_mid = radius * scale;
    let half_w = (width * scale) / 2;
    if half_w > r_mid {
        return None;
    }
    let r_out = r_mid + half_w;
    // Keep squared Q24.8 radius comfortably inside `u64` (<= 4096 px physical radius)
    // and half-plane dot products comfortably inside `i32`.
    let r_out_raw = r_out.to_bits();
    if r_out_raw > (1 << 20) {
        return None;
    }
    let r_in_raw = (r_mid - half_w).max(Fixed::ZERO).to_bits();
    let cx = scale * center.x + phys_tf.tx;
    let cy = scale * center.y + phys_tf.ty;

    let aa_half = if aa { 128 } else { 0 };
    let r_out_aa = r_out_raw + aa_half;

    let sweep = end_angle - start_angle;
    let (sector, min_dx_raw, max_dx_raw, min_dy_raw, max_dy_raw) =
        if sweep.abs() >= Fixed::from_int(360) {
            (
                SectorMode::FullCircle,
                -r_out_aa,
                r_out_aa,
                -r_out_aa,
                r_out_aa,
            )
        } else {
            let (a0, a1, abs_sweep) = if sweep > Fixed::ZERO {
                (start_angle, end_angle, sweep)
            } else {
                (end_angle, start_angle, -sweep)
            };
            // Inward-pointing normals for screen coordinates (+angle clockwise from +X toward +Y):
            // start ray `a0`: `(-sin(a0), +cos(a0))`
            // end ray `a1`:   `(+sin(a1), -cos(a1))`
            let cos0 = Fixed::cos_deg(a0).to_bits();
            let sin0 = Fixed::sin_deg(a0).to_bits();
            let cos1 = Fixed::cos_deg(a1).to_bits();
            let sin1 = Fixed::sin_deg(a1).to_bits();
            let nx0 = -sin0;
            let ny0 = cos0;
            let nx1 = sin1;
            let ny1 = -cos1;
            if abs_sweep <= Fixed::from_int(180) {
                let x0 = ((r_out_aa as i64 * cos0 as i64) >> 8) as i32;
                let y0 = ((r_out_aa as i64 * sin0 as i64) >> 8) as i32;
                let x1 = ((r_out_aa as i64 * cos1 as i64) >> 8) as i32;
                let y1 = ((r_out_aa as i64 * sin1 as i64) >> 8) as i32;
                let mut min_x = 0i32.min(x0).min(x1);
                let mut max_x = 0i32.max(x0).max(x1);
                let mut min_y = 0i32.min(y0).min(y1);
                let mut max_y = 0i32.max(y0).max(y1);

                let full_q8 = 360 << 8;
                let a0_mod = a0.to_bits().rem_euclid(full_q8);
                let a1_mod = a0_mod + abs_sweep.to_bits();
                for (deg_q8, cx_dir, cy_dir) in [
                    (90 << 8, 0, 1),
                    (180 << 8, -1, 0),
                    (270 << 8, 0, -1),
                    (360 << 8, 1, 0),
                    (450 << 8, 0, 1),
                ] {
                    if a0_mod < deg_q8 && deg_q8 < a1_mod {
                        if cx_dir > 0 {
                            max_x = r_out_aa;
                        } else if cx_dir < 0 {
                            min_x = -r_out_aa;
                        }
                        if cy_dir > 0 {
                            max_y = r_out_aa;
                        } else if cy_dir < 0 {
                            min_y = -r_out_aa;
                        }
                    }
                }
                const PAD: i32 = 512;
                (
                    SectorMode::Convex { nx0, ny0, nx1, ny1 },
                    (min_x - PAD).max(-r_out_aa),
                    (max_x + PAD).min(r_out_aa),
                    (min_y - PAD).max(-r_out_aa),
                    (max_y + PAD).min(r_out_aa),
                )
            } else {
                (
                    SectorMode::Reflex { nx0, ny0, nx1, ny1 },
                    -r_out_aa,
                    r_out_aa,
                    -r_out_aa,
                    r_out_aa,
                )
            }
        };

    Some(ArcGeometry::from_radii(
        cx.to_bits() as i64,
        cy.to_bits() as i64,
        r_out_raw,
        r_in_raw,
        min_dx_raw,
        max_dx_raw,
        min_dy_raw,
        max_dy_raw,
        sector,
        aa,
        fast_blend_565,
    ))
}

#[inline(never)]
fn fast_isqrt(v: u64) -> i32 {
    if v <= u32::MAX as u64 {
        (v as u32).isqrt() as i32
    } else {
        isqrt_u64_cold(v)
    }
}

#[cold]
#[inline(never)]
fn isqrt_u64_cold(v: u64) -> i32 {
    v.isqrt() as i32
}

#[inline(always)]
fn ceil_div_256(a: i64) -> i64 {
    (a + 255) >> 8
}

#[inline(always)]
fn within_radius_sq(px: i32, cx_raw: i64, dy2: u64, r_sq: u64) -> bool {
    let dx = (((px as i64) << 8) + 128) - cx_raw;
    (dx * dx) as u64 + dy2 <= r_sq
}

#[inline(always)]
fn outside_radius_sq(px: i32, cx_raw: i64, dy2: u64, r_sq: u64) -> bool {
    let dx = (((px as i64) << 8) + 128) - cx_raw;
    (dx * dx) as u64 + dy2 >= r_sq
}

/// Exact integer x-range `[a, b)` within `[x_lo, x_hi)` where
/// `nx * (((px << 8) + 128) - cx_raw) + ny * dy_raw >= threshold_q16`.
#[inline(never)]
fn halfplane_x_range(
    nx: i32,
    ny: i32,
    dy_raw: i32,
    cx_raw: i64,
    threshold_q16: i32,
    x_lo: i32,
    x_hi: i32,
) -> (i32, i32) {
    if x_lo >= x_hi {
        return (x_lo, x_lo);
    }
    let dx_lo = ((((x_lo as i64) << 8) + 128) - cx_raw) as i32;
    let val_lo = nx * dx_lo + ny * dy_raw;
    let step = nx << 8;
    if step == 0 {
        return if val_lo >= threshold_q16 {
            (x_lo, x_hi)
        } else {
            (x_lo, x_lo)
        };
    }
    if step > 0 {
        if val_lo >= threshold_q16 {
            return (x_lo, x_hi);
        }
        let need = threshold_q16 - val_lo;
        let k = (need - 1) / step + 1;
        ((x_lo.saturating_add(k)).min(x_hi), x_hi)
    } else {
        if val_lo < threshold_q16 {
            return (x_lo, x_lo);
        }
        let slack = val_lo - threshold_q16;
        let k_end = slack / (-step) + 1;
        (x_lo, (x_lo.saturating_add(k_end)).min(x_hi))
    }
}

#[inline(always)]
fn intersect_range(a: (i32, i32), b: (i32, i32)) -> (i32, i32) {
    let lo = a.0.max(b.0);
    let hi = a.1.min(b.1);
    if lo < hi { (lo, hi) } else { (lo, lo) }
}

/// Subtract up to two sorted disjoint solid spans from `[x0, x1)` and emit AA
/// pixels on the remaining fringes while bulk-filling each solid span.
#[allow(clippy::too_many_arguments)]
fn rasterize_radial_band(
    target: &mut TexturePixelsMut<'_>,
    geom: &ArcGeometry,
    py: i32,
    dy_raw: i32,
    dy2: u64,
    x0: i32,
    x1: i32,
    solid_r0: i32,
    solid_r1: i32,
    sec_solid: Option<(i32, i32)>,
    color: &Color,
    effective_opa: u8,
) {
    if x0 >= x1 {
        return;
    }
    if let Some((ss0, ss1)) = sec_solid {
        let sx0 = solid_r0.max(ss0).clamp(x0, x1);
        let sx1 = solid_r1.min(ss1).clamp(sx0, x1);
        if sx1 > sx0 {
            fill_axis_aligned_with_quality(
                target,
                sx0,
                py,
                sx1,
                py + 1,
                color,
                effective_opa,
                geom.fast_blend_565,
            );
            if geom.aa {
                if sx0 > x0 {
                    rasterize_aa_span(target, geom, py, dy_raw, dy2, x0, sx0, color, effective_opa);
                }
                if x1 > sx1 {
                    rasterize_aa_span(target, geom, py, dy_raw, dy2, sx1, x1, color, effective_opa);
                }
            }
        } else if geom.aa {
            rasterize_aa_span(target, geom, py, dy_raw, dy2, x0, x1, color, effective_opa);
        }
        return;
    }

    rasterize_reflex_band(
        target,
        geom,
        py,
        dy_raw,
        dy2,
        x0,
        x1,
        solid_r0,
        solid_r1,
        color,
        effective_opa,
    );
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn rasterize_reflex_band(
    target: &mut TexturePixelsMut<'_>,
    geom: &ArcGeometry,
    py: i32,
    dy_raw: i32,
    dy2: u64,
    x0: i32,
    x1: i32,
    solid_r0: i32,
    solid_r1: i32,
    color: &Color,
    effective_opa: u8,
) {
    let solid_q16: i32 = if geom.aa { 32_768 } else { 0 };
    let SectorMode::Reflex { nx0, ny0, nx1, ny1 } = geom.sector else {
        return;
    };
    let sr0 = solid_r0.clamp(x0, x1);
    let sr1 = solid_r1.clamp(sr0, x1);
    if sr1 <= sr0 {
        if geom.aa {
            rasterize_aa_span(target, geom, py, dy_raw, dy2, x0, x1, color, effective_opa);
        }
        return;
    }
    let h0 = halfplane_x_range(nx0, ny0, dy_raw, geom.cx_raw, solid_q16, sr0, sr1);
    let h1 = halfplane_x_range(nx1, ny1, dy_raw, geom.cx_raw, solid_q16, sr0, sr1);
    let (mut s0, mut s1) = if h0.0 <= h1.0 { (h0, h1) } else { (h1, h0) };
    if s0.1 <= s0.0 {
        s0 = s1;
        s1 = (x1, x1);
    } else if s1.1 <= s1.0 {
        s1 = (x1, x1);
    } else if s1.0 <= s0.1 {
        s0.1 = s0.1.max(s1.1);
        s1 = (x1, x1);
    }

    if s0.1 > s0.0 {
        if geom.aa && s0.0 > x0 {
            rasterize_aa_span(
                target,
                geom,
                py,
                dy_raw,
                dy2,
                x0,
                s0.0,
                color,
                effective_opa,
            );
        }
        fill_axis_aligned_with_quality(
            target,
            s0.0,
            py,
            s0.1,
            py + 1,
            color,
            effective_opa,
            geom.fast_blend_565,
        );
        if s1.1 > s1.0 {
            if geom.aa && s1.0 > s0.1 {
                rasterize_aa_span(
                    target,
                    geom,
                    py,
                    dy_raw,
                    dy2,
                    s0.1,
                    s1.0,
                    color,
                    effective_opa,
                );
            }
            fill_axis_aligned_with_quality(
                target,
                s1.0,
                py,
                s1.1,
                py + 1,
                color,
                effective_opa,
                geom.fast_blend_565,
            );
            if geom.aa && x1 > s1.1 {
                rasterize_aa_span(
                    target,
                    geom,
                    py,
                    dy_raw,
                    dy2,
                    s1.1,
                    x1,
                    color,
                    effective_opa,
                );
            }
        } else if geom.aa && x1 > s0.1 {
            rasterize_aa_span(
                target,
                geom,
                py,
                dy_raw,
                dy2,
                s0.1,
                x1,
                color,
                effective_opa,
            );
        }
    } else if geom.aa {
        rasterize_aa_span(target, geom, py, dy_raw, dy2, x0, x1, color, effective_opa);
    }
}

#[inline(always)]
fn radial_cov(d2: u64, r_raw: i32, r_solid_sq: u64, r_aa_sq: u64, inv_2r: u32) -> i32 {
    if d2 <= r_solid_sq {
        256
    } else if d2 >= r_aa_sq {
        0
    } else if inv_2r != 0 {
        let diff = r_aa_sq - d2;
        (((diff * u64::from(inv_2r)) >> 32) as i32).min(256)
    } else {
        let dist = (d2 as u32).isqrt() as i32;
        (r_raw + 128 - dist).clamp(0, 256)
    }
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn rasterize_aa_span(
    target: &mut TexturePixelsMut<'_>,
    geom: &ArcGeometry,
    py: i32,
    dy_raw: i32,
    dy2: u64,
    x0: i32,
    x1: i32,
    color: &Color,
    effective_opa: u8,
) {
    if x0 >= x1 {
        return;
    }
    let has_inner = geom.r_in_raw > 0;
    let mut dx_raw = ((((x0 as i64) << 8) + 128) - geom.cx_raw) as i32;
    let (mut s0, step0, mut s1, step1, sector_kind) = match geom.sector {
        SectorMode::FullCircle => (0, 0, 0, 0, 0u8),
        SectorMode::Convex { nx0, ny0, nx1, ny1 } => (
            nx0 * dx_raw + ny0 * dy_raw,
            nx0 << 8,
            nx1 * dx_raw + ny1 * dy_raw,
            nx1 << 8,
            1u8,
        ),
        SectorMode::Reflex { nx0, ny0, nx1, ny1 } => (
            nx0 * dx_raw + ny0 * dy_raw,
            nx0 << 8,
            nx1 * dx_raw + ny1 * dy_raw,
            nx1 << 8,
            2u8,
        ),
    };

    let format = target.format();
    let use_565_direct = target.alpha_mode() == AlphaMode::Opaque
        && matches!(format, ColorFormat::RGB565 | ColorFormat::RGB565Swapped)
        && py >= 0
        && py < i32::from(target.height())
        && x0 >= 0
        && x1 <= i32::from(target.width());
    if use_565_direct {
        let swapped = format == ColorFormat::RGB565Swapped;
        let packed_565 = pack_565(color, swapped);
        let src_le_565 = crate::render::math::rgb565_pack(color.r, color.g, color.b);
        let fast_blend_565 = geom.fast_blend_565;
        let stride = target.stride();
        let pixels = target.bytes_mut();
        let mut off = py as usize * stride + x0 as usize * 2;
        for _px in x0..x1 {
            let d2 = (dx_raw as i64 * dx_raw as i64) as u64 + dy2;
            if d2 < geom.r_out_aa_sq && (!has_inner || d2 > geom.r_in_solid_sq) {
                let cov_out = radial_cov(
                    d2,
                    geom.r_out_raw,
                    geom.r_out_solid_sq,
                    geom.r_out_aa_sq,
                    geom.inv_2r_out,
                );
                let cov_in = if has_inner {
                    radial_cov(
                        d2,
                        geom.r_in_raw,
                        geom.r_in_solid_sq,
                        geom.r_in_aa_sq,
                        geom.inv_2r_in,
                    )
                } else {
                    0
                };
                let cov_radial = (cov_out - cov_in).max(0);
                if cov_radial > 0 {
                    let cov_angle = match sector_kind {
                        0 => 256,
                        1 => {
                            let c0 = ((s0 + 32_768) >> 8).clamp(0, 256);
                            let c1 = ((s1 + 32_768) >> 8).clamp(0, 256);
                            c0.min(c1)
                        }
                        _ => {
                            let c0 = ((s0 + 32_768) >> 8).clamp(0, 256);
                            let c1 = ((s1 + 32_768) >> 8).clamp(0, 256);
                            c0.max(c1)
                        }
                    };
                    if cov_angle > 0 {
                        let cov = (cov_radial * cov_angle + 128) >> 8;
                        let final_opa = if cov >= 256 {
                            effective_opa
                        } else {
                            ((cov * effective_opa as i32 + 128) >> 8) as u8
                        };
                        if final_opa == 255 {
                            pixels[off] = packed_565[0];
                            pixels[off + 1] = packed_565[1];
                        } else if final_opa > 0 {
                            if fast_blend_565 {
                                blend_565_pixel_fast_packed(
                                    &mut pixels[off..off + 2],
                                    src_le_565,
                                    final_opa,
                                    swapped,
                                );
                            } else {
                                blend_565_pixel(
                                    &mut pixels[off..off + 2],
                                    color,
                                    final_opa,
                                    swapped,
                                );
                            }
                        }
                    }
                }
            }
            dx_raw += 256;
            s0 += step0;
            s1 += step1;
            off += 2;
        }
        return;
    }

    for px in x0..x1 {
        let d2 = (dx_raw as i64 * dx_raw as i64) as u64 + dy2;
        if d2 < geom.r_out_aa_sq && (!has_inner || d2 > geom.r_in_solid_sq) {
            let cov_out = radial_cov(
                d2,
                geom.r_out_raw,
                geom.r_out_solid_sq,
                geom.r_out_aa_sq,
                geom.inv_2r_out,
            );
            let cov_in = if has_inner {
                radial_cov(
                    d2,
                    geom.r_in_raw,
                    geom.r_in_solid_sq,
                    geom.r_in_aa_sq,
                    geom.inv_2r_in,
                )
            } else {
                0
            };
            let cov_radial = (cov_out - cov_in).max(0);
            if cov_radial > 0 {
                let cov_angle = match sector_kind {
                    0 => 256,
                    1 => {
                        let c0 = ((s0 + 32_768) >> 8).clamp(0, 256);
                        let c1 = ((s1 + 32_768) >> 8).clamp(0, 256);
                        c0.min(c1)
                    }
                    _ => {
                        let c0 = ((s0 + 32_768) >> 8).clamp(0, 256);
                        let c1 = ((s1 + 32_768) >> 8).clamp(0, 256);
                        c0.max(c1)
                    }
                };
                if cov_angle > 0 {
                    let cov = (cov_radial * cov_angle + 128) >> 8;
                    let final_opa = if cov >= 256 {
                        effective_opa
                    } else {
                        ((cov * effective_opa as i32 + 128) >> 8) as u8
                    };
                    if final_opa > 0 {
                        target.blend_pixel_int(px, py, color, final_opa);
                    }
                }
            }
        }
        dx_raw += 256;
        s0 += step0;
        s1 += step1;
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sw/arc.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../../proofs/kani/render/backends/sw/arc.rs"]
mod kani_proofs;
