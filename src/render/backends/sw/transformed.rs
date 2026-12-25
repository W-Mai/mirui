use crate::render::texture::pixels::{
    blend_565_pixel, blend_565_pixel_fast, blend_565_pixel_fast_packed, pack_565,
};
use crate::render::texture::{AlphaMode, ColorFormat, TexturePixels, TexturePixelsMut};
use crate::types::{Color, Fixed, Point, Rect, Transform};

/// Solves the exact integer pixel span `[x_l, x_r) ⊆ [px_x0, px_x1)` on row `py`
/// where `inv.apply_point((px + 0.5, py + 0.5))` falls inside `[rx0, rx1) × [ry0, ry1)`.
///
/// Uses independent sign splits on `inv.m00` and `inv.m10` so 90°/180°/270° rotations,
/// reflections, and shears are all handled identically without `det` assumptions.
#[inline]
#[allow(clippy::too_many_arguments)]
fn transformed_row_span(
    inv: &Transform,
    py: i32,
    px_x0: i32,
    px_x1: i32,
    rx0: Fixed,
    rx1: Fixed,
    ry0: Fixed,
    ry1: Fixed,
) -> Option<(i32, i32)> {
    let len = px_x1 - px_x0;
    if len <= 0 || rx0 >= rx1 || ry0 >= ry1 {
        return None;
    }
    let py_f = Fixed::from_int(py) + Fixed::HALF;
    let p0 = inv.apply_point(Point {
        x: Fixed::from_int(px_x0) + Fixed::HALF,
        y: py_f,
    });
    let mut lo = 0i128;
    let mut hi = i128::from(len);
    let axes = [
        (
            p0.x.to_bits(),
            inv.m00.to_bits(),
            rx0.to_bits(),
            rx1.to_bits(),
        ),
        (
            p0.y.to_bits(),
            inv.m10.to_bits(),
            ry0.to_bits(),
            ry1.to_bits(),
        ),
    ];
    for (start_b, step_b, min_b, max_b) in axes {
        let s = i128::from(start_b);
        let d = i128::from(step_b);
        let mn = i128::from(min_b);
        let mx = i128::from(max_b) - 1;
        if d == 0 {
            if s < mn || s > mx {
                return None;
            }
        } else if d > 0 {
            if s > mx {
                return None;
            }
            if s < mn {
                let k_min = (mn - s + d - 1) / d;
                if k_min > lo {
                    lo = k_min;
                }
            }
            let k_max = (mx - s) / d + 1;
            if k_max < hi {
                hi = k_max;
            }
        } else {
            if s < mn {
                return None;
            }
            let nd = -d;
            if s > mx {
                let k_min = (s - mx + nd - 1) / nd;
                if k_min > lo {
                    lo = k_min;
                }
            }
            let k_max = (s - mn) / nd + 1;
            if k_max < hi {
                hi = k_max;
            }
        }
        if lo >= hi {
            return None;
        }
    }
    let x_l = px_x0 + lo as i32;
    let x_r = px_x0 + hi as i32;
    Some((x_l, x_r))
}

