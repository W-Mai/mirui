//! Depth-tested camera-space quads and ribbon segments.

use super::{DepthSegment, Projection, SceneCanvas, TexturedQuad};
use mirui::types::{Fixed, Fixed64};

type V3 = [Fixed; 3];
type Uv = [Fixed64; 2];

/// Precomputed `f32` perspective projection constants for hardware-FPU fast quad rasterization.
#[derive(Clone, Copy)]
pub(crate) struct FastProj {
    pub(crate) persp: f32,
    pub(crate) inv_persp_q8: f32,
    pub(crate) slope: f32,
    pub(crate) scale: f32,
    pub(crate) cx: f32,
    pub(crate) cy: f32,
}

impl FastProj {
    #[inline]
    pub(crate) fn from_projection(p: &Projection) -> Self {
        let persp = (p.perspective.to_bits() as f32) * (1.0 / 65536.0);
        let inv_persp_q8 = if persp != 0.0 { 256.0 / persp } else { 0.0 };
        Self {
            persp,
            inv_persp_q8,
            slope: p.slope.to_f32(),
            scale: p.scale.to_f32(),
            cx: p.center[0].to_f32(),
            cy: p.center[1].to_f32(),
        }
    }
}

#[inline(always)]
fn ceil_f32(v: f32) -> i32 {
    let i = v as i32;
    if v > i as f32 { i + 1 } else { i }
}

#[inline(always)]
fn floor_f32(v: f32) -> i32 {
    let i = v as i32;
    if v < i as f32 { i - 1 } else { i }
}

/// Hardware-FPU `f32` perspective quad rasterizer with exact scanline span walking.
/// When `WBUF == true`, writes an exact screen-space linear `1/W` depth key into `tile.depth`
/// so even huge steep perspective triangles need ZERO per-pixel or per-scanline divisions.
/// Minimum perspective strength required to enable the linear `1/W` depth key.
/// Telephoto views below this threshold fall back to true `Z` depth to avoid
/// `f32` quantization in `1 / (1 + persp * y)`.
pub(crate) const MIN_WBUF_PERSP: f32 = 1e-3;

const WBUF_TOP: f32 = 9.0;
const WBUF_SCALE: f32 = 134_217_728.0; // 2^27

#[inline(always)]
fn write_span_u16(
    color_bytes: &mut [u8],
    depth_slice: &mut [Fixed],
    mut step: impl FnMut(&mut Fixed) -> Option<u16>,
) {
    #[cfg(target_endian = "little")]
    {
        // SAFETY: reinterpreting an aligned `[u8]` interior as `[u16]` is valid
        // because all `u16` bit patterns are valid; little-endian matches `to_le_bytes`.
        let (head, mid, tail) = unsafe { color_bytes.align_to_mut::<u16>() };
        if head.is_empty() && tail.is_empty() {
            for (d_slot, c_slot) in depth_slice.iter_mut().zip(mid.iter_mut()) {
                if let Some(px) = step(d_slot) {
                    *c_slot = px;
                }
            }
            return;
        }
    }
    for (d_slot, c_chunk) in depth_slice
        .iter_mut()
        .zip(color_bytes.as_chunks_mut::<2>().0)
    {
        if let Some(px) = step(d_slot) {
            *c_chunk = px.to_le_bytes();
        }
    }
}

#[inline(always)]
fn write_span_u32(
    color_bytes: &mut [u8],
    depth_slice: &mut [Fixed],
    mut step: impl FnMut(&mut Fixed) -> Option<u32>,
) {
    #[cfg(target_endian = "little")]
    {
        // SAFETY: reinterpreting an aligned `[u8]` interior as `[u32]` is valid
        // because all `u32` bit patterns are valid; little-endian matches `to_le_bytes`.
        let (head, mid, tail) = unsafe { color_bytes.align_to_mut::<u32>() };
        if head.is_empty() && tail.is_empty() {
            for (d_slot, c_slot) in depth_slice.iter_mut().zip(mid.iter_mut()) {
                if let Some(px) = step(d_slot) {
                    *c_slot = px;
                }
            }
            return;
        }
    }
    for (d_slot, c_chunk) in depth_slice
        .iter_mut()
        .zip(color_bytes.as_chunks_mut::<4>().0)
    {
        if let Some(px) = step(d_slot) {
            *c_chunk = px.to_le_bytes();
        }
    }
}

#[inline(always)]
pub(crate) fn rgba_le_to_rgb565(rgba: u32) -> u16 {
    let [r, g, b, _] = rgba.to_le_bytes();
    ((u16::from(r >> 3)) << 11) | ((u16::from(g >> 2)) << 5) | u16::from(b >> 3)
}

#[inline(always)]
pub(crate) fn draw_quad_f32<const WBUF: bool, const RGB565: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    corners: [[f32; 3]; 4],
    color: u32,
) {
    const {
        assert!(WBUF || !RGB565, "RGB565 quad rasterization requires WBUF");
    }
    if WBUF && RGB565 {
        draw_quad_f32_wbuf_565(tile, fp, corners, color);
    } else if WBUF {
        draw_quad_f32_wbuf(tile, fp, corners, color);
    } else {
        draw_quad_f32_depth(tile, fp, corners, color);
    }
}

#[inline(never)]
fn draw_quad_f32_wbuf_565(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    corners: [[f32; 3]; 4],
    color: u32,
) {
    draw_quad_f32_impl::<true, true>(tile, fp, corners, color);
}

#[inline(never)]
fn draw_quad_f32_wbuf(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    corners: [[f32; 3]; 4],
    color: u32,
) {
    draw_quad_f32_impl::<true, false>(tile, fp, corners, color);
}

#[inline(never)]
fn draw_quad_f32_depth(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    corners: [[f32; 3]; 4],
    color: u32,
) {
    draw_quad_f32_impl::<false, false>(tile, fp, corners, color);
}

#[inline(always)]
fn draw_quad_f32_impl<const WBUF: bool, const RGB565: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    corners: [[f32; 3]; 4],
    color: u32,
) {
    if color >> 24 == 0 {
        return;
    }
    const NEAR: f32 = 0.12;
    let d = [
        1.0 + fp.persp * corners[0][1],
        1.0 + fp.persp * corners[1][1],
        1.0 + fp.persp * corners[2][1],
        1.0 + fp.persp * corners[3][1],
    ];
    let [x0, y0, x1, y1] = tile.color.clip;
    let project = |c: [f32; 3], denom: f32| -> [f32; 4] {
        let inv_d = 1.0 / denom;
        let s = fp.scale * inv_d;
        let sx = fp.cx + s * c[0];
        let sy = fp.cy - s * (c[2] + fp.slope * c[1]);
        let z_or_w = if WBUF {
            (WBUF_TOP - inv_d) * WBUF_SCALE
        } else {
            c[1] * 256.0
        };
        [sx, sy, z_or_w, inv_d]
    };

    if d[0] >= NEAR && d[1] >= NEAR && d[2] >= NEAR && d[3] >= NEAR {
        let p0 = project(corners[0], d[0]);
        let p1 = project(corners[1], d[1]);
        let p2 = project(corners[2], d[2]);
        let p3 = project(corners[3], d[3]);
        let min_x = p0[0].min(p1[0]).min(p2[0]).min(p3[0]);
        let max_x = p0[0].max(p1[0]).max(p2[0]).max(p3[0]);
        if max_x < x0 as f32 || min_x >= x1 as f32 {
            return;
        }
        let min_y = p0[1].min(p1[1]).min(p2[1]).min(p3[1]);
        let max_y = p0[1].max(p1[1]).max(p2[1]).max(p3[1]);
        if max_y < y0 as f32 || min_y >= y1 as f32 {
            return;
        }
        solid_tri_f32_scanline::<WBUF, RGB565>(tile, fp, p0, p1, p2, color);
        solid_tri_f32_scanline::<WBUF, RGB565>(tile, fp, p0, p2, p3, color);
        return;
    }

    if d[0] < NEAR && d[1] < NEAR && d[2] < NEAR && d[3] < NEAR {
        return;
    }

    // Near-plane polygon clip in `f32` (at most 5 vertices for a quad).
    let mut clipped = [[0.0f32; 4]; 6];
    let mut count = 0usize;
    let mut prev = corners[3];
    let mut prev_d = d[3];
    for i in 0..4 {
        let cur = corners[i];
        let cur_d = d[i];
        if (cur_d < NEAR && prev_d > NEAR) || (cur_d > NEAR && prev_d < NEAR) {
            let t = (NEAR - prev_d) / (cur_d - prev_d);
            let edge = [
                prev[0] + (cur[0] - prev[0]) * t,
                prev[1] + (cur[1] - prev[1]) * t,
                prev[2] + (cur[2] - prev[2]) * t,
            ];
            clipped[count] = project(edge, NEAR);
            count += 1;
        }
        if cur_d >= NEAR {
            clipped[count] = project(cur, cur_d);
            count += 1;
        }
        prev = cur;
        prev_d = cur_d;
    }
    for i in 2..count {
        solid_tri_f32_scanline::<WBUF, RGB565>(
            tile,
            fp,
            clipped[0],
            clipped[i - 1],
            clipped[i],
            color,
        );
    }
}

