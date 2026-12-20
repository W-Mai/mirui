use super::SwRenderer;
use super::rect_fill::fill_axis_aligned;
use crate::render::canvas::Paint;
use crate::render::texture::TexturePixelsMut;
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
}

impl SwRenderer<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_arc_inner(
        &mut self,
        center: Point,
        radius: Fixed,
        start_angle: Fixed,
        end_angle: Fixed,
        clip: &Rect,
        width: Fixed,
        color: &Color,
        opa: u8,
    ) {
        let phys_clip = self.physical_draw_clip(*clip);
        let phys_tf = self.viewport.as_transform();
        self.draw_arc_transformed(
            center,
            radius,
            start_angle,
            end_angle,
            phys_clip,
            &phys_tf,
            width,
            color,
            opa,
        );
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

        if self.scratch.clip_stack.is_empty()
            && phys_tf.m01 == Fixed::ZERO
            && phys_tf.m10 == Fixed::ZERO
            && phys_tf.m00 == phys_tf.m11
            && phys_tf.m00 > Fixed::ZERO
            && let Some(geom) =
                prepare_arc_geometry(center, radius, start_angle, end_angle, phys_tf, width)
        {
            self.rasterize_analytic_arc(&geom, phys_clip, color, effective_opa);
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
        let mut path = core::mem::take(&mut self.scratch.primitive_path);
        path.set_arc(center, radius, start_angle, end_angle);
        let paint = Paint::Color((*color).into());
        self.stroke_commands_transformed(
            path.commands(),
            phys_clip,
            phys_tf,
            width,
            &paint,
            opa,
            crate::render::raster::LineCap::Butt,
            crate::render::raster::LineJoin::Miter,
            Fixed::from_int(4),
            &[],
        );
        self.scratch.primitive_path = path;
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

        let Some(mut target) = super::write_pixels(&mut self.target, &mut self.failure) else {
            return;
        };

        let r_out_aa_sq = geom.r_out_aa_sq;
        let r_out_solid_sq = geom.r_out_solid_sq;
        let has_inner = geom.r_in_raw > 0;
        let r_in_aa_sq = geom.r_in_aa_sq;
        let r_in_solid_sq = geom.r_in_solid_sq;

        const SOLID_Q16: i32 = 32_768;
        const NONZERO_Q16: i32 = -32_512;

        for py in y_min..y_max {
            let dy_raw = ((((py as i64) << 8) + 128) - geom.cy_raw) as i32;
            let dy2 = (dy_raw as i64 * dy_raw as i64) as u64;
            if dy2 >= r_out_aa_sq {
                continue;
            }
            let dx_out_aa = fast_isqrt(r_out_aa_sq - dy2) as i64;
            let mut ox0 = (((geom.cx_raw - dx_out_aa - 128) >> 8) - 1).max(bound_x0 as i64) as i32;
            let mut ox1 = (((geom.cx_raw + dx_out_aa - 128) >> 8) + 2).min(bound_x1 as i64) as i32;
            if ox0 >= ox1 {
                continue;
            }

            // Compute sector x-ranges once per scanline before inner-hole or solid-edge work.
            let sec_solid = match geom.sector {
                SectorMode::FullCircle => Some((ox0, ox1)),
                SectorMode::Convex { nx0, ny0, nx1, ny1 } => {
                    let nz0 =
                        halfplane_x_range(nx0, ny0, dy_raw, geom.cx_raw, NONZERO_Q16, ox0, ox1);
                    let nz1 =
                        halfplane_x_range(nx1, ny1, dy_raw, geom.cx_raw, NONZERO_Q16, ox0, ox1);
                    let (ax0, ax1) = intersect_range(nz0, nz1);
                    if ax0 >= ax1 {
                        continue;
                    }
                    ox0 = ax0;
                    ox1 = ax1;
                    let s0 = halfplane_x_range(nx0, ny0, dy_raw, geom.cx_raw, SOLID_Q16, ox0, ox1);
                    let s1 = halfplane_x_range(nx1, ny1, dy_raw, geom.cx_raw, SOLID_Q16, ox0, ox1);
                    Some(intersect_range(s0, s1))
                }
                SectorMode::Reflex { .. } => None,
            };

            // Guaranteed-solid outer x-range `[sox0, sox1)` where `dist <= r_out - 0.5`.
            let (sox0, sox1) = if r_out_solid_sq > 0 && dy2 <= r_out_solid_sq {
                let dx_solid = fast_isqrt(r_out_solid_sq - dy2) as i64;
                let mut a =
                    ceil_div_256(geom.cx_raw - dx_solid - 128).clamp(ox0 as i64, ox1 as i64) as i32;
                let mut b =
                    (((geom.cx_raw + dx_solid - 128) >> 8) + 1).clamp(a as i64, ox1 as i64) as i32;
                while a < b && !within_radius_sq(a, geom.cx_raw, dy2, r_out_solid_sq) {
                    a += 1;
                }
                while b > a && !within_radius_sq(b - 1, geom.cx_raw, dy2, r_out_solid_sq) {
                    b -= 1;
                }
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
            } else {
                let dx_in_aa = fast_isqrt(r_in_aa_sq - dy2) as i64;
                let mut six0 =
                    ((geom.cx_raw - dx_in_aa - 128) >> 8).clamp(ox0 as i64, ox1 as i64) as i32;
                let mut six1 = (ceil_div_256(geom.cx_raw + dx_in_aa - 128) + 1)
                    .clamp(six0 as i64, ox1 as i64) as i32;
                while six0 > ox0 && !outside_radius_sq(six0 - 1, geom.cx_raw, dy2, r_in_aa_sq) {
                    six0 -= 1;
                }
                while six1 < ox1 && !outside_radius_sq(six1, geom.cx_raw, dy2, r_in_aa_sq) {
                    six1 += 1;
                }

                if r_in_solid_sq > 0 && dy2 < r_in_solid_sq {
                    let dx_hole = fast_isqrt(r_in_solid_sq - dy2) as i64;
                    let mut hx0 = ceil_div_256(geom.cx_raw - dx_hole - 128)
                        .clamp(ox0 as i64, ox1 as i64) as i32;
                    let mut hx1 = (((geom.cx_raw + dx_hole - 128) >> 8) + 1)
                        .clamp(hx0 as i64, ox1 as i64) as i32;
                    while hx0 < hx1 && !within_radius_sq(hx0, geom.cx_raw, dy2, r_in_solid_sq) {
                        hx0 += 1;
                    }
                    while hx1 > hx0 && !within_radius_sq(hx1 - 1, geom.cx_raw, dy2, r_in_solid_sq) {
                        hx1 -= 1;
                    }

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

fn prepare_arc_geometry(
    center: Point,
    radius: Fixed,
    start_angle: Fixed,
    end_angle: Fixed,
    phys_tf: &Transform,
    width: Fixed,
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

    let r_out_aa = r_out_raw + 128;
    let r_out_solid = (r_out_raw - 128).max(0);
    let r_in_aa = if r_in_raw > 0 { r_in_raw + 128 } else { 0 };
    let r_in_solid = if r_in_raw > 0 {
        (r_in_raw - 128).max(0)
    } else {
        0
    };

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

    Some(ArcGeometry {
        cx_raw: cx.to_bits() as i64,
        cy_raw: cy.to_bits() as i64,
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
    })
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
            fill_axis_aligned(target, sx0, py, sx1, py + 1, color, effective_opa);
            if sx0 > x0 {
                rasterize_aa_span(target, geom, py, dy_raw, dy2, x0, sx0, color, effective_opa);
            }
            if x1 > sx1 {
                rasterize_aa_span(target, geom, py, dy_raw, dy2, sx1, x1, color, effective_opa);
            }
        } else {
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

#[cold]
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
    const SOLID_Q16: i32 = 32_768;
    let SectorMode::Reflex { nx0, ny0, nx1, ny1 } = geom.sector else {
        return;
    };
    let sr0 = solid_r0.clamp(x0, x1);
    let sr1 = solid_r1.clamp(sr0, x1);
    if sr1 <= sr0 {
        rasterize_aa_span(target, geom, py, dy_raw, dy2, x0, x1, color, effective_opa);
        return;
    }
    let h0 = halfplane_x_range(nx0, ny0, dy_raw, geom.cx_raw, SOLID_Q16, sr0, sr1);
    let h1 = halfplane_x_range(nx1, ny1, dy_raw, geom.cx_raw, SOLID_Q16, sr0, sr1);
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
        if s0.0 > x0 {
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
        fill_axis_aligned(target, s0.0, py, s0.1, py + 1, color, effective_opa);
        if s1.1 > s1.0 {
            if s1.0 > s0.1 {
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
            fill_axis_aligned(target, s1.0, py, s1.1, py + 1, color, effective_opa);
            if x1 > s1.1 {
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
        } else if x1 > s0.1 {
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
    } else {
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
        let diff = (r_aa_sq - d2) as u32;
        ((((diff as u64) * (inv_2r as u64)) >> 32) as i32).min(256)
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
mod tests {
    use super::*;
    use crate::render::canvas::Canvas;
    use crate::render::path::Path;
    use crate::render::raster::FillRule;
    use crate::render::texture::{AlphaMode, ColorFormat, Texture};

    fn render_reference_analytic(
        w: u16,
        h: u16,
        format: ColorFormat,
        alpha_mode: AlphaMode,
        geom: &ArcGeometry,
        clip: Rect,
        color: &Color,
        effective_opa: u8,
    ) -> alloc::vec::Vec<u8> {
        let mut tex = Texture::owned(w, h, format).unwrap();
        tex.alpha_mode = alpha_mode;
        let bg = Color::rgba(16, 24, 36, 255);
        if format == ColorFormat::RGBA8888 && alpha_mode == AlphaMode::Blend {
            tex.pixels_mut().unwrap().bytes_mut().fill(0);
        } else {
            let mut pixels = tex.pixels_mut().unwrap();
            fill_axis_aligned(&mut pixels, 0, 0, i32::from(w), i32::from(h), &bg, 255);
        }
        let screen = Rect::new(0, 0, w, h);
        if let Some(clip_rect) = clip.intersect(&screen) {
            let (x0, y0, x1, y1) = clip_rect.pixel_bounds();
            let mut pixels = tex.pixels_mut().unwrap();
            for py in y0..y1 {
                let dy_raw64 = (((py as i64) << 8) + 128) - geom.cy_raw;
                let dy2 = (dy_raw64 * dy_raw64) as u64;
                if dy2 >= geom.r_out_aa_sq {
                    continue;
                }
                rasterize_aa_span(
                    &mut pixels,
                    geom,
                    py,
                    dy_raw64 as i32,
                    dy2,
                    x0,
                    x1,
                    color,
                    effective_opa,
                );
            }
        }
        tex.read_pixels().unwrap().bytes().to_vec()
    }

    #[test]
    fn span_accelerated_arc_is_bit_exact_with_analytic_reference_across_boundary_cases() {
        let cases: &[(&str, Point, f32, f32, f32, f32, u8)] = &[
            (
                "quadrant_90",
                Point::new(32, 32),
                20.0,
                270.0,
                360.0,
                6.0,
                255,
            ),
            (
                "slanted_convex",
                Point::new(32, 32),
                18.0,
                23.0,
                137.0,
                5.0,
                220,
            ),
            (
                "semicircle_180",
                Point::new(32, 32),
                18.0,
                45.0,
                225.0,
                6.0,
                255,
            ),
            ("reflex_270", Point::new(32, 32), 20.0, 0.0, 270.0, 8.0, 255),
            (
                "reflex_350_wrap",
                Point::new(32, 32),
                20.0,
                300.0,
                650.0,
                6.0,
                200,
            ),
            (
                "negative_sweep",
                Point::new(32, 32),
                18.0,
                90.0,
                -45.0,
                6.0,
                255,
            ),
            (
                "wrap_300_to_90",
                Point::new(32, 32),
                18.0,
                300.0,
                90.0,
                4.0,
                255,
            ),
            (
                "full_circle_360",
                Point::new(32, 32),
                18.0,
                0.0,
                360.0,
                6.0,
                255,
            ),
            (
                "full_circle_over_360",
                Point::new(32, 32),
                16.0,
                45.0,
                -400.0,
                5.0,
                180,
            ),
            (
                "solid_sector_w_eq_2r",
                Point::new(32, 32),
                12.0,
                315.0,
                405.0,
                24.0,
                255,
            ),
            (
                "solid_disk_w_eq_2r",
                Point::new(32, 32),
                12.0,
                0.0,
                360.0,
                24.0,
                255,
            ),
            ("thin_1px", Point::new(32, 32), 18.0, 15.0, 165.0, 1.0, 255),
            (
                "thin_subpx",
                Point::new(32, 32),
                18.0,
                30.0,
                260.0,
                0.5,
                255,
            ),
            (
                "subpixel_center",
                Point {
                    x: Fixed::from_f32(31.35),
                    y: Fixed::from_f32(32.65),
                },
                17.5,
                10.0,
                310.0,
                5.5,
                210,
            ),
        ];

        let clip = Rect::new(4, 6, 56, 52);
        let color = Color::rgba(235, 140, 48, 220);

        for (format, alpha_mode) in [
            (ColorFormat::RGBA8888, AlphaMode::Opaque),
            (ColorFormat::RGBA8888, AlphaMode::Blend),
            (ColorFormat::RGB565, AlphaMode::Opaque),
        ] {
            for &(name, center, r, start, end, width, opa) in cases {
                let mut tex = Texture::owned(64, 64, format).unwrap();
                tex.alpha_mode = alpha_mode;
                if format == ColorFormat::RGBA8888 && alpha_mode == AlphaMode::Blend {
                    tex.pixels_mut().unwrap().bytes_mut().fill(0);
                } else {
                    let bg = Color::rgba(16, 24, 36, 255);
                    let mut pixels = tex.pixels_mut().unwrap();
                    fill_axis_aligned(&mut pixels, 0, 0, 64, 64, &bg, 255);
                }
                let mut sw = SwRenderer::new(tex);
                let allocs = crate::test_support::tracked_allocations(|| {
                    sw.draw_arc(
                        center,
                        Fixed::from_f32(r),
                        Fixed::from_f32(start),
                        Fixed::from_f32(end),
                        &clip,
                        Fixed::from_f32(width),
                        &color,
                        opa,
                    );
                });
                assert_eq!(allocs, 0, "analytic arc allocated on cold case {name}");

                let geom = prepare_arc_geometry(
                    center,
                    Fixed::from_f32(r),
                    Fixed::from_f32(start),
                    Fixed::from_f32(end),
                    &Transform::IDENTITY,
                    Fixed::from_f32(width),
                )
                .expect("case must use analytic geometry");
                let effective_opa = ((color.a as u16 * opa as u16) / 255) as u8;
                let expected = render_reference_analytic(
                    64,
                    64,
                    format,
                    alpha_mode,
                    &geom,
                    clip,
                    &color,
                    effective_opa,
                );
                assert_eq!(
                    sw.target.read_pixels().unwrap().bytes(),
                    expected.as_slice(),
                    "span vs pixel mismatch on {name} ({format:?}, {alpha_mode:?})"
                );
            }
        }
    }

    #[test]
    fn clip_mask_and_non_uniform_scale_and_overwide_arc_fall_back_cleanly() {
        let color = Color::rgb(90, 210, 140);
        let clip = Rect::new(0, 0, 64, 64);

        // 1. Active clip_stack must fall back to path stroke and respect the clip mask.
        let mut sw = SwRenderer::new(Texture::owned(64, 64, ColorFormat::RGBA8888).unwrap());
        let mask_path = Path::rounded_rect(
            Fixed::from_int(32),
            Fixed::ZERO,
            Fixed::from_int(32),
            Fixed::from_int(64),
            Fixed::ZERO,
        );
        sw.push_clip(&mask_path, &Transform::IDENTITY, FillRule::NonZero);
        sw.draw_arc(
            Point::new(32, 32),
            Fixed::from_int(20),
            Fixed::ZERO,
            Fixed::from_int(360),
            &clip,
            Fixed::from_int(6),
            &color,
            255,
        );
        sw.pop_clip();
        let pixels = sw.target.read_pixels().unwrap();
        let bytes = pixels.bytes();
        // Left half (x < 32) must stay completely untouched by the masked arc.
        for py in 0..64usize {
            for px in 0..32usize {
                let off = (py * 64 + px) * 4;
                assert_eq!(
                    bytes[off..off + 4],
                    [0, 0, 0, 0],
                    "clip mask leaked at ({px},{py})"
                );
            }
        }

        // 2. Non-uniform scale must match explicit path fallback bit-for-bit.
        let mut actual = SwRenderer::new(Texture::owned(64, 64, ColorFormat::RGBA8888).unwrap());
        let mut expected = SwRenderer::new(Texture::owned(64, 64, ColorFormat::RGBA8888).unwrap());
        let tf = Transform::scale(Fixed::from_f32(1.5), Fixed::from_f32(0.75));
        actual.draw_arc_transformed(
            Point::new(20, 32),
            Fixed::from_int(12),
            Fixed::from_int(15),
            Fixed::from_int(200),
            clip,
            &tf,
            Fixed::from_int(4),
            &color,
            255,
        );
        expected.draw_arc_path_fallback(
            Point::new(20, 32),
            Fixed::from_int(12),
            Fixed::from_int(15),
            Fixed::from_int(200),
            clip,
            &tf,
            Fixed::from_int(4),
            &color,
            255,
        );
        assert_eq!(
            actual.target.read_pixels().unwrap().bytes(),
            expected.target.read_pixels().unwrap().bytes()
        );

        // 3. Over-wide stroke (width > 2 * radius) falls back cleanly without panicking.
        let mut wide = SwRenderer::new(Texture::owned(64, 64, ColorFormat::RGBA8888).unwrap());
        wide.draw_arc(
            Point::new(32, 32),
            Fixed::from_int(8),
            Fixed::from_int(20),
            Fixed::from_int(140),
            &clip,
            Fixed::from_int(22),
            &color,
            255,
        );
        assert!(
            wide.target
                .read_pixels()
                .unwrap()
                .bytes()
                .iter()
                .any(|&b| b != 0)
        );
    }
}