#[cfg(test)]
pub fn fill_rect_transformed(
    dst: &mut TexturePixelsMut<'_>,
    phys_rect: Rect,
    phys_clip: Rect,
    tf: &Transform,
    color: &Color,
    opa: u8,
) {
    fill_rect_transformed_with_origin(dst, phys_rect, phys_clip, tf, color, opa, false, (0, 0));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fill_rect_transformed_with_origin(
    dst: &mut TexturePixelsMut<'_>,
    phys_rect: Rect,
    phys_clip: Rect,
    tf: &Transform,
    color: &Color,
    opa: u8,
    fast_blend_565: bool,
    origin: (u16, u16),
) {
    let effective_opa = ((u16::from(color.a) * u16::from(opa) + 127) / 255) as u8;
    if effective_opa == 0 || phys_rect.w <= Fixed::ZERO || phys_rect.h <= Fixed::ZERO {
        return;
    }
    let Some(inv) = tf.inverse() else { return };
    let (ox, oy) = (i32::from(origin.0), i32::from(origin.1));
    let bbox = tf.apply_rect_bbox(phys_rect);
    let Some(draw_area) = bbox.intersect(&phys_clip) else {
        return;
    };
    let screen = Rect::new(ox, oy, i32::from(dst.width()), i32::from(dst.height()));
    let Some(draw_area) = draw_area.intersect(&screen) else {
        return;
    };
    let (px_x0, px_y0, px_x1, px_y1) = draw_area.pixel_bounds();
    let rx0 = phys_rect.x;
    let ry0 = phys_rect.y;
    let rx1 = phys_rect.x + phys_rect.w;
    let ry1 = phys_rect.y + phys_rect.h;
    for py in px_y0..px_y1 {
        let Some((x_l, x_r)) = transformed_row_span(&inv, py, px_x0, px_x1, rx0, rx1, ry0, ry1)
        else {
            continue;
        };
        let local_y = py - oy;
        super::rect_fill::fill_axis_aligned_with_quality(
            dst,
            x_l - ox,
            local_y,
            x_r - ox,
            local_y + 1,
            color,
            effective_opa,
            fast_blend_565,
        );
    }
}

/// Texture blit under an arbitrary transform. Uses nearest-neighbour
/// inverse sampling; matches the existing identity blit sampling
/// semantics so rotating a sprite 0° degenerates to the old output.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn blit_transformed(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    src_rect: &Rect,
    phys_dst_rect: Rect,
    phys_clip: Rect,
    tf: &Transform,
    opa: u8,
) {
    blit_transformed_with_origin(
        dst,
        src,
        src_rect,
        phys_dst_rect,
        phys_clip,
        tf,
        opa,
        false,
        (0, 0),
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn blit_transformed_with_origin(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    src_rect: &Rect,
    phys_dst_rect: Rect,
    phys_clip: Rect,
    tf: &Transform,
    opa: u8,
    fast_blend_565: bool,
    origin: (u16, u16),
) {
    if opa == 0 {
        return;
    }
    let Some(inv) = tf.inverse() else { return };
    let (ox, oy) = (i32::from(origin.0), i32::from(origin.1));
    let bbox = tf.apply_rect_bbox(phys_dst_rect);
    let Some(draw_area) = bbox.intersect(&phys_clip) else {
        return;
    };
    let screen = Rect::new(ox, oy, i32::from(dst.width()), i32::from(dst.height()));
    let Some(draw_area) = draw_area.intersect(&screen) else {
        return;
    };
    let (dx0, dy0, dx1, dy1) = draw_area.pixel_bounds();

    let (sx0, sy0, sx1, sy1) = src_rect.pixel_bounds();
    let (Ok(sw), Ok(sh)) = (u16::try_from(sx1 - sx0), u16::try_from(sy1 - sy0)) else {
        return;
    };
    let dst_x0 = phys_dst_rect.x;
    let dst_y0 = phys_dst_rect.y;
    let dst_w = phys_dst_rect.w;
    let dst_h = phys_dst_rect.h;
    if dst_w <= Fixed::ZERO || dst_h <= Fixed::ZERO || sw == 0 || sh == 0 {
        return;
    }
    let dst_x1 = dst_x0 + dst_w;
    let dst_y1 = dst_y0 + dst_h;

    // Exact rational Euclidean DDA stepping: zero per-pixel divisions,
    // zero Q32.32 drift, and u32 remainder never overflows (2 * i32::MAX < u32::MAX).
    let den_u = dst_w.to_bits() as u32;
    let den_v = dst_h.to_bits() as u32;
    let den_u_i128 = i128::from(den_u);
    let den_v_i128 = i128::from(den_v);
    let num_step_u = i128::from(inv.m00.to_bits()) * i128::from(sw);
    let step_qu = num_step_u.div_euclid(den_u_i128) as i32;
    let step_ru = num_step_u.rem_euclid(den_u_i128) as u32;
    let num_step_v = i128::from(inv.m10.to_bits()) * i128::from(sh);
    let step_qv = num_step_v.div_euclid(den_v_i128) as i32;
    let step_rv = num_step_v.rem_euclid(den_v_i128) as u32;

    let direct_bounds_ok = sx0 >= 0
        && sy0 >= 0
        && sx0 + i32::from(sw) <= i32::from(src.width())
        && sy0 + i32::from(sh) <= i32::from(src.height())
        && dst.alpha_mode() == AlphaMode::Opaque;
    let dst_fmt = dst.format();
    let src_fmt = direct_bounds_ok.then(|| src.direct_format()).flatten();

    for py in dy0..dy1 {
        let Some((x_l, x_r)) =
            transformed_row_span(&inv, py, dx0, dx1, dst_x0, dst_x1, dst_y0, dst_y1)
        else {
            continue;
        };
        let py_f = Fixed::from_int(py) + Fixed::HALF;
        let dp0 = inv.apply_point(Point {
            x: Fixed::from_int(x_l) + Fixed::HALF,
            y: py_f,
        });
        let u0 = dp0.x - dst_x0;
        let v0 = dp0.y - dst_y0;
        let num0_u = i128::from(u0.to_bits()) * i128::from(sw);
        let mut qu = sx0.wrapping_add(num0_u.div_euclid(den_u_i128) as i32);
        let mut ru = num0_u.rem_euclid(den_u_i128) as u32;
        let num0_v = i128::from(v0.to_bits()) * i128::from(sh);
        let mut qv = sy0.wrapping_add(num0_v.div_euclid(den_v_i128) as i32);
        let mut rv = num0_v.rem_euclid(den_v_i128) as u32;

        let count = (x_r - x_l) as usize;
        let local_y = py - oy;
        let local_xl = x_l - ox;
        match (src_fmt, dst_fmt) {
            (Some(ColorFormat::RGB565Swapped), ColorFormat::RGB565Swapped)
            | (Some(ColorFormat::RGB565), ColorFormat::RGB565)
                if opa == 255 =>
            {
                let src_stride = src.stride();
                let src_bytes = src.bytes();
                let dst_off = local_y as usize * dst.stride() + local_xl as usize * 2;
                let dst_row = &mut dst.bytes_mut()[dst_off..dst_off + count * 2];
                for dst_px in dst_row.chunks_exact_mut(2) {
                    let so = qv as usize * src_stride + qu as usize * 2;
                    dst_px[0] = src_bytes[so];
                    dst_px[1] = src_bytes[so + 1];
                    qu = qu.wrapping_add(step_qu);
                    ru += step_ru;
                    if ru >= den_u {
                        ru -= den_u;
                        qu = qu.wrapping_add(1);
                    }
                    qv = qv.wrapping_add(step_qv);
                    rv += step_rv;
                    if rv >= den_v {
                        rv -= den_v;
                        qv = qv.wrapping_add(1);
                    }
                }
            }
            (Some(ColorFormat::RGB565Swapped), ColorFormat::RGB565Swapped)
            | (Some(ColorFormat::RGB565), ColorFormat::RGB565) => {
                let swapped = dst_fmt == ColorFormat::RGB565Swapped;
                let src_stride = src.stride();
                let src_bytes = src.bytes();
                let dst_off = local_y as usize * dst.stride() + local_xl as usize * 2;
                let dst_row = &mut dst.bytes_mut()[dst_off..dst_off + count * 2];
                for dst_px in dst_row.chunks_exact_mut(2) {
                    let so = qv as usize * src_stride + qu as usize * 2;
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
                    qu = qu.wrapping_add(step_qu);
                    ru += step_ru;
                    if ru >= den_u {
                        ru -= den_u;
                        qu = qu.wrapping_add(1);
                    }
                    qv = qv.wrapping_add(step_qv);
                    rv += step_rv;
                    if rv >= den_v {
                        rv -= den_v;
                        qv = qv.wrapping_add(1);
                    }
                }
            }
            (Some(ColorFormat::RGBA8888), ColorFormat::RGB565 | ColorFormat::RGB565Swapped) => {
                let swapped = dst_fmt == ColorFormat::RGB565Swapped;
                let src_stride = src.stride();
                let src_bytes = src.bytes();
                let dst_off = local_y as usize * dst.stride() + local_xl as usize * 2;
                let dst_row = &mut dst.bytes_mut()[dst_off..dst_off + count * 2];
                for dst_px in dst_row.chunks_exact_mut(2) {
                    let so = qv as usize * src_stride + qu as usize * 4;
                    let a = src_bytes[so + 3];
                    if a != 0 {
                        let alpha = if opa == 255 {
                            a
                        } else {
                            ((u16::from(a) * u16::from(opa) + 127) / 255) as u8
                        };
                        if alpha == 255 {
                            let packed = pack_565(
                                &Color::rgb(src_bytes[so], src_bytes[so + 1], src_bytes[so + 2]),
                                swapped,
                            );
                            dst_px[0] = packed[0];
                            dst_px[1] = packed[1];
                        } else if alpha > 0 {
                            let c = Color::rgb(src_bytes[so], src_bytes[so + 1], src_bytes[so + 2]);
                            if fast_blend_565 {
                                blend_565_pixel_fast(dst_px, &c, alpha, swapped);
                            } else {
                                blend_565_pixel(dst_px, &c, alpha, swapped);
                            }
                        }
                    }
                    qu = qu.wrapping_add(step_qu);
                    ru += step_ru;
                    if ru >= den_u {
                        ru -= den_u;
                        qu = qu.wrapping_add(1);
                    }
                    qv = qv.wrapping_add(step_qv);
                    rv += step_rv;
                    if rv >= den_v {
                        rv -= den_v;
                        qv = qv.wrapping_add(1);
                    }
                }
            }
            _ => {
                for px in x_l..x_r {
                    let c = src.get_pixel(qu, qv);
                    if c.a != 0 {
                        let alpha = if opa == 255 {
                            c.a
                        } else {
                            ((u16::from(c.a) * u16::from(opa) + 127) / 255) as u8
                        };
                        if alpha == 255 {
                            dst.set_pixel(px - ox, local_y, &c);
                        } else if alpha > 0 {
                            dst.blend_pixel_int(px - ox, local_y, &c, alpha);
                        }
                    }
                    qu = qu.wrapping_add(step_qu);
                    ru += step_ru;
                    if ru >= den_u {
                        ru -= den_u;
                        qu = qu.wrapping_add(1);
                    }
                    qv = qv.wrapping_add(step_qv);
                    rv += step_rv;
                    if rv >= den_v {
                        rv -= den_v;
                        qv = qv.wrapping_add(1);
                    }
                }
            }
        }
    }
}

#[inline]
pub fn offset_rect(r: &Rect, tx: Fixed, ty: Fixed) -> Rect {
    if tx == Fixed::ZERO && ty == Fixed::ZERO {
        return *r;
    }
    Rect {
        x: r.x + tx,
        y: r.y + ty,
        w: r.w,
        h: r.h,
    }
}

#[inline]
pub fn offset_point(p: &Point, tx: Fixed, ty: Fixed) -> Point {
    Point {
        x: p.x + tx,
        y: p.y + ty,
    }
}