#[inline(always)]
fn solid_tri_f32_scanline<const WBUF: bool, const RGB565: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    color: u32,
) {
    if WBUF && RGB565 {
        solid_tri_f32_wbuf_565_inner(tile, fp, a, b, c, color);
    } else if WBUF {
        solid_tri_f32_wbuf_inner(tile, fp, a, b, c, color);
    } else {
        solid_tri_f32_depth_inner(tile, fp, a, b, c, color);
    }
}

#[inline(never)]
fn solid_tri_f32_wbuf_565_inner(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    color: u32,
) {
    solid_tri_f32_scanline_body::<true, true>(tile, fp, a, b, c, color);
}

#[inline(never)]
fn solid_tri_f32_wbuf_inner(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    color: u32,
) {
    solid_tri_f32_scanline_body::<true, false>(tile, fp, a, b, c, color);
}

#[inline(never)]
fn solid_tri_f32_depth_inner(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    color: u32,
) {
    solid_tri_f32_scanline_body::<false, false>(tile, fp, a, b, c, color);
}

#[inline(always)]
fn solid_tri_f32_scanline_body<const WBUF: bool, const RGB565: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    mut a: [f32; 4],
    mut b: [f32; 4],
    mut c: [f32; 4],
    color: u32,
) {
    let [cx0, cy0, cx1, cy1] = tile.color.clip;
    if a[1] > b[1] {
        core::mem::swap(&mut a, &mut b);
    }
    if b[1] > c[1] {
        core::mem::swap(&mut b, &mut c);
    }
    if a[1] > b[1] {
        core::mem::swap(&mut a, &mut b);
    }
    let total_h = c[1] - a[1];
    if total_h <= 1e-5 {
        return;
    }
    let y_start = ceil_f32(a[1] - 0.5).max(cy0);
    let y_end = (floor_f32(c[1] - 0.5) + 1).min(cy1);
    if y_start >= y_end {
        return;
    }

    let dx1 = b[0] - a[0];
    let dy1 = b[1] - a[1];
    let dx2 = c[0] - a[0];
    let dy2 = c[1] - a[1];
    let area = dx1 * dy2 - dy1 * dx2;
    if area.abs() <= 1e-5 {
        return;
    }
    let inv_area = 1.0 / area;

    let use_linear = WBUF || fp.persp == 0.0 || {
        let min_inv = a[3].min(b[3]).min(c[3]);
        let max_inv = a[3].max(b[3]).max(c[3]);
        max_inv <= min_inv * 1.06
    };

    let (dz_dx, dz_dy, dinv_dx, dinv_dy) = if use_linear {
        let dz1 = b[2] - a[2];
        let dz2 = c[2] - a[2];
        (
            (dz1 * dy2 - dz2 * dy1) * inv_area,
            (dx1 * dz2 - dx2 * dz1) * inv_area,
            0.0f32,
            0.0f32,
        )
    } else {
        let di1 = b[3] - a[3];
        let di2 = c[3] - a[3];
        (
            0.0f32,
            0.0f32,
            (di1 * dy2 - di2 * dy1) * inv_area,
            (dx1 * di2 - dx2 * di1) * inv_area,
        )
    };

    let inv_ac = 1.0 / total_h;
    let dx_ac = (c[0] - a[0]) * inv_ac;
    let h_ab = b[1] - a[1];
    let dx_ab = if h_ab > 1e-5 {
        (b[0] - a[0]) / h_ab
    } else {
        0.0
    };
    let h_bc = c[1] - b[1];
    let dx_bc = if h_bc > 1e-5 {
        (c[0] - b[0]) / h_bc
    } else {
        0.0
    };

    let pitch = tile.color.pitch;
    let ox = tile.color.origin[0];
    let oy = tile.color.origin[1];
    let color_native = color;
    let c565 = if RGB565 { rgba_le_to_rgb565(color) } else { 0 };

    for py in y_start..y_end {
        let yf = py as f32 + 0.5;
        let x_long = a[0] + (yf - a[1]) * dx_ac;
        let x_short = if yf < b[1] {
            if h_ab <= 1e-5 {
                b[0]
            } else {
                a[0] + (yf - a[1]) * dx_ab
            }
        } else if h_bc <= 1e-5 {
            b[0]
        } else {
            b[0] + (yf - b[1]) * dx_bc
        };
        let (xl, xr) = if x_long <= x_short {
            (x_long, x_short)
        } else {
            (x_short, x_long)
        };
        let sx0 = ceil_f32(xl - 0.5).max(cx0);
        let sx1 = (floor_f32(xr - 0.5) + 1).min(cx1);
        if sx0 >= sx1 {
            continue;
        }
        let row_idx = (py - oy) as usize * pitch + (sx0 - ox) as usize;
        let len = (sx1 - sx0) as usize;
        let depth_slice = &mut tile.depth[row_idx..row_idx + len];
        let xf0 = sx0 as f32 + 0.5 - a[0];
        let yf0 = yf - a[1];

        if WBUF && RGB565 {
            let byte_start = row_idx * 2;
            let color_bytes = &mut tile.color.bytes[byte_start..byte_start + len * 2];
            let mut w_acc = (a[2] + xf0 * dz_dx + yf0 * dz_dy) as i32;
            let dw_step = dz_dx as i32;
            write_span_u16(color_bytes, depth_slice, |d_slot| {
                let w = w_acc;
                w_acc = w_acc.wrapping_add(dw_step);
                if w < d_slot.to_bits() {
                    *d_slot = Fixed::from_bits(w);
                    Some(c565)
                } else {
                    None
                }
            });
            continue;
        }

        let byte_start = row_idx * 4;
        let color_bytes = &mut tile.color.bytes[byte_start..byte_start + len * 4];

        if WBUF {
            let mut w_acc = (a[2] + xf0 * dz_dx + yf0 * dz_dy) as i32;
            let dw_step = dz_dx as i32;
            write_span_u32(color_bytes, depth_slice, |d_slot| {
                let w = w_acc;
                w_acc = w_acc.wrapping_add(dw_step);
                if w < d_slot.to_bits() {
                    *d_slot = Fixed::from_bits(w);
                    Some(color_native)
                } else {
                    None
                }
            });
        } else if use_linear {
            let mut z_acc = ((a[2] + xf0 * dz_dx + yf0 * dz_dy) * 256.0) as i32;
            let dz_q16 = (dz_dx * 256.0) as i32;
            write_span_u32(color_bytes, depth_slice, |d_slot| {
                let z_bits = z_acc >> 8;
                z_acc = z_acc.wrapping_add(dz_q16);
                if z_bits < d_slot.to_bits() {
                    *d_slot = Fixed::from_bits(z_bits);
                    Some(color_native)
                } else {
                    None
                }
            });
        } else {
            let mut inv_d = a[3] + xf0 * dinv_dx + yf0 * dinv_dy;
            write_span_u32(color_bytes, depth_slice, |d_slot| {
                let cur_inv = inv_d;
                inv_d += dinv_dx;
                if cur_inv > 1e-6 {
                    let z_bits = ((1.0 / cur_inv - 1.0) * fp.inv_persp_q8) as i32;
                    if z_bits < d_slot.to_bits() {
                        *d_slot = Fixed::from_bits(z_bits);
                        return Some(color_native);
                    }
                }
                None
            });
        }
    }
}

