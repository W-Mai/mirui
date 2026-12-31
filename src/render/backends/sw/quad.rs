use crate::types::{Color, Fixed, Fixed64, Point, Rect};

use crate::render::command::CompositeMode;
use crate::render::texture::{TexturePixels, TexturePixelsMut};

#[cfg(feature = "perf")]
use super::perf::quad_perf;

pub fn quad_bbox(q: &[Point; 4]) -> Rect {
    Rect::bounding_quad(q)
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn blit_quad(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    src_rect: Rect,
    q: &[Point; 4],
    phys_clip: Rect,
    local_size: Point,
    radius: Fixed,
    opa: u8,
    composite: CompositeMode,
    clip_mask: Option<&[u8]>,
) {
    blit_quad_with_origin(
        dst,
        src,
        src_rect,
        q,
        phys_clip,
        local_size,
        radius,
        opa,
        composite,
        clip_mask,
        false,
        (0, 0),
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn blit_quad_with_origin(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    src_rect: Rect,
    q: &[Point; 4],
    phys_clip: Rect,
    local_size: Point,
    radius: Fixed,
    opa: u8,
    composite: CompositeMode,
    clip_mask: Option<&[u8]>,
    fast_blend_565: bool,
    origin: (u16, u16),
) {
    if opa == 0 || local_size.x <= Fixed::ZERO || local_size.y <= Fixed::ZERO {
        return;
    }
    use super::quad_aa::{EdgeRowState, prepare_quad_edges, shoelace_signed_area2};
    use crate::types::Transform3D;
    let area2 = shoelace_signed_area2(q);
    if area2 == 0 {
        return;
    }
    let cw = area2 > 0;
    let edges = prepare_quad_edges(q, cw);
    let radius = radius
        .max(Fixed::ZERO)
        .min(local_size.x / 2)
        .min(local_size.y / 2);
    let (raw_sx0, raw_sy0, raw_sx1, raw_sy1) = src_rect.pixel_bounds();
    let sx0 = raw_sx0.max(0);
    let sy0 = raw_sy0.max(0);
    let sx1 = raw_sx1.min(src.width() as i32);
    let sy1 = raw_sy1.min(src.height() as i32);
    let sw = sx1 - sx0;
    let sh = sy1 - sy0;
    if sw <= 0 || sh <= 0 {
        return;
    }
    let unit_src = Rect::new(0, 0, sw, sh);
    let Some(forward) = Transform3D::from_quad(unit_src, q) else {
        return;
    };
    let Some(inverse) = forward.inverse() else {
        return;
    };
    let bbox = quad_bbox(q);
    let fractional_axis_rect = (!bbox.is_aligned()
        && ((q[0].y == q[1].y && q[1].x == q[2].x && q[2].y == q[3].y && q[3].x == q[0].x)
            || (q[0].x == q[1].x && q[1].y == q[2].y && q[2].x == q[3].x && q[3].y == q[0].y)))
        .then_some(bbox);
    let ox = i32::from(origin.0);
    let oy = i32::from(origin.1);
    let Some(area) = bbox.intersect(&phys_clip) else {
        return;
    };
    let screen = Rect::new(ox, oy, i32::from(dst.width()), i32::from(dst.height()));
    let Some(area) = area.intersect(&screen) else {
        return;
    };
    let (px_x0, px_y0, px_x1, px_y1) = area.pixel_bounds();
    let local_scale_x = Fixed64::from_fixed(local_size.x) / Fixed64::from_int(i64::from(sw));
    let local_scale_y = Fixed64::from_fixed(local_size.y) / Fixed64::from_int(i64::from(sh));
    let half = Fixed64::from_ratio(1, 2);

    let is_affine = inverse.m20 == Fixed64::ZERO && inverse.m21 == Fixed64::ZERO;
    let affine_mode = if !is_affine {
        BlitAffine::Projective
    } else if inverse.m22 == Fixed64::ONE {
        BlitAffine::UnitW
    } else if inverse.m22.is_positive() {
        BlitAffine::HoistedInvW(Fixed64::ONE / inverse.m22)
    } else {
        BlitAffine::Degenerate
    };
    let can_fast_affine = matches!(affine_mode, BlitAffine::UnitW | BlitAffine::HoistedInvW(_))
        && radius == Fixed::ZERO
        && clip_mask.is_none()
        && composite == CompositeMode::SourceOver
        && dst.alpha_mode() == crate::render::texture::AlphaMode::Opaque;
    let can_fast_projective = matches!(affine_mode, BlitAffine::Projective)
        && clip_mask.is_none()
        && composite == CompositeMode::SourceOver
        && dst.alpha_mode() == crate::render::texture::AlphaMode::Opaque;
    let can_fast_interior = can_fast_affine || can_fast_projective;
    let frac_interior_bounds = fractional_axis_rect.map(|rect| {
        (
            rect.x.ceil().to_int(),
            (rect.x + rect.w).floor().to_int(),
            rect.y.ceil().to_int(),
            (rect.y + rect.h).floor().to_int(),
        )
    });

    for py in px_y0..px_y1 {
        let py_f = Fixed::from_int(py) + Fixed::HALF;
        let span = fractional_axis_rect
            .map(|rect| (rect.x, rect.x + rect.w))
            .or_else(|| quad_row_span(q, py_f));
        let Some((x_l, x_r)) = span else {
            continue;
        };
        let x_l_px = x_l.to_int().max(px_x0);
        let x_r_px = x_r.ceil().to_int().min(px_x1);
        if x_r_px <= x_l_px {
            continue;
        }
        #[cfg(feature = "perf")]
        unsafe {
            quad_perf::BLIT_PIXELS_SCANNED += (x_r_px - x_l_px) as u64;
        }
        if matches!(affine_mode, BlitAffine::Degenerate) {
            continue;
        }
        let x0_f = Fixed64::from_fixed(Fixed::from_int(x_l_px)) + half;
        let y0_f = Fixed64::from_fixed(py_f);
        let mut big_x = inverse.m00 * x0_f + inverse.m01 * y0_f + inverse.m02;
        let mut big_y = inverse.m10 * x0_f + inverse.m11 * y0_f + inverse.m12;
        let mut w = if is_affine {
            inverse.m22
        } else {
            inverse.m20 * x0_f + inverse.m21 * y0_f + inverse.m22
        };
        let mut cx = Fixed::from_int(x_l_px) + Fixed::HALF;
        let mut row = EdgeRowState::new(&edges, cx, py_f);

        if can_fast_interior {
            let (int_x0, int_x1) = if let Some((fx0, fx1, fy0, fy1)) = frac_interior_bounds {
                if py >= fy0 && py < fy1 {
                    let ix0 = fx0.clamp(x_l_px, x_r_px);
                    let ix1 = fx1.clamp(ix0, x_r_px);
                    (ix0, ix1)
                } else {
                    (x_l_px, x_l_px)
                }
            } else {
                row.interior_span(&edges, x_l_px, x_r_px)
            };
            if int_x1 > int_x0 {
                blit_quad_edge_pixels(
                    dst,
                    src,
                    &edges,
                    &mut row,
                    &mut cx,
                    py,
                    py_f,
                    x_l_px..int_x0,
                    sx0,
                    sy0,
                    sw,
                    sh,
                    local_size,
                    local_scale_x,
                    local_scale_y,
                    radius,
                    opa,
                    composite,
                    clip_mask,
                    fractional_axis_rect,
                    &inverse,
                    affine_mode,
                    &mut big_x,
                    &mut big_y,
                    &mut w,
                    ox,
                    oy,
                );
                if can_fast_affine {
                    blit_quad_interior_span(
                        dst,
                        src,
                        sx0,
                        sy0,
                        sw,
                        sh,
                        py,
                        int_x0,
                        int_x1,
                        &mut big_x,
                        &mut big_y,
                        inverse.m00,
                        inverse.m10,
                        affine_mode,
                        fractional_axis_rect.is_some(),
                        opa,
                        fast_blend_565,
                        ox,
                        oy,
                    );
                } else {
                    blit_quad_projective_interior_span(
                        dst,
                        src,
                        sx0,
                        sy0,
                        sw,
                        sh,
                        local_size,
                        local_scale_x,
                        local_scale_y,
                        radius,
                        py,
                        int_x0,
                        int_x1,
                        &mut big_x,
                        &mut big_y,
                        &mut w,
                        inverse.m00,
                        inverse.m10,
                        inverse.m20,
                        opa,
                        fast_blend_565,
                        ox,
                        oy,
                    );
                }
                let inner_len = int_x1 - int_x0;
                row.advance(&edges, inner_len);
                cx += Fixed::from_int(inner_len);
                blit_quad_edge_pixels(
                    dst,
                    src,
                    &edges,
                    &mut row,
                    &mut cx,
                    py,
                    py_f,
                    int_x1..x_r_px,
                    sx0,
                    sy0,
                    sw,
                    sh,
                    local_size,
                    local_scale_x,
                    local_scale_y,
                    radius,
                    opa,
                    composite,
                    clip_mask,
                    fractional_axis_rect,
                    &inverse,
                    affine_mode,
                    &mut big_x,
                    &mut big_y,
                    &mut w,
                    ox,
                    oy,
                );
                continue;
            }
        }

        blit_quad_edge_pixels(
            dst,
            src,
            &edges,
            &mut row,
            &mut cx,
            py,
            py_f,
            x_l_px..x_r_px,
            sx0,
            sy0,
            sw,
            sh,
            local_size,
            local_scale_x,
            local_scale_y,
            radius,
            opa,
            composite,
            clip_mask,
            fractional_axis_rect,
            &inverse,
            affine_mode,
            &mut big_x,
            &mut big_y,
            &mut w,
            ox,
            oy,
        );
    }
}

#[derive(Clone, Copy)]
pub(super) enum BlitAffine {
    UnitW,
    HoistedInvW(Fixed64),
    Projective,
    Degenerate,
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn blit_quad_edge_pixels(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    edges: &[super::quad_aa::PreparedEdge; 4],
    row: &mut super::quad_aa::EdgeRowState,
    cx: &mut Fixed,
    py: i32,
    py_f: Fixed,
    px_range: core::ops::Range<i32>,
    sx0: i32,
    sy0: i32,
    sw: i32,
    sh: i32,
    local_size: Point,
    local_scale_x: Fixed64,
    local_scale_y: Fixed64,
    radius: Fixed,
    opa: u8,
    composite: CompositeMode,
    clip_mask: Option<&[u8]>,
    fractional_axis_rect: Option<Rect>,
    inverse: &crate::types::Transform3D,
    affine_mode: BlitAffine,
    big_x: &mut Fixed64,
    big_y: &mut Fixed64,
    w: &mut Fixed64,
    ox: i32,
    oy: i32,
) {
    let one = Fixed::ONE;
    for px in px_range {
        let edge_cx = *cx;
        *cx += one;
        if w.is_positive() {
            let edge_cov = if let Some(rect) = fractional_axis_rect {
                super::rect_fill::rect_pixel_coverage(rect, px, py)
            } else {
                super::quad_aa::quad_pixel_coverage_row(edges, None, edge_cx, py_f, row)
            };
            if edge_cov != Fixed::ZERO {
                let (source_x, source_y) = match affine_mode {
                    BlitAffine::UnitW => (*big_x, *big_y),
                    BlitAffine::HoistedInvW(inv_w) => (*big_x * inv_w, *big_y * inv_w),
                    BlitAffine::Projective => {
                        let inv_w = Fixed64::ONE / *w;
                        (*big_x * inv_w, *big_y * inv_w)
                    }
                    BlitAffine::Degenerate => unreachable!(),
                };
                let mut sx = source_x.to_fixed().to_int();
                let mut sy = source_y.to_fixed().to_int();
                if fractional_axis_rect.is_some() {
                    sx = sx.clamp(0, sw - 1);
                    sy = sy.clamp(0, sh - 1);
                }
                if sx >= 0 && sx < sw && sy >= 0 && sy < sh {
                    let corner_cov = if radius > Fixed::ZERO {
                        super::rect_fill::rounded_rect_coverage(
                            (source_x * local_scale_x).to_fixed() - Fixed::HALF,
                            (source_y * local_scale_y).to_fixed() - Fixed::HALF,
                            local_size.x,
                            local_size.y,
                            radius,
                        )
                    } else {
                        Fixed::ONE
                    };
                    let coverage = edge_cov * corner_cov;
                    if coverage != Fixed::ZERO {
                        let c = src.get_pixel(sx0 + sx, sy0 + sy);
                        if c.a != 0 {
                            #[cfg(feature = "perf")]
                            quad_perf::inc_blit_pixel_drawn();
                            let alpha = if opa == 255 {
                                c.a
                            } else {
                                ((u16::from(c.a) * u16::from(opa) + 127) / 255) as u8
                            };
                            let src_alpha = if coverage == Fixed::ONE {
                                alpha
                            } else {
                                (Fixed::from_int(i32::from(alpha)) * coverage).to_int() as u8
                            };
                            let lx = px - ox;
                            let ly = py - oy;
                            let src_alpha =
                                masked_opacity(src_alpha, clip_mask, dst.width(), lx, ly);
                            if src_alpha > 0 {
                                dst.composite_pixel_int(lx, ly, &c, src_alpha, composite);
                            }
                        }
                    }
                }
            }
        }
        row.step(edges);
        *big_x += inverse.m00;
        *big_y += inverse.m10;
        if matches!(affine_mode, BlitAffine::Projective) {
            *w += inverse.m20;
        }
    }
}

/// Exact bit-equivalent Q32.32 row stepper for affine quads (`UnitW` or
/// `HoistedInvW`). Multiplying `big_x`/`step_x` by `inv_w` ONCE per row in
/// `i128` yields exact Q32.32 values with zero truncation drift, eliminating
/// per-pixel 128-bit multiplies inside `blit_quad_interior_span`.
#[derive(Clone, Copy)]
pub(super) enum AffineRowStepper {
    FastQ32 {
        nx: i64,
        ny: i64,
        step_nx: i64,
        step_ny: i64,
    },
    Wide {
        bx: Fixed64,
        by: Fixed64,
        step_x: Fixed64,
        step_y: Fixed64,
        affine_mode: BlitAffine,
    },
}

impl AffineRowStepper {
    #[inline]
    pub(super) fn new(
        bx: Fixed64,
        by: Fixed64,
        step_x: Fixed64,
        step_y: Fixed64,
        affine_mode: BlitAffine,
        count: usize,
    ) -> Self {
        let (x0, dx, y0, dy) = match affine_mode {
            BlitAffine::UnitW => (
                i128::from(bx.to_bits()) << 16,
                i128::from(step_x.to_bits()) << 16,
                i128::from(by.to_bits()) << 16,
                i128::from(step_y.to_bits()) << 16,
            ),
            BlitAffine::HoistedInvW(inv_w) => {
                let w = i128::from(inv_w.to_bits());
                (
                    i128::from(bx.to_bits()) * w,
                    i128::from(step_x.to_bits()) * w,
                    i128::from(by.to_bits()) * w,
                    i128::from(step_y.to_bits()) * w,
                )
            }
            BlitAffine::Projective | BlitAffine::Degenerate => unreachable!(),
        };
        let n = count as i128;
        let x_end = x0 + dx * n;
        let y_end = y0 + dy * n;
        if let (Ok(nx), Ok(step_nx), Ok(_), Ok(ny), Ok(step_ny), Ok(_)) = (
            i64::try_from(x0),
            i64::try_from(dx),
            i64::try_from(x_end),
            i64::try_from(y0),
            i64::try_from(dy),
            i64::try_from(y_end),
        ) {
            Self::FastQ32 {
                nx,
                ny,
                step_nx,
                step_ny,
            }
        } else {
            Self::Wide {
                bx,
                by,
                step_x,
                step_y,
                affine_mode,
            }
        }
    }

    #[inline(always)]
    pub(super) fn next_coords(
        &mut self,
        sw: i32,
        sh: i32,
        clamp_coords: bool,
    ) -> Option<(i32, i32)> {
        match self {
            Self::FastQ32 {
                nx,
                ny,
                step_nx,
                step_ny,
            } => {
                let sx = (*nx >> 32) as i32;
                let sy = (*ny >> 32) as i32;
                *nx = nx.wrapping_add(*step_nx);
                *ny = ny.wrapping_add(*step_ny);
                if clamp_coords {
                    Some((sx.clamp(0, sw - 1), sy.clamp(0, sh - 1)))
                } else if sx >= 0 && sx < sw && sy >= 0 && sy < sh {
                    Some((sx, sy))
                } else {
                    None
                }
            }
            Self::Wide {
                bx,
                by,
                step_x,
                step_y,
                affine_mode,
            } => {
                // Keep wide i128 coordinates before bounds-checking/clamping so extreme
                // coordinates never wrap modulo 2^32 or overflow `Fixed64::mul`.
                let (sx_wide, sy_wide) = match *affine_mode {
                    BlitAffine::UnitW => (
                        i128::from(bx.to_bits() >> 16),
                        i128::from(by.to_bits() >> 16),
                    ),
                    BlitAffine::HoistedInvW(inv_w) => {
                        let w = i128::from(inv_w.to_bits());
                        (
                            (i128::from(bx.to_bits()) * w) >> 32,
                            (i128::from(by.to_bits()) * w) >> 32,
                        )
                    }
                    BlitAffine::Projective | BlitAffine::Degenerate => unreachable!(),
                };
                *bx = Fixed64::from_bits(bx.to_bits().saturating_add(step_x.to_bits()));
                *by = Fixed64::from_bits(by.to_bits().saturating_add(step_y.to_bits()));
                let sw_wide = i128::from(sw);
                let sh_wide = i128::from(sh);
                if clamp_coords {
                    Some((
                        sx_wide.clamp(0, sw_wide - 1) as i32,
                        sy_wide.clamp(0, sh_wide - 1) as i32,
                    ))
                } else if sx_wide >= 0 && sx_wide < sw_wide && sy_wide >= 0 && sy_wide < sh_wide {
                    Some((sx_wide as i32, sy_wide as i32))
                } else {
                    None
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn blit_quad_interior_span(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    sw: i32,
    sh: i32,
    py: i32,
    int_x0: i32,
    int_x1: i32,
    big_x: &mut Fixed64,
    big_y: &mut Fixed64,
    step_x: Fixed64,
    step_y: Fixed64,
    affine_mode: BlitAffine,
    clamp_coords: bool,
    opa: u8,
    fast_blend_565: bool,
    ox: i32,
    oy: i32,
) {
    use crate::render::texture::pixels::{
        blend_565_pixel, blend_565_pixel_fast, blend_565_pixel_fast_packed, pack_565,
    };
    use crate::render::texture::{AlphaMode, ColorFormat};

    let dst_fmt = dst.format();
    let src_fmt = src.direct_format();
    let count = (int_x1 - int_x0) as usize;
    let local_y = (py - oy) as usize;
    let local_x0 = (int_x0 - ox) as usize;
    let mut stepper = AffineRowStepper::new(*big_x, *big_y, step_x, step_y, affine_mode, count);

    match (src_fmt, dst_fmt) {
        (Some(ColorFormat::RGB565Swapped), ColorFormat::RGB565Swapped)
        | (Some(ColorFormat::RGB565), ColorFormat::RGB565)
            if opa == 255 =>
        {
            let src_stride = src.stride();
            let src_bytes = src.bytes();
            let dst_off = local_y * dst.stride() + local_x0 * 2;
            let dst_row = &mut dst.bytes_mut()[dst_off..dst_off + count * 2];
            for dst_px in dst_row.chunks_exact_mut(2) {
                if let Some((sx, sy)) = stepper.next_coords(sw, sh, clamp_coords) {
                    #[cfg(feature = "perf")]
                    quad_perf::inc_blit_pixel_drawn();
                    let so = (sy0 + sy) as usize * src_stride + (sx0 + sx) as usize * 2;
                    dst_px[0] = src_bytes[so];
                    dst_px[1] = src_bytes[so + 1];
                }
            }
        }
        (Some(ColorFormat::RGB565Swapped), ColorFormat::RGB565Swapped)
        | (Some(ColorFormat::RGB565), ColorFormat::RGB565) => {
            let swapped = dst_fmt == ColorFormat::RGB565Swapped;
            let src_stride = src.stride();
            let src_bytes = src.bytes();
            let dst_off = local_y * dst.stride() + local_x0 * 2;
            let dst_row = &mut dst.bytes_mut()[dst_off..dst_off + count * 2];
            for dst_px in dst_row.chunks_exact_mut(2) {
                if let Some((sx, sy)) = stepper.next_coords(sw, sh, clamp_coords) {
                    #[cfg(feature = "perf")]
                    quad_perf::inc_blit_pixel_drawn();
                    let so = (sy0 + sy) as usize * src_stride + (sx0 + sx) as usize * 2;
                    let raw = if swapped {
                        u16::from_be_bytes([src_bytes[so], src_bytes[so + 1]])
                    } else {
                        u16::from_le_bytes([src_bytes[so], src_bytes[so + 1]])
                    };
                    if fast_blend_565 {
                        blend_565_pixel_fast_packed(dst_px, raw, opa, swapped);
                    } else {
                        let (r, g, b) = crate::render::math::rgb565_unpack(raw);
                        blend_565_pixel(dst_px, &Color::rgb(r, g, b), opa, swapped);
                    }
                }
            }
        }
        (Some(ColorFormat::RGBA8888), ColorFormat::RGB565 | ColorFormat::RGB565Swapped) => {
            let swapped = dst_fmt == ColorFormat::RGB565Swapped;
            let src_stride = src.stride();
            let src_bytes = src.bytes();
            let dst_off = local_y * dst.stride() + local_x0 * 2;
            let dst_row = &mut dst.bytes_mut()[dst_off..dst_off + count * 2];
            for dst_px in dst_row.chunks_exact_mut(2) {
                if let Some((sx, sy)) = stepper.next_coords(sw, sh, clamp_coords) {
                    let so = (sy0 + sy) as usize * src_stride + (sx0 + sx) as usize * 4;
                    let a = src_bytes[so + 3];
                    if a != 0 {
                        #[cfg(feature = "perf")]
                        quad_perf::inc_blit_pixel_drawn();
                        let eff_a = if a == 255 {
                            opa
                        } else if opa == 255 {
                            a
                        } else {
                            ((u16::from(a) * u16::from(opa) + 127) / 255) as u8
                        };
                        if eff_a == 255 {
                            let packed = pack_565(
                                &Color::rgb(src_bytes[so], src_bytes[so + 1], src_bytes[so + 2]),
                                swapped,
                            );
                            dst_px[0] = packed[0];
                            dst_px[1] = packed[1];
                        } else if eff_a > 0 {
                            let c = Color::rgb(src_bytes[so], src_bytes[so + 1], src_bytes[so + 2]);
                            if fast_blend_565 {
                                blend_565_pixel_fast(dst_px, &c, eff_a, swapped);
                            } else {
                                blend_565_pixel(dst_px, &c, eff_a, swapped);
                            }
                        }
                    }
                }
            }
        }
        (Some(ColorFormat::RGBA8888), ColorFormat::RGBA8888) => {
            let src_stride = src.stride();
            let src_bytes = src.bytes();
            let dst_off = local_y * dst.stride() + local_x0 * 4;
            let dst_row = &mut dst.bytes_mut()[dst_off..dst_off + count * 4];
            for dst_px in dst_row.chunks_exact_mut(4) {
                if let Some((sx, sy)) = stepper.next_coords(sw, sh, clamp_coords) {
                    let so = (sy0 + sy) as usize * src_stride + (sx0 + sx) as usize * 4;
                    let a = src_bytes[so + 3];
                    if a != 0 {
                        #[cfg(feature = "perf")]
                        quad_perf::inc_blit_pixel_drawn();
                        let eff_a = if a == 255 {
                            opa
                        } else if opa == 255 {
                            a
                        } else {
                            ((u16::from(a) * u16::from(opa) + 127) / 255) as u8
                        };
                        if eff_a == 255 {
                            dst_px[0] = src_bytes[so];
                            dst_px[1] = src_bytes[so + 1];
                            dst_px[2] = src_bytes[so + 2];
                            dst_px[3] = 255;
                        } else if eff_a > 0 {
                            let c =
                                Color::rgba(src_bytes[so], src_bytes[so + 1], src_bytes[so + 2], a);
                            ColorFormat::RGBA8888.blend_pixel(
                                dst_px,
                                0,
                                &c,
                                eff_a,
                                AlphaMode::Opaque,
                            );
                        }
                    }
                }
            }
        }
        _ => {
            let ly = py - oy;
            for px in int_x0..int_x1 {
                if let Some((sx, sy)) = stepper.next_coords(sw, sh, clamp_coords) {
                    let c = src.get_pixel(sx0 + sx, sy0 + sy);
                    if c.a != 0 {
                        #[cfg(feature = "perf")]
                        quad_perf::inc_blit_pixel_drawn();
                        let eff_a = if c.a == 255 {
                            opa
                        } else if opa == 255 {
                            c.a
                        } else {
                            ((u16::from(c.a) * u16::from(opa) + 127) / 255) as u8
                        };
                        if eff_a > 0 {
                            dst.composite_pixel_int(
                                px - ox,
                                ly,
                                &c,
                                eff_a,
                                CompositeMode::SourceOver,
                            );
                        }
                    }
                }
            }
        }
    }

    *big_x = Fixed64::from_bits(
        big_x
            .to_bits()
            .saturating_add(step_x.to_bits().saturating_mul(count as i64)),
    );
    *big_y = Fixed64::from_bits(
        big_y
            .to_bits()
            .saturating_add(step_y.to_bits().saturating_mul(count as i64)),
    );
}

#[inline]
fn project_uv_q32(bx: Fixed64, by: Fixed64, w: Fixed64) -> Option<(i64, i64)> {
    if !w.is_positive() {
        return None;
    }
    let inv_w = Fixed64::ONE / w;
    let w_bits = i128::from(inv_w.to_bits());
    let u = i128::from(bx.to_bits()) * w_bits;
    let v = i128::from(by.to_bits()) * w_bits;
    Some((i64::try_from(u).ok()?, i64::try_from(v).ok()?))
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn blit_q32_linear_span(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    sw: i32,
    sh: i32,
    local_y: usize,
    local_x0: usize,
    count: usize,
    mut u: i64,
    mut v: i64,
    du: i64,
    dv: i64,
    opa: u8,
    fast_blend_565: bool,
) {
    use crate::render::texture::pixels::{
        blend_565_pixel, blend_565_pixel_fast, blend_565_pixel_fast_packed, pack_565,
    };
    use crate::render::texture::{AlphaMode, ColorFormat};

    let dst_fmt = dst.format();
    let src_fmt = src.direct_format();
    match (src_fmt, dst_fmt) {
        (Some(ColorFormat::RGB565Swapped), ColorFormat::RGB565Swapped)
        | (Some(ColorFormat::RGB565), ColorFormat::RGB565)
            if opa == 255 =>
        {
            let src_stride = src.stride();
            let src_bytes = src.bytes();
            let dst_off = local_y * dst.stride() + local_x0 * 2;
            let dst_row = &mut dst.bytes_mut()[dst_off..dst_off + count * 2];
            for dst_px in dst_row.chunks_exact_mut(2) {
                let sx = (u >> 32) as i32;
                let sy = (v >> 32) as i32;
                u = u.wrapping_add(du);
                v = v.wrapping_add(dv);
                if sx >= 0 && sx < sw && sy >= 0 && sy < sh {
                    #[cfg(feature = "perf")]
                    quad_perf::inc_blit_pixel_drawn();
                    let so = (sy0 + sy) as usize * src_stride + (sx0 + sx) as usize * 2;
                    dst_px[0] = src_bytes[so];
                    dst_px[1] = src_bytes[so + 1];
                }
            }
        }
        (Some(ColorFormat::RGB565Swapped), ColorFormat::RGB565Swapped)
        | (Some(ColorFormat::RGB565), ColorFormat::RGB565) => {
            let swapped = dst_fmt == ColorFormat::RGB565Swapped;
            let src_stride = src.stride();
            let src_bytes = src.bytes();
            let dst_off = local_y * dst.stride() + local_x0 * 2;
            let dst_row = &mut dst.bytes_mut()[dst_off..dst_off + count * 2];
            for dst_px in dst_row.chunks_exact_mut(2) {
                let sx = (u >> 32) as i32;
                let sy = (v >> 32) as i32;
                u = u.wrapping_add(du);
                v = v.wrapping_add(dv);
                if sx >= 0 && sx < sw && sy >= 0 && sy < sh {
                    #[cfg(feature = "perf")]
                    quad_perf::inc_blit_pixel_drawn();
                    let so = (sy0 + sy) as usize * src_stride + (sx0 + sx) as usize * 2;
                    let raw = if swapped {
                        u16::from_be_bytes([src_bytes[so], src_bytes[so + 1]])
                    } else {
                        u16::from_le_bytes([src_bytes[so], src_bytes[so + 1]])
                    };
                    if fast_blend_565 {
                        blend_565_pixel_fast_packed(dst_px, raw, opa, swapped);
                    } else {
                        let (r, g, b) = crate::render::math::rgb565_unpack(raw);
                        blend_565_pixel(dst_px, &Color::rgb(r, g, b), opa, swapped);
                    }
                }
            }
        }
        (Some(ColorFormat::RGBA8888), ColorFormat::RGB565 | ColorFormat::RGB565Swapped) => {
            let swapped = dst_fmt == ColorFormat::RGB565Swapped;
            let src_stride = src.stride();
            let src_bytes = src.bytes();
            let dst_off = local_y * dst.stride() + local_x0 * 2;
            let dst_row = &mut dst.bytes_mut()[dst_off..dst_off + count * 2];
            for dst_px in dst_row.chunks_exact_mut(2) {
                let sx = (u >> 32) as i32;
                let sy = (v >> 32) as i32;
                u = u.wrapping_add(du);
                v = v.wrapping_add(dv);
                if sx >= 0 && sx < sw && sy >= 0 && sy < sh {
                    let so = (sy0 + sy) as usize * src_stride + (sx0 + sx) as usize * 4;
                    let a = src_bytes[so + 3];
                    if a != 0 {
                        #[cfg(feature = "perf")]
                        quad_perf::inc_blit_pixel_drawn();
                        let eff_a = if a == 255 {
                            opa
                        } else if opa == 255 {
                            a
                        } else {
                            ((u16::from(a) * u16::from(opa) + 127) / 255) as u8
                        };
                        if eff_a == 255 {
                            let packed = pack_565(
                                &Color::rgb(src_bytes[so], src_bytes[so + 1], src_bytes[so + 2]),
                                swapped,
                            );
                            dst_px[0] = packed[0];
                            dst_px[1] = packed[1];
                        } else if eff_a > 0 {
                            let c = Color::rgb(src_bytes[so], src_bytes[so + 1], src_bytes[so + 2]);
                            if fast_blend_565 {
                                blend_565_pixel_fast(dst_px, &c, eff_a, swapped);
                            } else {
                                blend_565_pixel(dst_px, &c, eff_a, swapped);
                            }
                        }
                    }
                }
            }
        }
        (Some(ColorFormat::RGBA8888), ColorFormat::RGBA8888) => {
            let src_stride = src.stride();
            let src_bytes = src.bytes();
            let dst_off = local_y * dst.stride() + local_x0 * 4;
            let dst_row = &mut dst.bytes_mut()[dst_off..dst_off + count * 4];
            for dst_px in dst_row.chunks_exact_mut(4) {
                let sx = (u >> 32) as i32;
                let sy = (v >> 32) as i32;
                u = u.wrapping_add(du);
                v = v.wrapping_add(dv);
                if sx >= 0 && sx < sw && sy >= 0 && sy < sh {
                    let so = (sy0 + sy) as usize * src_stride + (sx0 + sx) as usize * 4;
                    let a = src_bytes[so + 3];
                    if a != 0 {
                        #[cfg(feature = "perf")]
                        quad_perf::inc_blit_pixel_drawn();
                        let eff_a = if a == 255 {
                            opa
                        } else if opa == 255 {
                            a
                        } else {
                            ((u16::from(a) * u16::from(opa) + 127) / 255) as u8
                        };
                        if eff_a == 255 {
                            dst_px[0] = src_bytes[so];
                            dst_px[1] = src_bytes[so + 1];
                            dst_px[2] = src_bytes[so + 2];
                            dst_px[3] = 255;
                        } else if eff_a > 0 {
                            let c =
                                Color::rgba(src_bytes[so], src_bytes[so + 1], src_bytes[so + 2], a);
                            ColorFormat::RGBA8888.blend_pixel(
                                dst_px,
                                0,
                                &c,
                                eff_a,
                                AlphaMode::Opaque,
                            );
                        }
                    }
                }
            }
        }
        _ => {
            let ly = local_y as i32;
            for i in 0..count {
                let sx = (u >> 32) as i32;
                let sy = (v >> 32) as i32;
                u = u.wrapping_add(du);
                v = v.wrapping_add(dv);
                if sx >= 0 && sx < sw && sy >= 0 && sy < sh {
                    let c = src.get_pixel(sx0 + sx, sy0 + sy);
                    if c.a != 0 {
                        #[cfg(feature = "perf")]
                        quad_perf::inc_blit_pixel_drawn();
                        let eff_a = if c.a == 255 {
                            opa
                        } else if opa == 255 {
                            c.a
                        } else {
                            ((u16::from(c.a) * u16::from(opa) + 127) / 255) as u8
                        };
                        if eff_a > 0 {
                            dst.composite_pixel_int(
                                local_x0 as i32 + i as i32,
                                ly,
                                &c,
                                eff_a,
                                CompositeMode::SourceOver,
                            );
                        }
                    }
                }
            }
        }
    }
}

#[inline]
fn point_strictly_inside_rounded_rect(lx: Fixed, ly: Fixed, w: Fixed, h: Fixed, r: Fixed) -> bool {
    let margin = Fixed::from_int(2);
    if lx < margin || ly < margin || lx > w - margin || ly > h - margin {
        return false;
    }
    let (cx, cy) = if lx < r && ly < r {
        (r, r)
    } else if lx > w - r && ly < r {
        (w - r, r)
    } else if lx < r && ly > h - r {
        (r, h - r)
    } else if lx > w - r && ly > h - r {
        (w - r, h - r)
    } else {
        return true;
    };
    let r_safe = r - margin;
    if r_safe <= Fixed::ZERO {
        return false;
    }
    let dx = i64::from((lx - cx).to_bits());
    let dy = i64::from((ly - cy).to_bits());
    let rs = i64::from(r_safe.to_bits());
    dx * dx + dy * dy <= rs * rs
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn blit_projective_scalar_subspan(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    sw: i32,
    sh: i32,
    local_size: Point,
    local_scale_x: Fixed64,
    local_scale_y: Fixed64,
    radius: Fixed,
    local_y: usize,
    local_x0: usize,
    count: usize,
    big_x: &mut Fixed64,
    big_y: &mut Fixed64,
    w: &mut Fixed64,
    step_x: Fixed64,
    step_y: Fixed64,
    step_w: Fixed64,
    opa: u8,
) {
    let ly = local_y as i32;
    for i in 0..count {
        if w.is_positive() {
            let inv_w = Fixed64::ONE / *w;
            let source_x = *big_x * inv_w;
            let source_y = *big_y * inv_w;
            let sx = source_x.to_fixed().to_int();
            let sy = source_y.to_fixed().to_int();
            if sx >= 0 && sx < sw && sy >= 0 && sy < sh {
                let corner_cov = if radius > Fixed::ZERO {
                    super::rect_fill::rounded_rect_coverage(
                        (source_x * local_scale_x).to_fixed() - Fixed::HALF,
                        (source_y * local_scale_y).to_fixed() - Fixed::HALF,
                        local_size.x,
                        local_size.y,
                        radius,
                    )
                } else {
                    Fixed::ONE
                };
                if corner_cov != Fixed::ZERO {
                    let c = src.get_pixel(sx0 + sx, sy0 + sy);
                    if c.a != 0 {
                        #[cfg(feature = "perf")]
                        quad_perf::inc_blit_pixel_drawn();
                        let alpha = if opa == 255 {
                            c.a
                        } else {
                            ((u16::from(c.a) * u16::from(opa) + 127) / 255) as u8
                        };
                        let eff_a = if corner_cov == Fixed::ONE {
                            alpha
                        } else {
                            (Fixed::from_int(i32::from(alpha)) * corner_cov).to_int() as u8
                        };
                        if eff_a > 0 {
                            dst.composite_pixel_int(
                                local_x0 as i32 + i as i32,
                                ly,
                                &c,
                                eff_a,
                                CompositeMode::SourceOver,
                            );
                        }
                    }
                }
            }
        }
        *big_x += step_x;
        *big_y += step_y;
        *w += step_w;
    }
}

/// 16-pixel-subdivided perspective-correct interior span for `BlitAffine::Projective`.
/// Performs one `Fixed64::ONE / w` division per 16 pixels (sharing boundary endpoints
/// across adjacent chunks), stepping `(u, v)` linearly in Q32.32 integer arithmetic inside
/// each subspan. Falls back to exact per-pixel division when `w <= 0` or foreshortening
/// exceeds 12.5% across a 16-pixel chunk.
#[allow(clippy::too_many_arguments)]
#[inline]
fn blit_quad_projective_interior_span(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    sw: i32,
    sh: i32,
    local_size: Point,
    local_scale_x: Fixed64,
    local_scale_y: Fixed64,
    radius: Fixed,
    py: i32,
    int_x0: i32,
    int_x1: i32,
    big_x: &mut Fixed64,
    big_y: &mut Fixed64,
    w: &mut Fixed64,
    step_x: Fixed64,
    step_y: Fixed64,
    step_w: Fixed64,
    opa: u8,
    fast_blend_565: bool,
    ox: i32,
    oy: i32,
) {
    let count = int_x1 - int_x0;
    let local_y = (py - oy) as usize;
    let base_local_x = (int_x0 - ox) as usize;
    let mut cur_bx = *big_x;
    let mut cur_by = *big_y;
    let mut cur_w = *w;
    let mut cached_uv: Option<(i64, i64)> = None;
    let mut k = 0i32;

    while k < count {
        let rem = count - k;
        let seg = rem.min(16);
        let seg_x0 = base_local_x + k as usize;
        let uv0 = cached_uv
            .take()
            .or_else(|| project_uv_q32(cur_bx, cur_by, cur_w));

        let fast_step = if let Some((u0, v0)) = uv0 {
            if seg == 1 {
                Some((u0, v0, 0i64, 0i64, None, 1i64))
            } else if seg == 16 && k + 16 < count {
                let next_bx = Fixed64::from_bits(
                    cur_bx
                        .to_bits()
                        .saturating_add(step_x.to_bits().saturating_mul(16)),
                );
                let next_by = Fixed64::from_bits(
                    cur_by
                        .to_bits()
                        .saturating_add(step_y.to_bits().saturating_mul(16)),
                );
                let next_w = Fixed64::from_bits(
                    cur_w
                        .to_bits()
                        .saturating_add(step_w.to_bits().saturating_mul(16)),
                );
                let w_tol = (cur_w.to_bits() >> 3).max(1);
                if next_w.is_positive() && (next_w.to_bits() - cur_w.to_bits()).abs() <= w_tol {
                    project_uv_q32(next_bx, next_by, next_w).map(|(u1, v1)| {
                        let du = ((i128::from(u1) - i128::from(u0)) >> 4) as i64;
                        let dv = ((i128::from(v1) - i128::from(v0)) >> 4) as i64;
                        (u0, v0, du, dv, Some((u1, v1)), 16i64)
                    })
                } else {
                    None
                }
            } else {
                let last_n = i64::from(seg - 1);
                let last_bx = Fixed64::from_bits(
                    cur_bx
                        .to_bits()
                        .saturating_add(step_x.to_bits().saturating_mul(last_n)),
                );
                let last_by = Fixed64::from_bits(
                    cur_by
                        .to_bits()
                        .saturating_add(step_y.to_bits().saturating_mul(last_n)),
                );
                let last_w = Fixed64::from_bits(
                    cur_w
                        .to_bits()
                        .saturating_add(step_w.to_bits().saturating_mul(last_n)),
                );
                let w_tol = (cur_w.to_bits() >> 3).max(1);
                if last_w.is_positive() && (last_w.to_bits() - cur_w.to_bits()).abs() <= w_tol {
                    project_uv_q32(last_bx, last_by, last_w).map(|(u1, v1)| {
                        let du = ((i128::from(u1) - i128::from(u0)) / i128::from(seg - 1)) as i64;
                        let dv = ((i128::from(v1) - i128::from(v0)) / i128::from(seg - 1)) as i64;
                        (u0, v0, du, dv, None, i64::from(seg))
                    })
                } else {
                    None
                }
            }
        } else {
            None
        };

        if let Some((u0, v0, du, dv, next_cached, advance_n)) = fast_step {
            let skip_corner_aa = if radius == Fixed::ZERO {
                true
            } else {
                let last = i64::from(seg - 1);
                let u_end = u0.wrapping_add(du.wrapping_mul(last));
                let v_end = v0.wrapping_add(dv.wrapping_mul(last));
                let lx0 = (Fixed64::from_bits(u0 >> 16) * local_scale_x).to_fixed() - Fixed::HALF;
                let ly0 = (Fixed64::from_bits(v0 >> 16) * local_scale_y).to_fixed() - Fixed::HALF;
                let lx1 =
                    (Fixed64::from_bits(u_end >> 16) * local_scale_x).to_fixed() - Fixed::HALF;
                let ly1 =
                    (Fixed64::from_bits(v_end >> 16) * local_scale_y).to_fixed() - Fixed::HALF;
                point_strictly_inside_rounded_rect(lx0, ly0, local_size.x, local_size.y, radius)
                    && point_strictly_inside_rounded_rect(
                        lx1,
                        ly1,
                        local_size.x,
                        local_size.y,
                        radius,
                    )
            };

            if skip_corner_aa {
                blit_q32_linear_span(
                    dst,
                    src,
                    sx0,
                    sy0,
                    sw,
                    sh,
                    local_y,
                    seg_x0,
                    seg as usize,
                    u0,
                    v0,
                    du,
                    dv,
                    opa,
                    fast_blend_565,
                );
                cur_bx = Fixed64::from_bits(
                    cur_bx
                        .to_bits()
                        .saturating_add(step_x.to_bits().saturating_mul(advance_n)),
                );
                cur_by = Fixed64::from_bits(
                    cur_by
                        .to_bits()
                        .saturating_add(step_y.to_bits().saturating_mul(advance_n)),
                );
                cur_w = Fixed64::from_bits(
                    cur_w
                        .to_bits()
                        .saturating_add(step_w.to_bits().saturating_mul(advance_n)),
                );
                cached_uv = next_cached;
            } else {
                blit_projective_scalar_subspan(
                    dst,
                    src,
                    sx0,
                    sy0,
                    sw,
                    sh,
                    local_size,
                    local_scale_x,
                    local_scale_y,
                    radius,
                    local_y,
                    seg_x0,
                    seg as usize,
                    &mut cur_bx,
                    &mut cur_by,
                    &mut cur_w,
                    step_x,
                    step_y,
                    step_w,
                    opa,
                );
            }
        } else {
            blit_projective_scalar_subspan(
                dst,
                src,
                sx0,
                sy0,
                sw,
                sh,
                local_size,
                local_scale_x,
                local_scale_y,
                radius,
                local_y,
                seg_x0,
                seg as usize,
                &mut cur_bx,
                &mut cur_by,
                &mut cur_w,
                step_x,
                step_y,
                step_w,
                opa,
            );
        }
        k += seg;
    }

    *big_x = cur_bx;
    *big_y = cur_by;
    *w = cur_w;
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn fill_rect_quad(
    dst: &mut TexturePixelsMut<'_>,
    q: &[Point; 4],
    phys_clip: Rect,
    color: &Color,
    radius: Fixed,
    local_w: Fixed,
    local_h: Fixed,
    opa: u8,
    clip_mask: Option<&[u8]>,
) {
    fill_rect_quad_with_origin(
        dst,
        q,
        phys_clip,
        color,
        radius,
        local_w,
        local_h,
        opa,
        clip_mask,
        (0, 0),
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fill_rect_quad_with_origin(
    dst: &mut TexturePixelsMut<'_>,
    q: &[Point; 4],
    phys_clip: Rect,
    color: &Color,
    radius: Fixed,
    local_w: Fixed,
    local_h: Fixed,
    opa: u8,
    clip_mask: Option<&[u8]>,
    origin: (u16, u16),
) {
    let effective_opa = ((u16::from(color.a) * u16::from(opa) + 127) / 255) as u8;
    if effective_opa == 0 {
        return;
    }
    let ox = i32::from(origin.0);
    let oy = i32::from(origin.1);
    let bbox = quad_bbox(q);
    let Some(area) = bbox.intersect(&phys_clip) else {
        return;
    };
    let screen = Rect::new(ox, oy, i32::from(dst.width()), i32::from(dst.height()));
    let Some(area) = area.intersect(&screen) else {
        return;
    };
    let (px_x0, px_y0, px_x1, px_y1) = area.pixel_bounds();

    if radius == Fixed::ZERO {
        fill_rect_quad_no_corner(
            dst,
            px_x0,
            px_y0,
            px_x1,
            px_y1,
            q,
            color,
            effective_opa,
            clip_mask,
            ox,
            oy,
        );
        return;
    }

    use super::quad_aa::{
        EdgeRowState, prepare_quad_edges, quad_pixel_coverage_row, shoelace_signed_area2,
    };
    let area2 = shoelace_signed_area2(q);
    if area2 == 0 {
        return;
    }
    let cw = area2 > 0;
    let edges = prepare_quad_edges(q, cw);
    let corners = prepare_corners(q, radius, local_w, local_h);
    let one = Fixed::ONE;
    let can_fast_interior = clip_mask.is_none();
    for py in px_y0..px_y1 {
        let ly = py - oy;
        let py_f = Fixed::from_int(py) + Fixed::HALF;
        let Some((x_l, x_r)) = quad_row_span(q, py_f) else {
            continue;
        };
        let x_l_px = x_l.to_int().max(px_x0);
        let x_r_px = x_r.ceil().to_int().min(px_x1);
        if x_r_px <= x_l_px {
            continue;
        }
        #[cfg(feature = "perf")]
        unsafe {
            quad_perf::FILL_PIXELS_SCANNED += (x_r_px - x_l_px) as u64;
        }
        let mut cx = Fixed::from_int(x_l_px) + Fixed::HALF;
        let mut row = EdgeRowState::new(&edges, cx, py_f);
        let fast_span = if can_fast_interior {
            let (sx0, sx1) = row.interior_span(&edges, x_l_px, x_r_px);
            let (sx0, sx1) = shrink_skip_span_for_corners(sx0, sx1, py_f, &corners);
            (sx1 > sx0).then_some((sx0, sx1))
        } else {
            None
        };
        let draw_rounded_range = |dst: &mut TexturePixelsMut<'_>,
                                  range: core::ops::Range<i32>,
                                  row: &mut EdgeRowState,
                                  cx: &mut Fixed| {
            for px in range {
                let cov = quad_pixel_coverage_row(&edges, Some(&corners), *cx, py_f, row);
                row.step(&edges);
                *cx += one;
                if cov == Fixed::ZERO {
                    continue;
                }
                let base_opa = if cov == Fixed::ONE {
                    effective_opa
                } else {
                    let c = (cov * Fixed::from_int(effective_opa as i32)).to_int() as u8;
                    if c == 0 {
                        continue;
                    }
                    c
                };
                let lx = px - ox;
                let final_opa = masked_opacity(base_opa, clip_mask, dst.width(), lx, ly);
                if final_opa == 0 {
                    continue;
                }
                #[cfg(feature = "perf")]
                unsafe {
                    quad_perf::FILL_PIXELS_DRAWN += 1;
                }
                if final_opa == 255 {
                    dst.set_pixel(lx, ly, color);
                } else {
                    dst.blend_pixel_int(lx, ly, color, final_opa);
                }
            }
        };
        if let Some((int_x0, int_x1)) = fast_span {
            draw_rounded_range(dst, x_l_px..int_x0, &mut row, &mut cx);
            let inner_len = int_x1 - int_x0;
            #[cfg(feature = "perf")]
            unsafe {
                quad_perf::FILL_PIXELS_DRAWN += inner_len as u64;
            }
            let fmt = dst.format();
            let mode = dst.alpha_mode();
            let bpp = fmt.bytes_per_pixel();
            let dst_off = ly as usize * dst.stride() + (int_x0 - ox) as usize * bpp;
            let dst_row = &mut dst.bytes_mut()[dst_off..dst_off + inner_len as usize * bpp];
            fmt.blend_solid_span(dst_row, color, effective_opa, mode);
            row.advance(&edges, inner_len);
            cx += Fixed::from_int(inner_len);
            draw_rounded_range(dst, int_x1..x_r_px, &mut row, &mut cx);
        } else {
            draw_rounded_range(dst, x_l_px..x_r_px, &mut row, &mut cx);
        }
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn stroke_rect_quad(
    dst: &mut TexturePixelsMut<'_>,
    q: &[Point; 4],
    phys_clip: Rect,
    color: &Color,
    width: Fixed,
    radius: Fixed,
    opa: u8,
    clip_mask: Option<&[u8]>,
) {
    stroke_rect_quad_with_origin(
        dst,
        q,
        phys_clip,
        color,
        width,
        radius,
        opa,
        clip_mask,
        (0, 0),
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn stroke_rect_quad_with_origin(
    dst: &mut TexturePixelsMut<'_>,
    q: &[Point; 4],
    phys_clip: Rect,
    color: &Color,
    width: Fixed,
    radius: Fixed,
    opa: u8,
    clip_mask: Option<&[u8]>,
    origin: (u16, u16),
) {
    let effective_opa = ((u16::from(color.a) * u16::from(opa) + 127) / 255) as u8;
    if width <= Fixed::ZERO || effective_opa == 0 {
        return;
    }
    let ox = i32::from(origin.0);
    let oy = i32::from(origin.1);
    let bbox = quad_bbox(q);
    let Some(area) = bbox.intersect(&phys_clip) else {
        return;
    };
    let screen = Rect::new(ox, oy, i32::from(dst.width()), i32::from(dst.height()));
    let Some(area) = area.intersect(&screen) else {
        return;
    };
    let (px_x0, px_y0, px_x1, px_y1) = area.pixel_bounds();

    use super::quad_aa::{EdgeRowState, prepare_quad_edges, shoelace_signed_area2};
    let area2 = shoelace_signed_area2(q);
    if area2 == 0 {
        return;
    }
    let cw_outer = area2 > 0;
    let outer_edges = prepare_quad_edges(q, cw_outer);
    let inner_radius = (radius - width).max(Fixed::ZERO);
    let shapes = build_corner_shapes(q);
    let mut inner = [Point::ZERO; 4];
    let outer_corners: [super::quad_aa::PreparedCorner; 4] = core::array::from_fn(|i| {
        let clamped_r = radius
            .max(Fixed::ZERO)
            .min(shapes[i].len_a / 2)
            .min(shapes[i].len_b / 2);
        super::quad_aa::PreparedCorner {
            center: shapes[i].inset_center(clamped_r),
            ua: shapes[i].ua,
            ub: shapes[i].ub,
            radius: clamped_r,
        }
    });
    let inner_corners: [super::quad_aa::PreparedCorner; 4] = core::array::from_fn(|i| {
        inner[i] = shapes[i].inset_center(width);
        let max_inner_r = ((shapes[i].len_a - width * 2).max(Fixed::ZERO) / 2)
            .min((shapes[i].len_b - width * 2).max(Fixed::ZERO) / 2);
        let clamped_inner_r = inner_radius.min(max_inner_r);
        super::quad_aa::PreparedCorner {
            center: shapes[i].inset_center(width + clamped_inner_r),
            ua: shapes[i].ua,
            ub: shapes[i].ub,
            radius: clamped_inner_r,
        }
    });
    let degenerate_inner = inner_quad_is_degenerate(&inner);
    let inner_edges = if degenerate_inner {
        None
    } else {
        Some(prepare_quad_edges(&inner, cw_outer))
    };

    let has_outer_corners = radius > Fixed::ZERO;
    let has_inner_corners = inner_radius > Fixed::ZERO;
    let outer_corners_ref = has_outer_corners.then_some(&outer_corners);
    let inner_corners_ref = has_inner_corners.then_some(&inner_corners);

    for py in px_y0..px_y1 {
        let ly = py - oy;
        let py_f = Fixed::from_int(py) + Fixed::HALF;
        let Some((x_lo, x_ro)) = quad_row_span(q, py_f) else {
            continue;
        };
        let xlo_px = x_lo.to_int().max(px_x0);
        let xro_px = x_ro.ceil().to_int().min(px_x1);
        if xro_px <= xlo_px {
            continue;
        }
        let mut cx = Fixed::from_int(xlo_px) + Fixed::HALF;
        let mut outer_row = EdgeRowState::new(&outer_edges, cx, py_f);
        let mut inner_row = inner_edges
            .as_ref()
            .map(|ie| EdgeRowState::new(ie, cx, py_f));

        // Every pixel strictly inside `inner_edges` (and outside all rounded inner-corner
        // wedges) has `inner_cov == Fixed::ONE`, hence `stroke_cov == 0` and can be skipped
        // in O(1) — reducing quad borders from O(area) to O(perimeter) bit-for-bit.
        let skip_span = if let (Some(ie), Some(ir)) = (inner_edges.as_ref(), inner_row.as_ref()) {
            let (mut sx0, mut sx1) = ir.interior_span(ie, xlo_px, xro_px);
            if has_inner_corners && sx1 > sx0 {
                (sx0, sx1) = shrink_skip_span_for_corners(sx0, sx1, py_f, &inner_corners);
            }
            (sx1 > sx0).then_some((sx0, sx1))
        } else {
            None
        };

        if let Some((skip_x0, skip_x1)) = skip_span {
            stroke_quad_edge_pixels(
                dst,
                &outer_edges,
                outer_corners_ref,
                inner_edges.as_ref(),
                inner_corners_ref,
                &mut outer_row,
                inner_row.as_mut(),
                &mut cx,
                py_f,
                ly,
                ox,
                xlo_px..skip_x0,
                color,
                effective_opa,
                clip_mask,
            );
            let skip_len = skip_x1 - skip_x0;
            outer_row.advance(&outer_edges, skip_len);
            if let (Some(ie), Some(ir)) = (inner_edges.as_ref(), inner_row.as_mut()) {
                ir.advance(ie, skip_len);
            }
            cx += Fixed::from_int(skip_len);
            stroke_quad_edge_pixels(
                dst,
                &outer_edges,
                outer_corners_ref,
                inner_edges.as_ref(),
                inner_corners_ref,
                &mut outer_row,
                inner_row.as_mut(),
                &mut cx,
                py_f,
                ly,
                ox,
                skip_x1..xro_px,
                color,
                effective_opa,
                clip_mask,
            );
        } else {
            stroke_quad_edge_pixels(
                dst,
                &outer_edges,
                outer_corners_ref,
                inner_edges.as_ref(),
                inner_corners_ref,
                &mut outer_row,
                inner_row.as_mut(),
                &mut cx,
                py_f,
                ly,
                ox,
                xlo_px..xro_px,
                color,
                effective_opa,
                clip_mask,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn stroke_quad_edge_pixels(
    dst: &mut TexturePixelsMut<'_>,
    outer_edges: &[super::quad_aa::PreparedEdge; 4],
    outer_corners: Option<&[super::quad_aa::PreparedCorner; 4]>,
    inner_edges: Option<&[super::quad_aa::PreparedEdge; 4]>,
    inner_corners: Option<&[super::quad_aa::PreparedCorner; 4]>,
    outer_row: &mut super::quad_aa::EdgeRowState,
    mut inner_row: Option<&mut super::quad_aa::EdgeRowState>,
    cx: &mut Fixed,
    py_f: Fixed,
    ly: i32,
    ox: i32,
    px_range: core::ops::Range<i32>,
    color: &Color,
    effective_opa: u8,
    clip_mask: Option<&[u8]>,
) {
    let one = Fixed::ONE;
    for px in px_range {
        let edge_cx = *cx;
        *cx += one;
        let outer_cov = super::quad_aa::quad_pixel_coverage_row(
            outer_edges,
            outer_corners,
            edge_cx,
            py_f,
            outer_row,
        );
        outer_row.step(outer_edges);
        if outer_cov == Fixed::ZERO {
            if let (Some(ie), Some(ir)) = (inner_edges, inner_row.as_deref_mut()) {
                ir.step(ie);
            }
            continue;
        }
        let inner_cov = if let (Some(ie), Some(ir)) = (inner_edges, inner_row.as_deref_mut()) {
            let cov = super::quad_aa::quad_pixel_coverage_row(ie, inner_corners, edge_cx, py_f, ir);
            ir.step(ie);
            cov
        } else {
            Fixed::ZERO
        };
        let stroke_cov = (outer_cov - inner_cov).max(Fixed::ZERO);
        if stroke_cov == Fixed::ZERO {
            continue;
        }
        let base_opa = if stroke_cov == Fixed::ONE {
            effective_opa
        } else {
            let c = (stroke_cov * Fixed::from_int(effective_opa as i32)).to_int() as u8;
            if c == 0 {
                continue;
            }
            c
        };
        let lx = px - ox;
        let final_opa = masked_opacity(base_opa, clip_mask, dst.width(), lx, ly);
        if final_opa == 0 {
            continue;
        }
        if final_opa == 255 {
            dst.set_pixel(lx, ly, color);
        } else {
            dst.blend_pixel_int(lx, ly, color, final_opa);
        }
    }
}

/// Conservatively trims `[sx0, sx1)` so no skipped pixel can fall outside any rounded
/// inner corner's safe `radius - 1` disk while inside that corner's outward wedge.
fn shrink_skip_span_for_corners(
    mut sx0: i32,
    mut sx1: i32,
    py_f: Fixed,
    corners: &[super::quad_aa::PreparedCorner; 4],
) -> (i32, i32) {
    // Intersect `dx * u.x + dy * u.y < 0` on row `py_f` into `[lo, hi)` pixel bounds.
    let clip_halfspace = |lo: i32, hi: i32, cx: Fixed, dy: Fixed, u: Point| -> (i32, i32) {
        if hi <= lo {
            return (lo, lo);
        }
        let ux = i128::from(u.x.to_bits());
        let rhs = -i128::from(dy.to_bits()) * i128::from(u.y.to_bits());
        if ux == 0 {
            return if rhs > 0 { (lo, hi) } else { (lo, lo) };
        }
        // Threshold x_cut in Q24.8 where `dx * ux == rhs`:
        // `x_cut_bits = cx.to_bits() + rhs / ux`.
        let dx_cut_bits = rhs / ux;
        let x_cut_bits = i128::from(cx.to_bits()) + dx_cut_bits;
        // Pixel center is `px + 0.5`; add ±1 px conservative margin so rounding never under-includes wedge.
        let cut_floor =
            (x_cut_bits >> 8).clamp(i128::from(i32::MIN + 2), i128::from(i32::MAX - 2)) as i32;
        if ux > 0 {
            // `x < x_cut`
            (lo, hi.min(cut_floor + 2))
        } else {
            // `x > x_cut`
            (lo.max(cut_floor - 1), hi)
        }
    };

    let exclude_interval = |sx0: &mut i32, sx1: &mut i32, ex0: i32, ex1: i32| {
        if ex1 <= *sx0 || ex0 >= *sx1 || ex1 <= ex0 {
            return;
        }
        if ex0 <= *sx0 {
            *sx0 = ex1.min(*sx1);
        } else if ex1 >= *sx1 {
            *sx1 = ex0.max(*sx0);
        } else {
            // Exclusion splits the row; keep the wider safe half.
            if ex0 - *sx0 >= *sx1 - ex1 {
                *sx1 = ex0;
            } else {
                *sx0 = ex1;
            }
        }
    };

    for c in corners {
        if c.radius <= Fixed::ZERO || sx1 <= sx0 {
            continue;
        }
        let dy = py_f - c.center.y;
        let (w0, w1) = clip_halfspace(sx0, sx1, c.center.x, dy, c.ua);
        let (w0, w1) = clip_halfspace(w0, w1, c.center.x, dy, c.ub);
        if w1 <= w0 {
            continue;
        }
        let r_safe = c.radius - Fixed::ONE;
        let dy_abs = dy.abs();
        if r_safe <= Fixed::ZERO || dy_abs >= r_safe {
            exclude_interval(&mut sx0, &mut sx1, w0, w1);
        } else {
            let r_b = i128::from(r_safe.to_bits());
            let dy_b = i128::from(dy_abs.to_bits());
            let chord_b = (r_b * r_b - dy_b * dy_b).max(0).unsigned_abs().isqrt() as i128;
            // Conservative integer pixel chord strictly inside the disk.
            let safe_l = ((i128::from(c.center.x.to_bits()) - chord_b + 255) >> 8)
                .clamp(i128::from(i32::MIN + 2), i128::from(i32::MAX - 2))
                as i32
                + 1;
            let safe_r = ((i128::from(c.center.x.to_bits()) + chord_b) >> 8)
                .clamp(i128::from(i32::MIN + 2), i128::from(i32::MAX - 2))
                as i32
                - 1;
            if safe_r <= safe_l {
                exclude_interval(&mut sx0, &mut sx1, w0, w1);
            } else {
                exclude_interval(&mut sx0, &mut sx1, w0, w1.min(safe_l));
                exclude_interval(&mut sx0, &mut sx1, w0.max(safe_r), w1);
            }
        }
    }
    (sx0, sx1)
}

fn inner_quad_is_degenerate(inner: &[Point; 4]) -> bool {
    // Detect width >= half-extent: opposite inner vertices cross over,
    // collapsing both diagonals. Compute in i128 Q.16 raw units so large quads
    // (diagonal >= 2896 px) never wrap negative.
    let d1x = i64::from(inner[2].x.to_bits()) - i64::from(inner[0].x.to_bits());
    let d1y = i64::from(inner[2].y.to_bits()) - i64::from(inner[0].y.to_bits());
    let d2x = i64::from(inner[3].x.to_bits()) - i64::from(inner[1].x.to_bits());
    let d2y = i64::from(inner[3].y.to_bits()) - i64::from(inner[1].y.to_bits());
    let d1_sq = i128::from(d1x) * i128::from(d1x) + i128::from(d1y) * i128::from(d1y);
    let d2_sq = i128::from(d2x) * i128::from(d2x) + i128::from(d2y) * i128::from(d2y);
    const ONE_SQ_Q16: i128 = 65_536;
    d1_sq < ONE_SQ_Q16 || d2_sq < ONE_SQ_Q16
}

/// Shape of the quad's four corners: vertex, two inward unit vectors, and
/// incident edge lengths. Depends only on the quad geometry, not the inset
/// radius, so can be reused to derive multiple CornerInfo sets (outer, inner).
struct CornerShape {
    vertex: Point,
    ua: Point,
    ub: Point,
    len_a: Fixed,
    len_b: Fixed,
}

impl CornerShape {
    /// Inset center: where a rounded corner of radius `r` has its
    /// circle center, measured as `vertex + r·ua + r·ub`.
    fn inset_center(&self, r: Fixed) -> Point {
        Point {
            x: self.vertex.x + self.ua.x * r + self.ub.x * r,
            y: self.vertex.y + self.ua.y * r + self.ub.y * r,
        }
    }
}

fn build_corner_shapes(q: &[Point; 4]) -> [CornerShape; 4] {
    core::array::from_fn(|i| {
        let vertex = q[i];
        let next = q[(i + 1) % 4];
        let prev = q[(i + 3) % 4];
        let (ua, len_a) = unit_vec_and_len(next.x - vertex.x, next.y - vertex.y);
        let (ub, len_b) = unit_vec_and_len(prev.x - vertex.x, prev.y - vertex.y);
        CornerShape {
            vertex,
            ua,
            ub,
            len_a,
            len_b,
        }
    })
}

fn unit_vec_and_len(dx: Fixed, dy: Fixed) -> (Point, Fixed) {
    let dx_b = i128::from(dx.to_bits());
    let dy_b = i128::from(dy.to_bits());
    let len_sq_q16 =
        dx_b.unsigned_abs() * dx_b.unsigned_abs() + dy_b.unsigned_abs() * dy_b.unsigned_abs();
    let len_q16 = (len_sq_q16 << 16).isqrt() as i128;
    if len_q16 > 0 {
        let ux = Fixed::from_bits(((dx_b << 16) / len_q16) as i32);
        let uy = Fixed::from_bits(((dy_b << 16) / len_q16) as i32);
        let len = Fixed::from_bits((len_q16 >> 8).min(i128::from(i32::MAX)) as i32);
        (Point { x: ux, y: uy }, len)
    } else {
        (Point::ZERO, Fixed::ZERO)
    }
}

/// Bundle each corner's shape + scaled, clamped radius into the form
/// `quad_pixel_coverage_row` expects. Scales `radius` from local
/// `(local_w, local_h)` coordinates into quad screen space and clamps each
/// corner to half its shorter incident edge so adjacent corner disks never
/// cross over each other.
fn prepare_corners(
    q: &[Point; 4],
    radius: Fixed,
    local_w: Fixed,
    local_h: Fixed,
) -> [super::quad_aa::PreparedCorner; 4] {
    let shapes = build_corner_shapes(q);
    let has_local = local_w > Fixed::ZERO && local_h > Fixed::ZERO;
    let clamped_local_r = if has_local {
        radius.max(Fixed::ZERO).min(local_w / 2).min(local_h / 2)
    } else {
        radius.max(Fixed::ZERO)
    };
    core::array::from_fn(|i| {
        let shape = &shapes[i];
        let scaled_r = if has_local {
            // Even vertices (0=TL, 2=BR): edge_a is horizontal (local_w), edge_b is vertical (local_h).
            // Odd vertices (1=TR, 3=BL): edge_a is vertical (local_h), edge_b is horizontal (local_w).
            let (loc_a, loc_b) = if i & 1 == 0 {
                (local_w, local_h)
            } else {
                (local_h, local_w)
            };
            let sa = Fixed64::from_fixed(shape.len_a) / Fixed64::from_fixed(loc_a);
            let sb = Fixed64::from_fixed(shape.len_b) / Fixed64::from_fixed(loc_b);
            (Fixed64::from_fixed(clamped_local_r) * sa.min(sb)).to_fixed()
        } else {
            clamped_local_r
        };
        let r = scaled_r
            .max(Fixed::ZERO)
            .min(shape.len_a / 2)
            .min(shape.len_b / 2);
        super::quad_aa::PreparedCorner {
            center: shape.inset_center(r),
            ua: shape.ua,
            ub: shape.ub,
            radius: r,
        }
    })
}

/// Fill a quad with no rounded corners. Each pixel covered by the quad
/// gets analytic coverage from the 4 edges (see `quad_aa`) so sub-pixel
/// translation produces smoothly varying alpha, not step aliasing.
///
/// Hot path: rows entirely outside the quad return None from
/// `quad_row_span` and skip; inside-a-row cost is one `quad_pixel_coverage`
/// call per pixel (4 × `edge_clip_area`).
#[allow(clippy::too_many_arguments)]
fn fill_rect_quad_no_corner(
    dst: &mut TexturePixelsMut<'_>,
    px_x0: i32,
    px_y0: i32,
    px_x1: i32,
    px_y1: i32,
    q: &[Point; 4],
    color: &Color,
    opa: u8,
    clip_mask: Option<&[u8]>,
    ox: i32,
    oy: i32,
) {
    use super::quad_aa::{EdgeRowState, prepare_quad_edges, shoelace_signed_area2};
    let area2 = shoelace_signed_area2(q);
    if area2 == 0 {
        return;
    }
    let cw = area2 > 0;
    let edges = prepare_quad_edges(q, cw);
    let can_fast_interior = clip_mask.is_none();
    for py in px_y0..px_y1 {
        let ly = py - oy;
        let py_f = Fixed::from_int(py) + Fixed::HALF;
        let Some((x_l, x_r)) = quad_row_span(q, py_f) else {
            continue;
        };
        let xlo_px = x_l.to_int().max(px_x0);
        let xhi_px = x_r.ceil().to_int().min(px_x1);
        if xhi_px <= xlo_px {
            continue;
        }
        #[cfg(feature = "perf")]
        unsafe {
            quad_perf::FILL_PIXELS_SCANNED += (xhi_px - xlo_px) as u64;
        }
        let mut cx = Fixed::from_int(xlo_px) + Fixed::HALF;
        let mut row = EdgeRowState::new(&edges, cx, py_f);
        if can_fast_interior {
            let (int_x0, int_x1) = row.interior_span(&edges, xlo_px, xhi_px);
            if int_x1 > int_x0 {
                fill_quad_edge_pixels(
                    dst,
                    &edges,
                    &mut row,
                    &mut cx,
                    py_f,
                    ly,
                    ox,
                    xlo_px..int_x0,
                    color,
                    opa,
                    clip_mask,
                );
                let inner_len = int_x1 - int_x0;
                let fmt = dst.format();
                let mode = dst.alpha_mode();
                let bpp = fmt.bytes_per_pixel();
                let dst_off = ly as usize * dst.stride() + (int_x0 - ox) as usize * bpp;
                let dst_row = &mut dst.bytes_mut()[dst_off..dst_off + inner_len as usize * bpp];
                fmt.blend_solid_span(dst_row, color, opa, mode);
                row.advance(&edges, inner_len);
                cx += Fixed::from_int(inner_len);
                fill_quad_edge_pixels(
                    dst,
                    &edges,
                    &mut row,
                    &mut cx,
                    py_f,
                    ly,
                    ox,
                    int_x1..xhi_px,
                    color,
                    opa,
                    clip_mask,
                );
                continue;
            }
        }
        fill_quad_edge_pixels(
            dst,
            &edges,
            &mut row,
            &mut cx,
            py_f,
            ly,
            ox,
            xlo_px..xhi_px,
            color,
            opa,
            clip_mask,
        );
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn fill_quad_edge_pixels(
    dst: &mut TexturePixelsMut<'_>,
    edges: &[super::quad_aa::PreparedEdge; 4],
    row: &mut super::quad_aa::EdgeRowState,
    cx: &mut Fixed,
    py_f: Fixed,
    ly: i32,
    ox: i32,
    px_range: core::ops::Range<i32>,
    color: &Color,
    opa: u8,
    clip_mask: Option<&[u8]>,
) {
    let one = Fixed::ONE;
    for px in px_range {
        let edge_cx = *cx;
        *cx += one;
        let cov = super::quad_aa::quad_pixel_coverage_row(edges, None, edge_cx, py_f, row);
        row.step(edges);
        if cov == Fixed::ZERO {
            continue;
        }
        let base_opa = if cov == Fixed::ONE {
            opa
        } else {
            // cov is in [0, 1] Q24.8; map to 0..=255 and combine with opa.
            let c = (cov * Fixed::from_int(opa as i32)).to_int() as u8;
            if c == 0 {
                continue;
            }
            c
        };
        let lx = px - ox;
        let final_opa = masked_opacity(base_opa, clip_mask, dst.width(), lx, ly);
        if final_opa == 0 {
            continue;
        }
        if final_opa == 255 {
            dst.set_pixel(lx, ly, color);
        } else {
            dst.blend_pixel_int(lx, ly, color, final_opa);
        }
    }
}

#[inline]
fn masked_opacity(opacity: u8, clip_mask: Option<&[u8]>, target_width: u16, x: i32, y: i32) -> u8 {
    let Some(mask) = clip_mask else {
        return opacity;
    };
    let alpha = mask[y as usize * target_width as usize + x as usize];
    ((u16::from(opacity) * u16::from(alpha) + 127) / 255) as u8
}

/// Intersect horizontal line y=py with convex quad q; return leftmost and
/// rightmost x of the two intersections. None if row is fully outside.
fn quad_row_span(q: &[Point; 4], py: Fixed) -> Option<(Fixed, Fixed)> {
    let mut x_l = Fixed::MAX;
    let mut x_r = Fixed::MIN;
    let mut hit = false;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let dy = b.y - a.y;
        if dy.is_zero() {
            continue;
        }
        let (y0, y1) = if dy.is_positive() {
            (a.y, b.y)
        } else {
            (b.y, a.y)
        };
        if py < y0 || py >= y1 {
            continue;
        }
        // Linear interp: x = a.x + (py - a.y) * (b.x - a.x) / (b.y - a.y).
        // i128 intermediates avoid both Q24.8 and Fixed64 i64 overflow on large quads.
        let dx = i128::from(b.x.to_bits()) - i128::from(a.x.to_bits());
        let t_num = i128::from(py.to_bits()) - i128::from(a.y.to_bits());
        let t_den = i128::from(b.y.to_bits()) - i128::from(a.y.to_bits());
        let x_bits = i128::from(a.x.to_bits()) + (t_num * dx) / t_den;
        let x = Fixed::from_bits(x_bits.clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32);
        if x < x_l {
            x_l = x;
        }
        if x > x_r {
            x_r = x;
        }
        hit = true;
    }
    if hit { Some((x_l, x_r)) } else { None }
}