/// Hardware-FPU perspective textured quad rasterizer for flat sprite-stack layers.
/// Rasterizes an entire sprite layer (`w * h` texels) in 2 triangles instead of thousands of
/// individual voxel quads, with exact Early-Z before texture lookup and scanline-endpoint
/// perspective correction.
#[allow(clippy::too_many_arguments)]
#[inline(always)]
pub(crate) fn draw_textured_quad_f32<const WBUF: bool, const RGB565: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    corners: [[f32; 3]; 4],
    uvs: [[f32; 2]; 4],
    tex: &[u32],
    tex_w: usize,
    tex_h: usize,
) {
    const {
        assert!(
            WBUF || !RGB565,
            "RGB565 textured quad rasterization requires WBUF"
        );
    }
    if WBUF && RGB565 {
        draw_textured_quad_f32_wbuf_565(tile, fp, corners, uvs, tex, tex_w, tex_h);
    } else if WBUF {
        draw_textured_quad_f32_wbuf(tile, fp, corners, uvs, tex, tex_w, tex_h);
    } else {
        draw_textured_quad_f32_depth(tile, fp, corners, uvs, tex, tex_w, tex_h);
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn draw_textured_quad_f32_wbuf_565(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    corners: [[f32; 3]; 4],
    uvs: [[f32; 2]; 4],
    tex: &[u32],
    tex_w: usize,
    tex_h: usize,
) {
    draw_textured_quad_f32_impl::<true, true>(tile, fp, corners, uvs, tex, tex_w, tex_h);
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn draw_textured_quad_f32_wbuf(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    corners: [[f32; 3]; 4],
    uvs: [[f32; 2]; 4],
    tex: &[u32],
    tex_w: usize,
    tex_h: usize,
) {
    draw_textured_quad_f32_impl::<true, false>(tile, fp, corners, uvs, tex, tex_w, tex_h);
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn draw_textured_quad_f32_depth(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    corners: [[f32; 3]; 4],
    uvs: [[f32; 2]; 4],
    tex: &[u32],
    tex_w: usize,
    tex_h: usize,
) {
    draw_textured_quad_f32_impl::<false, false>(tile, fp, corners, uvs, tex, tex_w, tex_h);
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn draw_textured_quad_f32_impl<const WBUF: bool, const RGB565: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    corners: [[f32; 3]; 4],
    uvs: [[f32; 2]; 4],
    tex: &[u32],
    tex_w: usize,
    tex_h: usize,
) {
    let Some(tex_len) = tex_w.checked_mul(tex_h) else {
        return;
    };
    let Some(tex) = tex.get(..tex_len) else {
        return;
    };
    const NEAR: f32 = 0.12;
    let d = [
        1.0 + fp.persp * corners[0][1],
        1.0 + fp.persp * corners[1][1],
        1.0 + fp.persp * corners[2][1],
        1.0 + fp.persp * corners[3][1],
    ];
    let [x0, y0, x1, y1] = tile.color.clip;
    // Projected vertex: [sx, sy, z_or_w, inv_d, u * inv_d, v * inv_d]
    let project = |c: [f32; 3], uv: [f32; 2], denom: f32| -> [f32; 6] {
        let inv_d = 1.0 / denom;
        let s = fp.scale * inv_d;
        let sx = fp.cx + s * c[0];
        let sy = fp.cy - s * (c[2] + fp.slope * c[1]);
        let z_or_w = if WBUF {
            (WBUF_TOP - inv_d) * WBUF_SCALE
        } else {
            c[1] * 256.0
        };
        [sx, sy, z_or_w, inv_d, uv[0] * inv_d, uv[1] * inv_d]
    };

    if d[0] >= NEAR && d[1] >= NEAR && d[2] >= NEAR && d[3] >= NEAR {
        let p0 = project(corners[0], uvs[0], d[0]);
        let p1 = project(corners[1], uvs[1], d[1]);
        let p2 = project(corners[2], uvs[2], d[2]);
        let p3 = project(corners[3], uvs[3], d[3]);
        let min_x = p0[0].min(p1[0]).min(p2[0]).min(p3[0]);
        let max_x = p0[0].max(p1[0]).max(p2[0]).max(p3[0]);
        if max_x < x0 as f32 || min_x >= x1 as f32 {
            return;
        }
        let min_y = p0[1].min(p1[1]).min(p2[1]).min(p3[1]);
        let max_y = p0[1].max(p1[1]).max(p2[1]).max(p3[1]);
        if max_y < y0 as f32 || min_y >= y1 as f32 {
            return;
        }
        textured_tri_f32_scanline::<WBUF, RGB565>(tile, fp, p0, p1, p2, tex, tex_w, tex_h);
        textured_tri_f32_scanline::<WBUF, RGB565>(tile, fp, p0, p2, p3, tex, tex_w, tex_h);
        return;
    }

    if d[0] < NEAR && d[1] < NEAR && d[2] < NEAR && d[3] < NEAR {
        return;
    }

    let mut clipped = [[0.0f32; 6]; 6];
    let mut count = 0usize;
    let mut prev = corners[3];
    let mut prev_uv = uvs[3];
    let mut prev_d = d[3];
    for i in 0..4 {
        let cur = corners[i];
        let cur_uv = uvs[i];
        let cur_d = d[i];
        if (cur_d < NEAR && prev_d > NEAR) || (cur_d > NEAR && prev_d < NEAR) {
            let t = (NEAR - prev_d) / (cur_d - prev_d);
            let edge = [
                prev[0] + (cur[0] - prev[0]) * t,
                prev[1] + (cur[1] - prev[1]) * t,
                prev[2] + (cur[2] - prev[2]) * t,
            ];
            let uv = [
                prev_uv[0] + (cur_uv[0] - prev_uv[0]) * t,
                prev_uv[1] + (cur_uv[1] - prev_uv[1]) * t,
            ];
            clipped[count] = project(edge, uv, NEAR);
            count += 1;
        }
        if cur_d >= NEAR {
            clipped[count] = project(cur, cur_uv, cur_d);
            count += 1;
        }
        prev = cur;
        prev_uv = cur_uv;
        prev_d = cur_d;
    }
    for i in 2..count {
        textured_tri_f32_scanline::<WBUF, RGB565>(
            tile,
            fp,
            clipped[0],
            clipped[i - 1],
            clipped[i],
            tex,
            tex_w,
            tex_h,
        );
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn textured_tri_f32_scanline<const WBUF: bool, const RGB565: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    a: [f32; 6],
    b: [f32; 6],
    c: [f32; 6],
    tex: &[u32],
    tex_w: usize,
    tex_h: usize,
) {
    const {
        assert!(
            WBUF || !RGB565,
            "RGB565 textured quad rasterization requires WBUF"
        );
    }
    if WBUF && RGB565 {
        textured_tri_f32_wbuf_565_inner(tile, fp, a, b, c, tex, tex_w, tex_h);
    } else if WBUF {
        textured_tri_f32_wbuf_inner(tile, fp, a, b, c, tex, tex_w, tex_h);
    } else {
        textured_tri_f32_depth_inner(tile, fp, a, b, c, tex, tex_w, tex_h);
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn textured_tri_f32_wbuf_565_inner(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    a: [f32; 6],
    b: [f32; 6],
    c: [f32; 6],
    tex: &[u32],
    tex_w: usize,
    tex_h: usize,
) {
    textured_tri_f32_scanline_body::<true, true>(tile, fp, a, b, c, tex, tex_w, tex_h);
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn textured_tri_f32_wbuf_inner(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    a: [f32; 6],
    b: [f32; 6],
    c: [f32; 6],
    tex: &[u32],
    tex_w: usize,
    tex_h: usize,
) {
    textured_tri_f32_scanline_body::<true, false>(tile, fp, a, b, c, tex, tex_w, tex_h);
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn textured_tri_f32_depth_inner(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    a: [f32; 6],
    b: [f32; 6],
    c: [f32; 6],
    tex: &[u32],
    tex_w: usize,
    tex_h: usize,
) {
    textured_tri_f32_scanline_body::<false, false>(tile, fp, a, b, c, tex, tex_w, tex_h);
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn textured_tri_f32_scanline_body<const WBUF: bool, const RGB565: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    fp: &FastProj,
    mut a: [f32; 6],
    mut b: [f32; 6],
    mut c: [f32; 6],
    tex: &[u32],
    tex_w: usize,
    tex_h: usize,
) {
    let [cx0, cy0, cx1, cy1] = tile.color.clip;
    if a[1] > b[1] {
        core::mem::swap(&mut a, &mut b);
    }
    if b[1] > c[1] {
        core::mem::swap(&mut b, &mut c);
    }
    if a[1] > b[1] {
        core::mem::swap(&mut a, &mut b);
    }
    let total_h = c[1] - a[1];
    if total_h <= 1e-5 {
        return;
    }
    let y_start = ceil_f32(a[1] - 0.5).max(cy0);
    let y_end = (floor_f32(c[1] - 0.5) + 1).min(cy1);
    if y_start >= y_end {
        return;
    }

    let dx1 = b[0] - a[0];
    let dy1 = b[1] - a[1];
    let dx2 = c[0] - a[0];
    let dy2 = c[1] - a[1];
    let area = dx1 * dy2 - dy1 * dx2;
    if area.abs() <= 1e-5 {
        return;
    }
    let inv_area = 1.0 / area;

    // Exact screen-space affine gradients for inv_d, u*inv_d, v*inv_d, and z_or_w.
    let grad = |va: f32, vb: f32, vc: f32| -> (f32, f32) {
        let d1 = vb - va;
        let d2 = vc - va;
        (
            (d1 * dy2 - d2 * dy1) * inv_area,
            (dx1 * d2 - dx2 * d1) * inv_area,
        )
    };
    let (dz_dx, dz_dy) = grad(a[2], b[2], c[2]);
    let (di_dx, di_dy) = grad(a[3], b[3], c[3]);
    let (du_dx, du_dy) = grad(a[4], b[4], c[4]);
    let (dv_dx, dv_dy) = grad(a[5], b[5], c[5]);

    let inv_ac = 1.0 / total_h;
    let dx_ac = (c[0] - a[0]) * inv_ac;
    let h_ab = b[1] - a[1];
    let dx_ab = if h_ab > 1e-5 {
        (b[0] - a[0]) / h_ab
    } else {
        0.0
    };
    let h_bc = c[1] - b[1];
    let dx_bc = if h_bc > 1e-5 {
        (c[0] - b[0]) / h_bc
    } else {
        0.0
    };

    let pitch = tile.color.pitch;
    let ox = tile.color.origin[0];
    let oy = tile.color.origin[1];

    for py in y_start..y_end {
        let yf = py as f32 + 0.5;
        let x_long = a[0] + (yf - a[1]) * dx_ac;
        let x_short = if yf < b[1] {
            if h_ab <= 1e-5 {
                b[0]
            } else {
                a[0] + (yf - a[1]) * dx_ab
            }
        } else if h_bc <= 1e-5 {
            b[0]
        } else {
            b[0] + (yf - b[1]) * dx_bc
        };
        let (xl, xr) = if x_long <= x_short {
            (x_long, x_short)
        } else {
            (x_short, x_long)
        };
        let sx0 = ceil_f32(xl - 0.5).max(cx0);
        let sx1 = (floor_f32(xr - 0.5) + 1).min(cx1);
        if sx0 >= sx1 {
            continue;
        }
        let len = (sx1 - sx0) as usize;
        let row_idx = (py - oy) as usize * pitch + (sx0 - ox) as usize;
        let depth_slice = &mut tile.depth[row_idx..row_idx + len];

        let xf0 = sx0 as f32 + 0.5 - a[0];
        let yf0 = yf - a[1];
        let inv0 = a[3] + xf0 * di_dx + yf0 * di_dy;
        let uw0 = a[4] + xf0 * du_dx + yf0 * du_dy;
        let vw0 = a[5] + xf0 * dv_dx + yf0 * dv_dy;
        if inv0 <= 1e-6 {
            continue;
        }
        let r0 = 1.0 / inv0;
        let u0 = uw0 * r0;
        let v0 = vw0 * r0;

        let (du_q16, dv_q16, z0_val, dz_val) = if len > 1 {
            let span_f = (len - 1) as f32;
            let inv1 = inv0 + span_f * di_dx;
            if inv1 <= 1e-6 {
                continue;
            }
            let r1 = 1.0 / inv1;
            let u1 = (uw0 + span_f * du_dx) * r1;
            let v1 = (vw0 + span_f * dv_dx) * r1;
            let inv_span = 65536.0 / span_f;
            if WBUF {
                let w0 = (a[2] + xf0 * dz_dx + yf0 * dz_dy) as i32;
                (
                    ((u1 - u0) * inv_span) as i32,
                    ((v1 - v0) * inv_span) as i32,
                    w0,
                    dz_dx as i32,
                )
            } else {
                let z0 = ((r0 - 1.0) * fp.inv_persp_q8 * 256.0) as i32;
                let z1 = ((r1 - 1.0) * fp.inv_persp_q8 * 256.0) as i32;
                (
                    ((u1 - u0) * inv_span) as i32,
                    ((v1 - v0) * inv_span) as i32,
                    z0,
                    ((z1 - z0) as f32 / span_f) as i32,
                )
            }
        } else if WBUF {
            (0, 0, (a[2] + xf0 * dz_dx + yf0 * dz_dy) as i32, 0)
        } else {
            (0, 0, ((r0 - 1.0) * fp.inv_persp_q8 * 256.0) as i32, 0)
        };

        let mut u_acc = (u0 * 65536.0) as i32;
        let mut v_acc = (v0 * 65536.0) as i32;
        let mut d_acc = z0_val;

        if RGB565 {
            let byte_start = row_idx * 2;
            let color_bytes = &mut tile.color.bytes[byte_start..byte_start + len * 2];
            write_span_u16(color_bytes, depth_slice, |d_slot| {
                let z_bits = d_acc;
                let ui = (u_acc >> 16) as usize;
                let vi = (v_acc >> 16) as usize;
                d_acc = d_acc.wrapping_add(dz_val);
                u_acc = u_acc.wrapping_add(du_q16);
                v_acc = v_acc.wrapping_add(dv_q16);
                if z_bits < d_slot.to_bits()
                    && ui < tex_w
                    && vi < tex_h
                    && let Some(&px) = tex.get(vi * tex_w + ui)
                    && px != 0
                {
                    *d_slot = Fixed::from_bits(z_bits);
                    Some(px as u16)
                } else {
                    None
                }
            });
            continue;
        }

        let byte_start = row_idx * 4;
        let color_bytes = &mut tile.color.bytes[byte_start..byte_start + len * 4];
        write_span_u32(color_bytes, depth_slice, |d_slot| {
            let z_bits = if WBUF { d_acc } else { d_acc >> 8 };
            let ui = (u_acc >> 16) as usize;
            let vi = (v_acc >> 16) as usize;
            d_acc = d_acc.wrapping_add(dz_val);
            u_acc = u_acc.wrapping_add(du_q16);
            v_acc = v_acc.wrapping_add(dv_q16);
            if z_bits < d_slot.to_bits()
                && ui < tex_w
                && vi < tex_h
                && let Some(&px) = tex.get(vi * tex_w + ui)
                && px != 0
            {
                *d_slot = Fixed::from_bits(z_bits);
                Some(px)
            } else {
                None
            }
        });
    }
}

pub(crate) fn draw_quad(
    tile: &mut SceneCanvas<'_, '_>,
    p: &Projection,
    corners: [V3; 4],
    color: u32,
) {
    if p.perspective == Fixed64::ZERO {
        let [a, b, c, d] = corners.map(|[right, depth, up]| {
            let [x, y] = p.screen_point(right, up + p.slope * depth, p.scale);
            [x, y, depth]
        });
        solid_triangle::<false>(tile, [a, b, c], [1; 3], color);
        solid_triangle::<false>(tile, [a, c, d], [1; 3], color);
        return;
    }
    let mut clipped = [[Fixed::ZERO; 4]; 8];
    let mut dummy = [(); 8];
    let count = clip_near_polygon(
        p,
        corners,
        [(); 4],
        &mut clipped,
        &mut dummy,
        |_, _, _, _, _| (),
    );
    for i in 2..count {
        let points = [clipped[0], clipped[i - 1], clipped[i]];
        let weights = perspective_weights(points.map(|v| v[3]));
        solid_triangle::<true>(tile, points.map(|[x, y, z, _]| [x, y, z]), weights, color);
    }
}

pub(crate) fn draw_depth_segment(
    tile: &mut SceneCanvas<'_, '_>,
    p: &Projection,
    segment: DepthSegment,
) {
    if segment.color >> 24 == 0 {
        return;
    }
    let perspective = !p.perspective.is_zero();
    let Some((sa, sb)) = clip_near_segment(
        p,
        segment.endpoints[0].to_internal(),
        segment.endpoints[1].to_internal(),
    ) else {
        return;
    };
    let hw = segment.width_px.max(Fixed::ONE) / 2;
    let dx = Fixed64::from(sb[0] - sa[0]);
    let dy = Fixed64::from(sb[1] - sa[1]);
    let len_sq = dx.mul_wide(dx) + dy.mul_wide(dy);
    if len_sq <= Fixed64::from_ratio(1, 1024) {
        let depth = sa[2].min(sb[2]);
        let [x, y] = [sa[0], sa[1]];
        let p0 = [x - hw, y - hw, depth];
        let p1 = [x + hw, y - hw, depth];
        let p2 = [x + hw, y + hw, depth];
        let p3 = [x - hw, y + hw, depth];
        blend_triangle::<false>(tile, [p0, p1, p2], [1; 3], segment);
        blend_triangle::<false>(tile, [p0, p2, p3], [1; 3], segment);
        return;
    }
    let len = len_sq.sqrt();
    let nx = (-dy).div_wide(len);
    let ny = dx.div_wide(len);
    let ox = nx.mul_wide(Fixed64::from(hw)).to_fixed();
    let oy = ny.mul_wide(Fixed64::from(hw)).to_fixed();
    let quad = [
        [sa[0] + ox, sa[1] + oy, sa[2], sa[3]],
        [sb[0] + ox, sb[1] + oy, sb[2], sb[3]],
        [sb[0] - ox, sb[1] - oy, sb[2], sb[3]],
        [sa[0] - ox, sa[1] - oy, sa[2], sa[3]],
    ];
    for tri in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
        let verts = tri.map(|[x, y, z, _]| [x, y, z]);
        if perspective {
            let weights = perspective_weights(tri.map(|v| v[3]));
            blend_triangle::<true>(tile, verts, weights, segment);
        } else {
            blend_triangle::<false>(tile, verts, [1; 3], segment);
        }
    }
}

pub(crate) fn draw_textured_quad(
    tile: &mut SceneCanvas<'_, '_>,
    p: &Projection,
    quad: TexturedQuad,
    mut sampler: impl FnMut(Fixed64, Fixed64, Fixed) -> u32,
) {
    let corners = quad.corners.map(super::CameraPoint::to_internal);
    let uvs = quad.uvs;
    if p.perspective == Fixed64::ZERO {
        let [a, b, c, d] = corners.map(|[right, depth, up]| {
            let [x, y] = p.screen_point(right, up + p.slope * depth, p.scale);
            [x, y, depth]
        });
        textured_triangle::<false>(
            tile,
            [a, b, c],
            [1; 3],
            [uvs[0], uvs[1], uvs[2]],
            &quad,
            &mut sampler,
        );
        textured_triangle::<false>(
            tile,
            [a, c, d],
            [1; 3],
            [uvs[0], uvs[2], uvs[3]],
            &quad,
            &mut sampler,
        );
        return;
    }
    let mut clipped_pos = [[Fixed::ZERO; 4]; 8];
    let mut clipped_uv = [[Fixed64::ZERO; 2]; 8];
    let count = clip_near_polygon(
        p,
        corners,
        uvs,
        &mut clipped_pos,
        &mut clipped_uv,
        interp_uv,
    );
    for i in 2..count {
        let points = [clipped_pos[0], clipped_pos[i - 1], clipped_pos[i]];
        let tri_uvs = [clipped_uv[0], clipped_uv[i - 1], clipped_uv[i]];
        let weights = perspective_weights(points.map(|v| v[3]));
        textured_triangle::<true>(
            tile,
            points.map(|[x, y, z, _]| [x, y, z]),
            weights,
            tri_uvs,
            &quad,
            &mut sampler,
        );
    }
}

/// Symmetric `u64` fixed-point interpolation: swapping `(a, w_a)` and `(b, w_b)`
/// yields bit-for-bit identical results and cannot overflow `u64`.
#[inline]
fn lerp_fixed_symmetric(a: Fixed, b: Fixed, w_a: u64, w_b: u64, total: u64) -> Fixed {
    let ab = a.to_bits();
    let bb = b.to_bits();
    let (lo, w_hi) = if ab <= bb {
        (i64::from(ab), w_b)
    } else {
        (i64::from(bb), w_a)
    };
    let diff = u64::from(ab.abs_diff(bb));
    // `diff <= u32::MAX` and `w_hi <= u32::MAX`, so `diff * w_hi <= (2^32 - 1)^2 < u64::MAX`.
    let delta = (diff * w_hi) / total;
    Fixed::from_bits((lo + delta as i64) as i32)
}

/// Symmetric `u64` Q48.16 interpolation: swapping `(a, w_a)` and `(b, w_b)`
/// yields bit-for-bit identical results without overflowing `u64`.
#[inline]
fn lerp_fixed64_symmetric(a: Fixed64, b: Fixed64, w_a: u64, w_b: u64, total: u64) -> Fixed64 {
    let ab = a.to_bits();
    let bb = b.to_bits();
    let (lo, w_hi) = if ab <= bb { (ab, w_b) } else { (bb, w_a) };
    let diff = ab.abs_diff(bb);
    let shift = (64 - total.leading_zeros()).saturating_sub(31);
    let tot = (total >> shift).max(1);
    let w = (w_hi >> shift).min(tot);
    let q = diff / tot;
    let r = diff % tot;
    // `r < tot < 2^31` and `w <= tot < 2^31`, so `r * w < 2^62 < u64::MAX`,
    // and `q * w + (r * w) / tot <= q * tot + r == diff`, so `delta <= diff`.
    let delta = q * w + (r * w) / tot;
    Fixed64::from_bits(lo.wrapping_add_unsigned(delta))
}

fn interp_uv(prev: Uv, current: Uv, prev_weight: u64, current_weight: u64, total: u64) -> Uv {
    core::array::from_fn(|i| {
        lerp_fixed64_symmetric(prev[i], current[i], prev_weight, current_weight, total)
    })
}

#[derive(Clone, Copy)]
pub(crate) struct ClipVertex<A> {
    pub(crate) pos: V3,
    pub(crate) denom: Fixed,
    pub(crate) attr: A,
}

/// Shared edges arrive from opposite directions on neighbouring faces.
/// Interpolate once in ordered `u64` fixed-point differences so large world
/// coordinates never overflow and both directions round to the exact same
/// clipped vertex and attributes.
pub(crate) fn clip_near_vertex<A: Copy>(
    prev: ClipVertex<A>,
    current: ClipVertex<A>,
    near: Fixed,
    interp_attr: impl Fn(A, A, u64, u64, u64) -> A,
) -> (V3, A) {
    let prev_weight = u64::from(current.denom.to_bits().abs_diff(near.to_bits()));
    let current_weight = u64::from(prev.denom.to_bits().abs_diff(near.to_bits()));
    let total = prev_weight + current_weight;
    if total == 0 {
        return (prev.pos, prev.attr);
    }
    let pos = core::array::from_fn(|i| {
        lerp_fixed_symmetric(
            prev.pos[i],
            current.pos[i],
            prev_weight,
            current_weight,
            total,
        )
    });
    let attr = interp_attr(prev.attr, current.attr, prev_weight, current_weight, total);
    (pos, attr)
}

pub(crate) fn clip_near_point(prev: V3, last: Fixed, current: V3, d: Fixed, near: Fixed) -> V3 {
    clip_near_vertex(
        ClipVertex {
            pos: prev,
            denom: last,
            attr: (),
        },
        ClipVertex {
            pos: current,
            denom: d,
            attr: (),
        },
        near,
        |_, _, _, _, _| (),
    )
    .0
}

fn clip_near_polygon<A: Copy>(
    p: &Projection,
    corners: [V3; 4],
    attrs: [A; 4],
    out_pos: &mut [[Fixed; 4]; 8],
    out_attr: &mut [A; 8],
    interp_attr: impl Fn(A, A, u64, u64, u64) -> A,
) -> usize {
    let mut count = 0;
    let mut prev_pos = corners[3];
    let mut prev_attr = attrs[3];
    let denom = |v: V3| Fixed::ONE + p.apply_perspective(v[1]);
    let mut last = denom(prev_pos);
    let near = Projection::NEAR_DENOMINATOR;
    let mut add = |v: V3, d: Fixed, attr: A| {
        let [right, depth, up] = v;
        let [x, y] = p.screen_point(right, up + p.slope * depth, p.scale / d);
        out_pos[count] = [x, y, depth, d];
        out_attr[count] = attr;
        count += 1;
    };
    for (current_pos, current_attr) in corners.into_iter().zip(attrs) {
        let d = denom(current_pos);
        if (d < near && last > near) || (d > near && last < near) {
            let (edge_pos, edge_attr) = clip_near_vertex(
                ClipVertex {
                    pos: prev_pos,
                    denom: last,
                    attr: prev_attr,
                },
                ClipVertex {
                    pos: current_pos,
                    denom: d,
                    attr: current_attr,
                },
                near,
                &interp_attr,
            );
            add(edge_pos, near, edge_attr);
        }
        if d >= near {
            add(current_pos, d, current_attr);
        }
        prev_pos = current_pos;
        prev_attr = current_attr;
        last = d;
    }
    count
}

/// Clips a camera-space `[right, depth, up]` segment against the near plane and
/// returns projected `[screen_x, screen_y, depth, denominator]` for both endpoints.
pub(crate) fn clip_near_segment(
    p: &Projection,
    mut a: V3,
    mut b: V3,
) -> Option<([Fixed; 4], [Fixed; 4])> {
    let perspective = !p.perspective.is_zero();
    let near = Projection::NEAR_DENOMINATOR;
    let (mut da, mut db) = if perspective {
        (
            Fixed::ONE + p.apply_perspective(a[1]),
            Fixed::ONE + p.apply_perspective(b[1]),
        )
    } else {
        (Fixed::ONE, Fixed::ONE)
    };
    if perspective {
        if da < near && db < near {
            return None;
        }
        if da < near {
            a = clip_near_point(a, da, b, db, near);
            da = near;
        } else if db < near {
            b = clip_near_point(a, da, b, db, near);
            db = near;
        }
    }
    let project = |[right, depth, up]: V3, d: Fixed| {
        let scale = if perspective { p.scale / d } else { p.scale };
        let [x, y] = p.screen_point(right, up + p.slope * depth, scale);
        [x, y, depth, d]
    };
    Some((project(a, da), project(b, db)))
}

/// Normalized reciprocal-denominator weights in `1..=(1 << 30)` for perspective interpolation.
fn perspective_weights(denoms: [Fixed; 3]) -> [i64; 3] {
    let d = denoms.map(|v| i64::from(v.to_bits()).max(1));
    let d_min = d[0].min(d[1]).min(d[2]);
    // `1 <= d_min <= i32::MAX < 2^31`, so `d_min << 30 < 2^61 < i64::MAX`.
    // Dividing by `d[i] >= d_min` keeps each weight in `1..=(1 << 30)` while
    // preserving exact ratios `weights[i] / weights[j] == d[j] / d[i]`.
    d.map(|di| ((d_min << 30) / di).max(1))
}

#[inline]
fn edge(p: [i64; 3], q: [i64; 3], x: i64, y: i64) -> i64 {
    (q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0])
}

/// Top-left edge ownership for clockwise (`area > 0`) screen triangles (Y-down).
/// Opposite directions along any shared edge are mutually exclusive.
#[inline]
fn is_top_left(p: [i64; 3], q: [i64; 3]) -> bool {
    q[1] < p[1] || (q[1] == p[1] && q[0] > p[0])
}

/// Extra fractional bits used by [`AffinePlane`] to step orthographic attributes
/// with zero divisions and zero multiplications per pixel.
const AFFINE_SUB_BITS: u32 = 20;

#[derive(Clone, Copy)]
struct BaryGrid {
    row_v: i64,
    row_w: i64,
    dx_v: i64,
    dx_w: i64,
    dy_v: i64,
    dy_w: i64,
    area: i64,
    width_px: i64,
    height_px: i64,
}

#[derive(Clone, Copy)]
struct AffinePlane {
    start: i64,
    step_x: i64,
    step_y: i64,
}

/// Computes `round((num << AFFINE_SUB_BITS) / area)` in pure `i64`/`u64`.
/// Returns `None` if the scaled quotient does not fit in `i64`.
fn shl_div_i64(num: i64, area: i64) -> Option<i64> {
    let neg = num < 0;
    let mut rem = num.unsigned_abs();
    let den = area as u64;
    let mut quot = rem / den;
    rem %= den;
    for _ in 0..AFFINE_SUB_BITS {
        if quot >= (1u64 << 62) {
            return None;
        }
        quot <<= 1;
        // `rem < den <= i64::MAX < 2^63`, so `rem << 1` cannot overflow `u64`.
        rem <<= 1;
        if rem >= den {
            rem -= den;
            quot |= 1;
        }
    }
    if (rem << 1) >= den {
        quot = quot.checked_add(1)?;
    }
    if quot > i64::MAX as u64 {
        return None;
    }
    Some(if neg { -(quot as i64) } else { quot as i64 })
}

#[inline]
fn checked_affine_term(a: i64, d1: i64, b: i64, d2: i64, area: i64) -> Option<i64> {
    let num = a.checked_mul(d1)?.checked_add(b.checked_mul(d2)?)?;
    shl_div_i64(num, area)
}

impl AffinePlane {
    fn try_new(grid: &BaryGrid, v0: i64, d1: i64, d2: i64) -> Option<Self> {
        // Bound cumulative stepping error strictly below 1/32 raw unit across the bbox.
        if grid.width_px.checked_add(grid.height_px)? > (1_i64 << (AFFINE_SUB_BITS - 4)) {
            return None;
        }
        let base = v0.checked_mul(1_i64 << AFFINE_SUB_BITS)?;
        let offset = checked_affine_term(grid.row_v, d1, grid.row_w, d2, grid.area)?;
        // Fold `+0.5` rounding bias into `start` so `>> AFFINE_SUB_BITS` rounds to nearest.
        let start = base
            .checked_add(offset)?
            .checked_add(1_i64 << (AFFINE_SUB_BITS - 1))?;
        let step_x = checked_affine_term(grid.dx_v, d1, grid.dx_w, d2, grid.area)?;
        let step_y = checked_affine_term(grid.dy_v, d1, grid.dy_w, d2, grid.area)?;

        // Check all 4 bounding-box corners (inclusive of the post-loop step)
        // so stepping `val += step_x` and `row_val += step_y` can never overflow `i64`.
        let dx_span = step_x.checked_mul(grid.width_px)?;
        let dy_span = step_y.checked_mul(grid.height_px)?;
        let c10 = start.checked_add(dx_span)?;
        let _c01 = start.checked_add(dy_span)?;
        let _c11 = c10.checked_add(dy_span)?;

        Some(Self {
            start,
            step_x,
            step_y,
        })
    }

    #[inline(always)]
    fn decode(scaled: i64) -> i64 {
        scaled >> AFFINE_SUB_BITS
    }
}

#[derive(Clone, Copy)]
enum UvSource {
    Affine(i64, i64),
    Weights(i64, i64, i64),
}

struct UvMapper {
    u0: i64,
    u1: i64,
    u2: i64,
    v0: i64,
    v1: i64,
    v2: i64,
    fast_deltas: Option<[i64; 4]>,
}

impl UvMapper {
    fn new(uvs: [Uv; 3]) -> Self {
        let u0 = uvs[0][0].to_bits();
        let u1 = uvs[1][0].to_bits();
        let u2 = uvs[2][0].to_bits();
        let v0 = uvs[0][1].to_bits();
        let v1 = uvs[1][1].to_bits();
        let v2 = uvs[2][1].to_bits();
        let fast_deltas = match (
            u1.checked_sub(u0),
            u2.checked_sub(u0),
            v1.checked_sub(v0),
            v2.checked_sub(v0),
        ) {
            (Some(du1), Some(du2), Some(dv1), Some(dv2))
                if du1
                    .unsigned_abs()
                    .max(du2.unsigned_abs())
                    .max(dv1.unsigned_abs())
                    .max(dv2.unsigned_abs())
                    < (1u64 << 32) =>
            {
                Some([du1, du2, dv1, dv2])
            }
            _ => None,
        };
        Self {
            u0,
            u1,
            u2,
            v0,
            v1,
            v2,
            fast_deltas,
        }
    }

    #[inline]
    fn eval(&self, w1: i64, w2: i64, denom: i64) -> (Fixed64, Fixed64) {
        if let Some([du1, du2, dv1, dv2]) = self.fast_deltas {
            // `|du|, |dv| < 2^32` and `w1 + w2 <= denom < 2^30`, so
            // `|w1 * d1 + w2 * d2| < 2^62 < i64::MAX`.
            (
                Fixed64::from_bits(self.u0 + (w1 * du1 + w2 * du2) / denom),
                Fixed64::from_bits(self.v0 + (w1 * dv1 + w2 * dv2) / denom),
            )
        } else {
            (
                Fixed64::from_bits(interpolate_i64_wide(
                    self.u0, self.u1, self.u2, w1, w2, denom,
                )),
                Fixed64::from_bits(interpolate_i64_wide(
                    self.v0, self.v1, self.v2, w1, w2, denom,
                )),
            )
        }
    }
}

/// Overflow-free `i64` barycentric interpolation across the full `i64` range for
/// normalized weights `0 <= w1, w2`, `w1 + w2 <= denom < 2^30`.
#[inline]
fn interpolate_i64_wide(c0: i64, c1: i64, c2: i64, w1: i64, w2: i64, denom: i64) -> i64 {
    let w0 = denom - w1 - w2;
    let q0 = c0 / denom;
    let r0 = c0 % denom;
    let q1 = c1 / denom;
    let r1 = c1 % denom;
    let q2 = c2 / denom;
    let r2 = c2 % denom;
    // `|w0*r0 + w1*r1 + w2*r2| <= denom * (denom - 1) < 2^60 < i64::MAX`,
    // and each `w_i * q_i` sum stays strictly within `[i64::MIN, i64::MAX]`.
    let q_sum = w0 * q0 + w1 * q1 + w2 * q2;
    let r_sum = w0 * r0 + w1 * r1 + w2 * r2;
    q_sum + r_sum / denom
}

/// Shared scan-conversion core for solid, blended, and perspective-textured triangles.
///
/// `TOP_LEFT` selects mutually exclusive top-left edge ownership (preventing
/// double-blending along shared diagonals); when `false`, all three edges are
/// inclusive so adjacent opaque faces stay watertight regardless of winding.
/// `HAS_UV` enables attribute interpolation (affine plane stepping in
/// orthographic mode, normalized `i64` perspective weights in perspective mode).
fn rasterize_triangle<const PERSPECTIVE: bool, const TOP_LEFT: bool, const HAS_UV: bool, F>(
    tile: &mut SceneCanvas<'_, '_>,
    mut v: [V3; 3],
    mut weights: [i64; 3],
    mut uvs: [Uv; 3],
    make_shade: impl FnOnce([Uv; 3]) -> F,
) where
    F: FnMut(&mut SceneCanvas<'_, '_>, i32, i32, Fixed, UvSource),
{
    let [x0, y0, x1, y1] = tile.color.clip;
    let minmax = |axis: usize| {
        let c = v.map(|p| p[axis]);
        [
            c[0].min(c[1]).min(c[2]).to_int(),
            c[0].max(c[1]).max(c[2]).ceil().to_int(),
        ]
    };
    let [l, r] = minmax(0);
    let [t, b] = minmax(1);
    if r <= x0 || l >= x1 || b <= y0 || t >= y1 {
        return;
    }
    let left = l.max(x0);
    let top = t.max(y0);
    let right = r.min(x1);
    let bottom = b.min(y1);
    if left >= right || top >= bottom {
        return;
    }
    let q = |p: V3| p.map(|v| i64::from(v.to_bits()));
    let [a, mut bp, mut c] = v.map(q);
    let mut area = edge(a, bp, c[0], c[1]);
    if area == 0 {
        return;
    }
    if area < 0 {
        v.swap(1, 2);
        weights.swap(1, 2);
        uvs.swap(1, 2);
        core::mem::swap(&mut bp, &mut c);
        area = -area;
    }
    let (bias_bc, bias_ca, bias_ab) = if TOP_LEFT {
        (
            if is_top_left(bp, c) { 0 } else { -1 },
            if is_top_left(c, a) { 0 } else { -1 },
            if is_top_left(a, bp) { 0 } else { -1 },
        )
    } else {
        (0, 0, 0)
    };
    let flat = (a[2] == bp[2] && bp[2] == c[2]).then_some(v[0][2]);
    let x_start = i64::from(left) * 256 + 128;
    let y_start = i64::from(top) * 256 + 128;
    let mut row_u = edge(bp, c, x_start, y_start);
    let mut row_v = edge(c, a, x_start, y_start);
    let dx = [(bp[1] - c[1]) * 256, (c[1] - a[1]) * 256];
    let dy = [(c[0] - bp[0]) * 256, (a[0] - c[0]) * 256];
    let dz1 = bp[2] - a[2];
    let dz2 = c[2] - a[2];
    let mut shade = make_shade(uvs);

    if PERSPECTIVE {
        let bary_shift = (63 - area.leading_zeros()).saturating_sub(29);
        for y in top..bottom {
            let (mut next_u, mut next_v) = (row_u, row_v);
            row_u += dy[0];
            row_v += dy[1];
            for x in left..right {
                let (u_bary, v_bary) = (next_u, next_v);
                next_u += dx[0];
                next_v += dx[1];
                let w_bary = area - u_bary - v_bary;
                if ((u_bary + bias_bc) | (v_bary + bias_ca) | (w_bary + bias_ab)) < 0 {
                    continue;
                }
                let compute_weights = || {
                    let p0 = (u_bary >> bary_shift) * weights[0];
                    let p1 = (v_bary >> bary_shift) * weights[1];
                    let p2 = (w_bary >> bary_shift) * weights[2];
                    let sum = p0 + p1 + p2;
                    if sum <= 0 {
                        (0, 0, 1)
                    } else {
                        let shift = (63 - sum.leading_zeros()).saturating_sub(29);
                        (p1 >> shift, p2 >> shift, (sum >> shift).max(1))
                    }
                };
                if HAS_UV {
                    let (w1, w2, denom) = compute_weights();
                    let depth =
                        flat.unwrap_or_else(|| interpolate_depth(a[2], dz1, dz2, w1, w2, denom));
                    shade(tile, x, y, depth, UvSource::Weights(w1, w2, denom));
                } else {
                    let depth = flat.unwrap_or_else(|| {
                        let (w1, w2, denom) = compute_weights();
                        interpolate_depth(a[2], dz1, dz2, w1, w2, denom)
                    });
                    shade(tile, x, y, depth, UvSource::Weights(0, 0, 1));
                }
            }
        }
        return;
    }

    let grid = area
        .checked_sub(row_u)
        .and_then(|v| v.checked_sub(row_v))
        .map(|row_w| BaryGrid {
            row_v,
            row_w,
            dx_v: dx[1],
            dx_w: -(dx[0] + dx[1]),
            dy_v: dy[1],
            dy_w: -(dy[0] + dy[1]),
            area,
            width_px: i64::from(right) - i64::from(left),
            height_px: i64::from(bottom) - i64::from(top),
        });
    let depth_plane = if flat.is_none() {
        grid.as_ref()
            .and_then(|g| AffinePlane::try_new(g, a[2], dz1, dz2))
    } else {
        None
    };
    let uv_planes = if HAS_UV {
        grid.as_ref().and_then(|g| {
            let u0 = uvs[0][0].to_bits();
            let v0 = uvs[0][1].to_bits();
            let du1 = uvs[1][0].to_bits().checked_sub(u0)?;
            let du2 = uvs[2][0].to_bits().checked_sub(u0)?;
            let dv1 = uvs[1][1].to_bits().checked_sub(v0)?;
            let dv2 = uvs[2][1].to_bits().checked_sub(v0)?;
            let u_plane = AffinePlane::try_new(g, u0, du1, du2)?;
            let v_plane = AffinePlane::try_new(g, v0, dv1, dv2)?;
            Some((u_plane, v_plane))
        })
    } else {
        None
    };

    if (flat.is_some() || depth_plane.is_some()) && (!HAS_UV || uv_planes.is_some()) {
        let mut row_z = depth_plane.map_or(0, |p| p.start);
        let (z_dx, z_dy) = depth_plane.map_or((0, 0), |p| (p.step_x, p.step_y));
        let (mut row_tu, mut row_tv) = uv_planes.map_or((0, 0), |(u, v)| (u.start, v.start));
        let (tu_dx, tu_dy, tv_dx, tv_dy) = uv_planes.map_or((0, 0, 0, 0), |(u, v)| {
            (u.step_x, u.step_y, v.step_x, v.step_y)
        });
        for y in top..bottom {
            let (mut next_u, mut next_v) = (row_u, row_v);
            row_u += dy[0];
            row_v += dy[1];
            let mut next_z = row_z;
            row_z += z_dy;
            let (mut next_tu, mut next_tv) = (row_tu, row_tv);
            row_tu += tu_dy;
            row_tv += tv_dy;
            for x in left..right {
                let (u_bary, v_bary) = (next_u, next_v);
                next_u += dx[0];
                next_v += dx[1];
                let cur_z = next_z;
                next_z += z_dx;
                let (cur_tu, cur_tv) = (next_tu, next_tv);
                next_tu += tu_dx;
                next_tv += tv_dx;
                let w_bary = area - u_bary - v_bary;
                if ((u_bary + bias_bc) | (v_bary + bias_ca) | (w_bary + bias_ab)) < 0 {
                    continue;
                }
                let depth =
                    flat.unwrap_or_else(|| Fixed::from_bits(AffinePlane::decode(cur_z) as i32));
                shade(tile, x, y, depth, UvSource::Affine(cur_tu, cur_tv));
            }
        }
        return;
    }

    // Fallback for degenerate orthographic slivers or extreme UV spans:
    // use exact downshifted `i64` barycentric interpolation.
    let bary_shift = (63 - area.leading_zeros()).saturating_sub(29);
    let denom = (area >> bary_shift).max(1);
    for y in top..bottom {
        let (mut next_u, mut next_v) = (row_u, row_v);
        row_u += dy[0];
        row_v += dy[1];
        for x in left..right {
            let (u_bary, v_bary) = (next_u, next_v);
            next_u += dx[0];
            next_v += dx[1];
            let w_bary = area - u_bary - v_bary;
            if ((u_bary + bias_bc) | (v_bary + bias_ca) | (w_bary + bias_ab)) < 0 {
                continue;
            }
            let w1 = v_bary >> bary_shift;
            let w2 = w_bary >> bary_shift;
            let depth = flat.unwrap_or_else(|| interpolate_depth(a[2], dz1, dz2, w1, w2, denom));
            shade(tile, x, y, depth, UvSource::Weights(w1, w2, denom));
        }
    }
}

/// Interpolates camera depth from normalized `i64` weights satisfying
/// `0 <= w1, w2` and `w1 + w2 <= denom < 2^30`, guaranteeing
/// `|w1 * dz1 + w2 * dz2| < 2^62 < i64::MAX`.
#[inline]
fn interpolate_depth(a_z: i64, dz1: i64, dz2: i64, w1: i64, w2: i64, denom: i64) -> Fixed {
    let z = a_z + (w1 * dz1 + w2 * dz2) / denom;
    Fixed::from_bits(z as i32)
}

fn solid_triangle<const PERSPECTIVE: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    v: [V3; 3],
    weights: [i64; 3],
    color: u32,
) {
    rasterize_triangle::<PERSPECTIVE, false, false, _>(
        tile,
        v,
        weights,
        [[Fixed64::ZERO; 2]; 3],
        |_| {
            move |tile, x, y, depth, _| {
                tile.write_visible(x, y, depth, color);
            }
        },
    );
}

fn blend_triangle<const PERSPECTIVE: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    v: [V3; 3],
    weights: [i64; 3],
    segment: DepthSegment,
) {
    rasterize_triangle::<PERSPECTIVE, true, false, _>(
        tile,
        v,
        weights,
        [[Fixed64::ZERO; 2]; 3],
        |_| {
            move |tile, x, y, depth, _| {
                tile.blend_visible(
                    x,
                    y,
                    depth - segment.depth_bias,
                    segment.color,
                    segment.mode,
                    segment.write_depth,
                );
            }
        },
    );
}

fn textured_triangle<const PERSPECTIVE: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    v: [V3; 3],
    weights: [i64; 3],
    uvs: [Uv; 3],
    quad: &TexturedQuad,
    sampler: &mut impl FnMut(Fixed64, Fixed64, Fixed) -> u32,
) {
    let mode = quad.mode;
    let depth_bias = quad.depth_bias;
    let write_depth = quad.write_depth;
    rasterize_triangle::<PERSPECTIVE, true, true, _>(tile, v, weights, uvs, |tri_uvs| {
        let uv_map = UvMapper::new(tri_uvs);
        move |tile, x, y, depth, uv_source| {
            let biased_depth = depth - depth_bias;
            // Early-Z reject before UV interpolation and sampler invocation.
            let index = tile.color.index(x, y);
            if biased_depth >= tile.depth[index] {
                return;
            }
            let (tex_u, tex_v) = match uv_source {
                UvSource::Affine(scaled_u, scaled_v) => (
                    Fixed64::from_bits(AffinePlane::decode(scaled_u)),
                    Fixed64::from_bits(AffinePlane::decode(scaled_v)),
                ),
                UvSource::Weights(w1, w2, denom) => uv_map.eval(w1, w2, denom),
            };
            let color = sampler(tex_u, tex_v, depth);
            tile.blend_visible(x, y, biased_depth, color, mode, write_depth);
        }
    });
}

#[cfg(test)]
#[path = "../../tests/unit/raster/quads.rs"]
mod tests;
