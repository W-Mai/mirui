#[cfg(test)]
use crate::render::texture::AlphaMode;
#[cfg(test)]
use crate::render::texture::Texture;
use crate::render::texture::{ColorFormat, IndexedFormat, TexturePixels, TexturePixelsMut};
use crate::types::Color;

#[allow(clippy::too_many_arguments)]
pub fn blit_generic_slow(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    sw: u16,
    sh: u16,
    dx0: i32,
    dy0: i32,
    dw: i32,
    dh: i32,
    clip_x0: i32,
    clip_y0: i32,
    clip_x1: i32,
    clip_y1: i32,
    opa: u8,
) {
    for drow in 0..dh {
        let iy = dy0 + drow;
        if iy < clip_y0 || iy >= clip_y1 {
            continue;
        }
        let sy = sy0 + (drow * sh as i32) / dh;
        for dcol in 0..dw {
            let ix = dx0 + dcol;
            if ix < clip_x0 || ix >= clip_x1 {
                continue;
            }
            let sx = sx0 + (dcol * sw as i32) / dw;
            let src_color = src.get_pixel(sx, sy);
            let effective_a = ((src_color.a as u16 * opa as u16) / 255) as u8;
            if effective_a == 0 {
                continue;
            }
            if effective_a == 255 {
                dst.set_pixel(ix, iy, &src_color);
            } else {
                dst.blend_pixel_int(ix, iy, &src_color, effective_a);
            }
        }
    }
}

/// 1× integer-scale blit: dst rect exactly matches src rect size.
/// Specialized per (src_format, dst_format) so the inner loop is a
/// tight byte copy / format convert with no `get_pixel` / `set_pixel`
/// bookkeeping. Caller clips to `dst ∩ clip ∩ screen` before dispatch;
/// anything that doesn't hit an integer-scale case falls back to
/// `blit_dda`.
#[allow(clippy::too_many_arguments)]
pub fn blit_1to1_fast(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    sw: u16,
    sh: u16,
    dx0: i32,
    dy0: i32,
    clip_x0: i32,
    clip_y0: i32,
    clip_x1: i32,
    clip_y1: i32,
) {
    // Restrict to the visible dst subrect (dst ∩ clip). Everything
    // inside is guaranteed to land within the dst texture since the
    // entry in blit() already intersected with screen + dst bounds.
    let vx0 = dx0.max(clip_x0);
    let vy0 = dy0.max(clip_y0);
    let vx1 = (dx0 + sw as i32).min(clip_x1);
    let vy1 = (dy0 + sh as i32).min(clip_y1);
    if vx1 <= vx0 || vy1 <= vy0 {
        return;
    }
    let src_x0 = sx0 + (vx0 - dx0);
    let src_y0 = sy0 + (vy0 - dy0);
    let run_w = (vx1 - vx0) as usize;
    let run_h = (vy1 - vy0) as usize;

    match (src.direct_format(), dst.format()) {
        (Some(ColorFormat::RGBA8888), ColorFormat::RGBA8888) => {
            blit_1to1_argb_to_argb(dst, src, src_x0, src_y0, vx0, vy0, run_w, run_h)
        }
        (Some(ColorFormat::RGBA8888), ColorFormat::RGB565Swapped) => {
            blit_1to1_argb_to_565sw(dst, src, src_x0, src_y0, vx0, vy0, run_w, run_h)
        }
        (Some(ColorFormat::RGB565Swapped), ColorFormat::RGB565Swapped) => {
            blit_1to1_565sw_to_565sw(dst, src, src_x0, src_y0, vx0, vy0, run_w, run_h)
        }
        (Some(ColorFormat::RGBA8888), ColorFormat::RGB565) => {
            blit_1to1_argb_to_565(dst, src, src_x0, src_y0, vx0, vy0, run_w, run_h)
        }
        (None, dst_fmt) => {
            if let (Some(idx_fmt), Some(palette)) = (src.indexed_format(), src.indexed_palette()) {
                match (idx_fmt, dst_fmt) {
                    (IndexedFormat::I4, ColorFormat::RGBA8888 | ColorFormat::BGRA8888) => {
                        blit_1to1_indexed::<16, true, 4>(
                            dst,
                            src,
                            palette.as_bytes(),
                            src_x0,
                            src_y0,
                            vx0,
                            vy0,
                            run_w,
                            run_h,
                        );
                        return;
                    }
                    (IndexedFormat::I4, ColorFormat::RGB565 | ColorFormat::RGB565Swapped) => {
                        blit_1to1_indexed::<16, true, 2>(
                            dst,
                            src,
                            palette.as_bytes(),
                            src_x0,
                            src_y0,
                            vx0,
                            vy0,
                            run_w,
                            run_h,
                        );
                        return;
                    }
                    (IndexedFormat::I8, ColorFormat::RGBA8888 | ColorFormat::BGRA8888) => {
                        blit_1to1_indexed::<256, false, 4>(
                            dst,
                            src,
                            palette.as_bytes(),
                            src_x0,
                            src_y0,
                            vx0,
                            vy0,
                            run_w,
                            run_h,
                        );
                        return;
                    }
                    (IndexedFormat::I8, ColorFormat::RGB565 | ColorFormat::RGB565Swapped) => {
                        blit_1to1_indexed::<256, false, 2>(
                            dst,
                            src,
                            palette.as_bytes(),
                            src_x0,
                            src_y0,
                            vx0,
                            vy0,
                            run_w,
                            run_h,
                        );
                        return;
                    }
                    _ => {}
                }
            }
            blit_generic_slow(
                dst,
                src,
                src_x0,
                src_y0,
                run_w as u16,
                run_h as u16,
                vx0,
                vy0,
                run_w as i32,
                run_h as i32,
                clip_x0,
                clip_y0,
                clip_x1,
                clip_y1,
                255,
            )
        }
        _ => blit_generic_slow(
            dst,
            src,
            src_x0,
            src_y0,
            run_w as u16,
            run_h as u16,
            vx0,
            vy0,
            run_w as i32,
            run_h as i32,
            clip_x0,
            clip_y0,
            clip_x1,
            clip_y1,
            255,
        ),
    }
}

#[inline]
fn row_all_opaque_rgba(row: &[u8]) -> bool {
    let mut chunks = row.chunks_exact(16);
    for c in &mut chunks {
        if (c[3] & c[7] & c[11] & c[15]) != 255 {
            return false;
        }
    }
    chunks.remainder().chunks_exact(4).all(|p| p[3] == 255)
}

#[allow(clippy::too_many_arguments)]
fn blit_1to1_argb_to_argb(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    dx0: i32,
    dy0: i32,
    run_w: usize,
    run_h: usize,
) {
    let src_stride = src.stride();
    let dst_stride = dst.stride();
    let alpha_mode = dst.alpha_mode();
    let src_buf = src.bytes();
    let dst_buf = dst.bytes_mut();
    for row in 0..run_h {
        let src_row_off = (sy0 as usize + row) * src_stride + sx0 as usize * 4;
        let dst_row_off = (dy0 as usize + row) * dst_stride + dx0 as usize * 4;
        let source = &src_buf[src_row_off..src_row_off + run_w * 4];
        let destination = &mut dst_buf[dst_row_off..dst_row_off + run_w * 4];
        if row_all_opaque_rgba(source) {
            destination.copy_from_slice(source);
            continue;
        }
        for (source, destination) in source.chunks_exact(4).zip(destination.chunks_exact_mut(4)) {
            let a = source[3];
            if a == 0 {
                continue;
            }
            if a == 255 {
                destination[0] = source[0];
                destination[1] = source[1];
                destination[2] = source[2];
                // a == 255: source covers dst regardless of mode; both
                // write 255 (Blend's source-over identity gives 255).
                destination[3] = 255;
            } else {
                let color = Color::rgba(source[0], source[1], source[2], a);
                ColorFormat::RGBA8888.blend_pixel(destination, 0, &color, a, alpha_mode);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_1to1_argb_to_565sw(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    dx0: i32,
    dy0: i32,
    run_w: usize,
    run_h: usize,
) {
    let src_stride = src.stride();
    let dst_stride = dst.stride();
    let alpha_mode = dst.alpha_mode();
    let src_buf = src.bytes();
    let dst_buf = dst.bytes_mut();
    for row in 0..run_h {
        let src_row_off = (sy0 as usize + row) * src_stride + sx0 as usize * 4;
        let dst_row_off = (dy0 as usize + row) * dst_stride + dx0 as usize * 2;
        let source = &src_buf[src_row_off..src_row_off + run_w * 4];
        let destination = &mut dst_buf[dst_row_off..dst_row_off + run_w * 2];
        for (source, destination) in source.chunks_exact(4).zip(destination.chunks_exact_mut(2)) {
            let a = source[3];
            if a == 0 {
                continue;
            }
            if a != 255 {
                let color = Color::rgba(source[0], source[1], source[2], a);
                ColorFormat::RGB565Swapped.blend_pixel(destination, 0, &color, a, alpha_mode);
                continue;
            }
            let (r, g, b) = (source[0], source[1], source[2]);
            let px = ((r as u16 >> 3) << 11) | ((g as u16 >> 2) << 5) | (b as u16 >> 3);
            destination[0] = (px >> 8) as u8;
            destination[1] = px as u8;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_1to1_565sw_to_565sw(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    dx0: i32,
    dy0: i32,
    run_w: usize,
    run_h: usize,
) {
    // 565 has no alpha channel — always fully opaque copy. Use
    // copy_from_slice per row for the best chance of memcpy in
    // release builds.
    let src_stride = src.stride();
    let dst_stride = dst.stride();
    let src_buf = src.bytes();
    let dst_buf = dst.bytes_mut();
    for row in 0..run_h {
        let src_row_off = (sy0 as usize + row) * src_stride + sx0 as usize * 2;
        let dst_row_off = (dy0 as usize + row) * dst_stride + dx0 as usize * 2;
        dst_buf[dst_row_off..dst_row_off + run_w * 2]
            .copy_from_slice(&src_buf[src_row_off..src_row_off + run_w * 2]);
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_1to1_argb_to_565(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    dx0: i32,
    dy0: i32,
    run_w: usize,
    run_h: usize,
) {
    // Identical logic to 565sw variant except low/high byte order is
    // swapped on encode. Separate functions so the format is a
    // compile-time constant within each.
    let src_stride = src.stride();
    let dst_stride = dst.stride();
    let alpha_mode = dst.alpha_mode();
    let src_buf = src.bytes();
    let dst_buf = dst.bytes_mut();
    for row in 0..run_h {
        let src_row_off = (sy0 as usize + row) * src_stride + sx0 as usize * 4;
        let dst_row_off = (dy0 as usize + row) * dst_stride + dx0 as usize * 2;
        let source = &src_buf[src_row_off..src_row_off + run_w * 4];
        let destination = &mut dst_buf[dst_row_off..dst_row_off + run_w * 2];
        for (source, destination) in source.chunks_exact(4).zip(destination.chunks_exact_mut(2)) {
            let a = source[3];
            if a == 0 {
                continue;
            }
            if a != 255 {
                let color = Color::rgba(source[0], source[1], source[2], a);
                ColorFormat::RGB565.blend_pixel(destination, 0, &color, a, alpha_mode);
                continue;
            }
            let (r, g, b) = (source[0], source[1], source[2]);
            let px = ((r as u16 >> 3) << 11) | ((g as u16 >> 2) << 5) | (b as u16 >> 3);
            destination[0] = px as u8;
            destination[1] = (px >> 8) as u8;
        }
    }
}

/// 2× integer-scale blit: dst is exactly twice src in both axes.
/// Each src pixel writes a 2×2 dst block; src is read once per block
/// instead of 4 times in the generic path. Specialized per
/// (src_format, dst_format) like `blit_1to1_fast`.
#[allow(clippy::too_many_arguments)]
pub fn blit_2to2_fast(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    sw: u16,
    sh: u16,
    dx0: i32,
    dy0: i32,
    clip_x0: i32,
    clip_y0: i32,
    clip_x1: i32,
    clip_y1: i32,
) {
    // Clip to dst rect ∩ clip. 2× constraint requires the visible
    // rect to start at even offsets from (dx0, dy0) for fast path;
    // anything else falls back to DDA which handles it correctly.
    let vx0 = dx0.max(clip_x0);
    let vy0 = dy0.max(clip_y0);
    let vx1 = (dx0 + (sw as i32) * 2).min(clip_x1);
    let vy1 = (dy0 + (sh as i32) * 2).min(clip_y1);
    if vx1 <= vx0 || vy1 <= vy0 {
        return;
    }
    // A dst pixel at (vx0, vy0) corresponds to src pixel
    // (sx0 + (vx0 - dx0) / 2, sy0 + (vy0 - dy0) / 2). If the visible
    // rect doesn't land on even boundaries the block structure
    // breaks; the DDA path is correct so we fall through there.
    let dx_off = vx0 - dx0;
    let dy_off = vy0 - dy0;
    if dx_off & 1 != 0 || dy_off & 1 != 0 || (vx1 - vx0) & 1 != 0 || (vy1 - vy0) & 1 != 0 {
        blit_dda(
            dst,
            src,
            sx0,
            sy0,
            sw,
            sh,
            dx0,
            dy0,
            (sw as i32) * 2,
            (sh as i32) * 2,
            clip_x0,
            clip_y0,
            clip_x1,
            clip_y1,
            255,
            None,
        );
        return;
    }

    let src_x0 = sx0 + dx_off / 2;
    let src_y0 = sy0 + dy_off / 2;
    let block_w = (vx1 - vx0) as usize / 2;
    let block_h = (vy1 - vy0) as usize / 2;

    match (src.direct_format(), dst.format()) {
        (Some(ColorFormat::RGBA8888), ColorFormat::RGBA8888) => {
            blit_2to2_argb_to_argb(dst, src, src_x0, src_y0, vx0, vy0, block_w, block_h)
        }
        (Some(ColorFormat::RGBA8888), ColorFormat::RGB565Swapped) => {
            blit_2to2_argb_to_565sw(dst, src, src_x0, src_y0, vx0, vy0, block_w, block_h)
        }
        (Some(ColorFormat::RGB565Swapped), ColorFormat::RGB565Swapped) => {
            blit_2to2_565sw_to_565sw(dst, src, src_x0, src_y0, vx0, vy0, block_w, block_h)
        }
        (Some(ColorFormat::RGBA8888), ColorFormat::RGB565) => {
            blit_2to2_argb_to_565(dst, src, src_x0, src_y0, vx0, vy0, block_w, block_h)
        }
        (None, dst_fmt) => {
            if let (Some(idx_fmt), Some(palette)) = (src.indexed_format(), src.indexed_palette()) {
                match (idx_fmt, dst_fmt) {
                    (IndexedFormat::I4, ColorFormat::RGBA8888 | ColorFormat::BGRA8888) => {
                        blit_2to2_indexed::<16, true, 4>(
                            dst,
                            src,
                            palette.as_bytes(),
                            src_x0,
                            src_y0,
                            vx0,
                            vy0,
                            block_w,
                            block_h,
                        );
                        return;
                    }
                    (IndexedFormat::I4, ColorFormat::RGB565 | ColorFormat::RGB565Swapped) => {
                        blit_2to2_indexed::<16, true, 2>(
                            dst,
                            src,
                            palette.as_bytes(),
                            src_x0,
                            src_y0,
                            vx0,
                            vy0,
                            block_w,
                            block_h,
                        );
                        return;
                    }
                    (IndexedFormat::I8, ColorFormat::RGBA8888 | ColorFormat::BGRA8888) => {
                        blit_2to2_indexed::<256, false, 4>(
                            dst,
                            src,
                            palette.as_bytes(),
                            src_x0,
                            src_y0,
                            vx0,
                            vy0,
                            block_w,
                            block_h,
                        );
                        return;
                    }
                    (IndexedFormat::I8, ColorFormat::RGB565 | ColorFormat::RGB565Swapped) => {
                        blit_2to2_indexed::<256, false, 2>(
                            dst,
                            src,
                            palette.as_bytes(),
                            src_x0,
                            src_y0,
                            vx0,
                            vy0,
                            block_w,
                            block_h,
                        );
                        return;
                    }
                    _ => {}
                }
            }
            blit_dda(
                dst,
                src,
                sx0,
                sy0,
                sw,
                sh,
                dx0,
                dy0,
                (sw as i32) * 2,
                (sh as i32) * 2,
                clip_x0,
                clip_y0,
                clip_x1,
                clip_y1,
                255,
                None,
            )
        }
        _ => blit_dda(
            dst,
            src,
            sx0,
            sy0,
            sw,
            sh,
            dx0,
            dy0,
            (sw as i32) * 2,
            (sh as i32) * 2,
            clip_x0,
            clip_y0,
            clip_x1,
            clip_y1,
            255,
            None,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_2to2_argb_to_argb(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    dx0: i32,
    dy0: i32,
    block_w: usize,
    block_h: usize,
) {
    let src_stride = src.stride();
    let dst_stride = dst.stride();
    let alpha_mode = dst.alpha_mode();
    let src_buf = src.bytes();
    let dst_buf = dst.bytes_mut();
    let row_bytes = block_w * 8;
    for block_row in 0..block_h {
        let src_row_off = (sy0 as usize + block_row) * src_stride + sx0 as usize * 4;
        let dst_row0 = (dy0 as usize + block_row * 2) * dst_stride + dx0 as usize * 4;
        let source = &src_buf[src_row_off..src_row_off + block_w * 4];
        if row_all_opaque_rgba(source) {
            let (head, tail) =
                dst_buf[dst_row0..dst_row0 + dst_stride + row_bytes].split_at_mut(dst_stride);
            let row0 = &mut head[..row_bytes];
            for (src_px, dst_pair) in source.chunks_exact(4).zip(row0.chunks_exact_mut(8)) {
                let px = u32::from_ne_bytes([src_px[0], src_px[1], src_px[2], src_px[3]]);
                let pair = (u64::from(px) << 32) | u64::from(px);
                dst_pair.copy_from_slice(&pair.to_ne_bytes());
            }
            tail[..row_bytes].copy_from_slice(row0);
            continue;
        }
        let dst_row1 = dst_row0 + dst_stride;
        for col in 0..block_w {
            let si = src_row_off + col * 4;
            let a = src_buf[si + 3];
            if a == 0 {
                continue;
            }
            let px = [src_buf[si], src_buf[si + 1], src_buf[si + 2], a];
            if a == 255 {
                let d00 = dst_row0 + col * 8;
                let d01 = d00 + 4;
                let d10 = dst_row1 + col * 8;
                let d11 = d10 + 4;
                dst_buf[d00..d00 + 4].copy_from_slice(&px);
                dst_buf[d01..d01 + 4].copy_from_slice(&px);
                dst_buf[d10..d10 + 4].copy_from_slice(&px);
                dst_buf[d11..d11 + 4].copy_from_slice(&px);
            } else {
                let source = Color::rgba(px[0], px[1], px[2], a);
                for di in [
                    dst_row0 + col * 8,
                    dst_row0 + col * 8 + 4,
                    dst_row1 + col * 8,
                    dst_row1 + col * 8 + 4,
                ] {
                    ColorFormat::RGBA8888.blend_pixel(dst_buf, di, &source, a, alpha_mode);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_2to2_argb_to_565sw(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    dx0: i32,
    dy0: i32,
    block_w: usize,
    block_h: usize,
) {
    let src_stride = src.stride();
    let dst_stride = dst.stride();
    let alpha_mode = dst.alpha_mode();
    let src_buf = src.bytes();
    let dst_buf = dst.bytes_mut();
    for block_row in 0..block_h {
        let src_row_off = (sy0 as usize + block_row) * src_stride + sx0 as usize * 4;
        let dst_row0 = (dy0 as usize + block_row * 2) * dst_stride + dx0 as usize * 2;
        let dst_row1 = dst_row0 + dst_stride;
        for col in 0..block_w {
            let si = src_row_off + col * 4;
            let a = src_buf[si + 3];
            if a == 0 {
                continue;
            }
            // α==255 path: encode once, splat 4 times.
            if a == 255 {
                let r = src_buf[si] as u16;
                let g = src_buf[si + 1] as u16;
                let b = src_buf[si + 2] as u16;
                let px = ((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3);
                let hi = (px >> 8) as u8;
                let lo = px as u8;
                let d00 = dst_row0 + col * 4;
                let d10 = dst_row1 + col * 4;
                dst_buf[d00] = hi;
                dst_buf[d00 + 1] = lo;
                dst_buf[d00 + 2] = hi;
                dst_buf[d00 + 3] = lo;
                dst_buf[d10] = hi;
                dst_buf[d10 + 1] = lo;
                dst_buf[d10 + 2] = hi;
                dst_buf[d10 + 3] = lo;
            } else {
                let color = Color::rgba(src_buf[si], src_buf[si + 1], src_buf[si + 2], a);
                for &di in &[
                    dst_row0 + col * 4,
                    dst_row0 + col * 4 + 2,
                    dst_row1 + col * 4,
                    dst_row1 + col * 4 + 2,
                ] {
                    ColorFormat::RGB565Swapped.blend_pixel(dst_buf, di, &color, a, alpha_mode);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_2to2_565sw_to_565sw(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    dx0: i32,
    dy0: i32,
    block_w: usize,
    block_h: usize,
) {
    let src_stride = src.stride();
    let dst_stride = dst.stride();
    let src_buf = src.bytes();
    let dst_buf = dst.bytes_mut();
    for block_row in 0..block_h {
        let src_row_off = (sy0 as usize + block_row) * src_stride + sx0 as usize * 2;
        let dst_row0 = (dy0 as usize + block_row * 2) * dst_stride + dx0 as usize * 2;
        let dst_row1 = dst_row0 + dst_stride;
        for col in 0..block_w {
            let si = src_row_off + col * 2;
            let hi = src_buf[si];
            let lo = src_buf[si + 1];
            let d00 = dst_row0 + col * 4;
            let d10 = dst_row1 + col * 4;
            dst_buf[d00] = hi;
            dst_buf[d00 + 1] = lo;
            dst_buf[d00 + 2] = hi;
            dst_buf[d00 + 3] = lo;
            dst_buf[d10] = hi;
            dst_buf[d10 + 1] = lo;
            dst_buf[d10 + 2] = hi;
            dst_buf[d10 + 3] = lo;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_2to2_argb_to_565(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    dx0: i32,
    dy0: i32,
    block_w: usize,
    block_h: usize,
) {
    let src_stride = src.stride();
    let dst_stride = dst.stride();
    let alpha_mode = dst.alpha_mode();
    let src_buf = src.bytes();
    let dst_buf = dst.bytes_mut();
    for block_row in 0..block_h {
        let src_row_off = (sy0 as usize + block_row) * src_stride + sx0 as usize * 4;
        let dst_row0 = (dy0 as usize + block_row * 2) * dst_stride + dx0 as usize * 2;
        let dst_row1 = dst_row0 + dst_stride;
        for col in 0..block_w {
            let si = src_row_off + col * 4;
            let a = src_buf[si + 3];
            if a == 0 {
                continue;
            }
            if a == 255 {
                let r = src_buf[si] as u16;
                let g = src_buf[si + 1] as u16;
                let b = src_buf[si + 2] as u16;
                let px = ((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3);
                let lo = px as u8;
                let hi = (px >> 8) as u8;
                let d00 = dst_row0 + col * 4;
                let d10 = dst_row1 + col * 4;
                dst_buf[d00] = lo;
                dst_buf[d00 + 1] = hi;
                dst_buf[d00 + 2] = lo;
                dst_buf[d00 + 3] = hi;
                dst_buf[d10] = lo;
                dst_buf[d10 + 1] = hi;
                dst_buf[d10 + 2] = lo;
                dst_buf[d10 + 3] = hi;
            } else {
                let color = Color::rgba(src_buf[si], src_buf[si + 1], src_buf[si + 2], a);
                for &di in &[
                    dst_row0 + col * 4,
                    dst_row0 + col * 4 + 2,
                    dst_row1 + col * 4,
                    dst_row1 + col * 4 + 2,
                ] {
                    ColorFormat::RGB565.blend_pixel(dst_buf, di, &color, a, alpha_mode);
                }
            }
        }
    }
}

/// DDA (digital differential analyzer) blit: one divide per axis at
/// the top of the function, then each row/column just adds the step.
/// Step is stored in Q16.16 so the high word lands on an integer src
/// sample index and the low word carries the fractional error across
/// iterations — identical sampling result to `(drow * sh) / dh` but
/// without RV32's software divide in the inner loop.
#[allow(clippy::too_many_arguments)]
pub fn blit_dda(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    sw: u16,
    sh: u16,
    dx0: i32,
    dy0: i32,
    dw: i32,
    dh: i32,
    clip_x0: i32,
    clip_y0: i32,
    clip_x1: i32,
    clip_y1: i32,
    opa: u8,
    clip_mask: Option<&[u8]>,
) {
    if dw <= 0 || dh <= 0 || opa == 0 {
        return;
    }
    if clip_mask.is_none()
        && super::blit_rgba::try_dda(
            dst,
            src,
            (sx0, sy0, sw, sh),
            (dx0, dy0, dw, dh),
            (clip_x0, clip_y0, clip_x1, clip_y1),
            opa,
        )
    {
        return;
    }
    let x0 = dx0.max(clip_x0).max(0);
    let y0 = dy0.max(clip_y0).max(0);
    let x1 = (dx0 + dw).min(clip_x1).min(i32::from(dst.width()));
    let y1 = (dy0 + dh).min(clip_y1).min(i32::from(dst.height()));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let sx_step = crate::render::sampling::dda_step(sw, dw);
    let sy_step = crate::render::sampling::dda_step(sh, dh);
    let first_sx_acc = ((x0 - dx0) as u32).wrapping_mul(sx_step);
    let mut sy_acc = ((y0 - dy0) as u32).wrapping_mul(sy_step);

    // Unmasked general DDA (indexed I1/I2/I4/I8, RGB565, cross-format):
    // batch identical horizontal source samples into packed/blended spans and
    // memcpy repeated opaque rows so magnified pixel art decodes each texel once.
    if clip_mask.is_none() {
        let format = dst.format();
        let bpp = format.bytes_per_pixel();
        let dst_stride = dst.stride();
        let alpha_mode = dst.alpha_mode();
        let dst_buf = dst.bytes_mut();
        let width_px = (x1 - x0) as usize;
        let row_bytes = width_px * bpp;
        let reuse_rows = sy_step < (1 << 16);
        let mut prev_row: Option<(i32, usize, bool)> = None;

        for iy in y0..y1 {
            let sy = sy0 + (sy_acc >> 16) as i32;
            sy_acc = sy_acc.wrapping_add(sy_step);
            let row_begin = iy as usize * dst_stride + x0 as usize * bpp;

            if reuse_rows
                && let Some((prev_sy, completed_off, true)) = prev_row
                && prev_sy == sy
            {
                let (head, tail) = dst_buf.split_at_mut(row_begin);
                tail[..row_bytes].copy_from_slice(&head[completed_off..completed_off + row_bytes]);
                continue;
            }

            let row_slice = &mut dst_buf[row_begin..row_begin + row_bytes];
            let mut sx_acc = first_sx_acc;
            let mut col = 0usize;
            let mut row_all_opaque = true;

            while col < width_px {
                let sx = sx0 + (sx_acc >> 16) as i32;
                let run_start = col;
                sx_acc = sx_acc.wrapping_add(sx_step);
                col += 1;
                while col < width_px && sx0 + (sx_acc >> 16) as i32 == sx {
                    sx_acc = sx_acc.wrapping_add(sx_step);
                    col += 1;
                }
                let src_color = src.get_pixel(sx, sy);
                let effective_a = ((u16::from(src_color.a) * u16::from(opa)) / 255) as u8;
                if effective_a == 0 {
                    row_all_opaque = false;
                    continue;
                }
                let span = &mut row_slice[run_start * bpp..col * bpp];
                if effective_a == 255 {
                    let packed = format.pack(&src_color).to_le_bytes();
                    for dst_px in span.chunks_exact_mut(bpp) {
                        dst_px.copy_from_slice(&packed[..bpp]);
                    }
                } else {
                    row_all_opaque = false;
                    format.blend_solid_span(span, &src_color, effective_a, alpha_mode);
                }
            }
            if reuse_rows {
                prev_row = Some((sy, row_begin, row_all_opaque));
            }
        }
        return;
    }

    let target_w = dst.width() as usize;
    let mask = clip_mask.expect("checked clip_mask.is_none() above");
    for iy in y0..y1 {
        let sy = sy0 + (sy_acc >> 16) as i32;
        sy_acc = sy_acc.wrapping_add(sy_step);

        let row_mask_off = iy as usize * target_w;
        let mut sx_acc = first_sx_acc;
        for ix in x0..x1 {
            let sx = sx0 + (sx_acc >> 16) as i32;
            sx_acc = sx_acc.wrapping_add(sx_step);

            let src_color = src.get_pixel(sx, sy);
            let mut effective_a = ((u16::from(src_color.a) * u16::from(opa)) / 255) as u8;
            if effective_a == 0 {
                continue;
            }
            let clip_alpha = mask[row_mask_off + ix as usize];
            if clip_alpha == 0 {
                continue;
            }
            if clip_alpha < 255 {
                effective_a = ((u16::from(effective_a) * u16::from(clip_alpha) + 127) / 255) as u8;
                if effective_a == 0 {
                    continue;
                }
            }
            if effective_a == 255 {
                dst.set_pixel(ix, iy, &src_color);
            } else {
                dst.blend_pixel_int(ix, iy, &src_color, effective_a);
            }
        }
    }
}

/// Rounded `SourceOver` blit without a clip mask: routes the straight vertical
/// band and every corner row's solid interior span through the fast unrounded
/// blitters (`blit_1to1_fast` / `blit_2to2_fast` / `blit_dda`) and evaluates
/// `rounded_rect_coverage` only on the ~3–5px AA rim pixels.
#[allow(clippy::too_many_arguments)]
pub fn blit_rounded_source_over(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    sw: u16,
    sh: u16,
    dx0: i32,
    dy0: i32,
    dw: i32,
    dh: i32,
    clip_x0: i32,
    clip_y0: i32,
    clip_x1: i32,
    clip_y1: i32,
    opa: u8,
    phys_radius: crate::types::Fixed,
) {
    use crate::types::{Fixed, Rect};

    if dw <= 0 || dh <= 0 || opa == 0 {
        return;
    }
    let area = Rect::new(dx0, dy0, dw, dh);
    let r = phys_radius.min(area.w / 2).min(area.h / 2);
    if r <= Fixed::ZERO {
        super::blit_dispatch::blit_unrounded_aligned(
            dst, src, sx0, sy0, sw, sh, dx0, dy0, dw, dh, clip_x0, clip_y0, clip_x1, clip_y1, opa,
            None,
        );
        return;
    }

    let vx0 = dx0.max(clip_x0).max(0);
    let vy0 = dy0.max(clip_y0).max(0);
    let vx1 = (dx0 + dw).min(clip_x1).min(i32::from(dst.width()));
    let vy1 = (dy0 + dh).min(clip_y1).min(i32::from(dst.height()));
    if vx0 >= vx1 || vy0 >= vy1 {
        return;
    }

    let r_px = r.ceil().to_int();
    let mid_y0 = (dy0 + r_px).clamp(vy0, vy1);
    let mid_y1 = (dy0 + dh - r_px).clamp(mid_y0, vy1);
    if mid_y1 > mid_y0 {
        super::blit_dispatch::blit_unrounded_aligned(
            dst, src, sx0, sy0, sw, sh, dx0, dy0, dw, dh, vx0, mid_y0, vx1, mid_y1, opa, None,
        );
    }

    let sx_step = crate::render::sampling::dda_step(sw, dw);
    let sy_step = crate::render::sampling::dda_step(sh, dh);
    let dst_w_fixed = Fixed::from_int(dw);
    let dst_h_fixed = Fixed::from_int(dh);

    for (band_y0, band_y1) in [(vy0, mid_y0), (mid_y1, vy1)] {
        for iy in band_y0..band_y1 {
            let (ox0, sx0_row, sx1_row, ox1) = super::rect_fill::rounded_row_spans(area, r, iy);
            let cx0 = ox0.max(vx0);
            let cx1 = ox1.min(vx1);
            if cx0 >= cx1 {
                continue;
            }
            let solid_x0 = sx0_row.clamp(cx0, cx1);
            let solid_x1 = sx1_row.clamp(solid_x0, cx1);
            if solid_x1 > solid_x0 {
                super::blit_dispatch::blit_unrounded_aligned(
                    dst,
                    src,
                    sx0,
                    sy0,
                    sw,
                    sh,
                    dx0,
                    dy0,
                    dw,
                    dh,
                    solid_x0,
                    iy,
                    solid_x1,
                    iy + 1,
                    opa,
                    None,
                );
            }
            let drow = iy - dy0;
            let sy = sy0 + ((drow as u32).wrapping_mul(sy_step) >> 16) as i32;
            let rel_y = Fixed::from_int(drow);
            for edge in [cx0..solid_x0, solid_x1..cx1] {
                for ix in edge {
                    let dcol = ix - dx0;
                    let sx = sx0 + ((dcol as u32).wrapping_mul(sx_step) >> 16) as i32;
                    let src_color = src.get_pixel(sx, sy);
                    let base_a = ((u16::from(src_color.a) * u16::from(opa)) / 255) as u8;
                    if base_a == 0 {
                        continue;
                    }
                    let cov = super::rect_fill::rounded_rect_coverage(
                        Fixed::from_int(dcol),
                        rel_y,
                        dst_w_fixed,
                        dst_h_fixed,
                        r,
                    );
                    let effective_a = (cov * Fixed::from_int(i32::from(base_a)))
                        .to_int()
                        .clamp(0, 255) as u8;
                    if effective_a > 0 {
                        dst.blend_pixel_int(ix, iy, &src_color, effective_a);
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn blit_composite_dda(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    sx0: i32,
    sy0: i32,
    sw: u16,
    sh: u16,
    dx0: i32,
    dy0: i32,
    dw: i32,
    dh: i32,
    clip_x0: i32,
    clip_y0: i32,
    clip_x1: i32,
    clip_y1: i32,
    opa: u8,
    mode: crate::render::command::CompositeMode,
    phys_radius: crate::types::Fixed,
    clip_mask: Option<&[u8]>,
) {
    use crate::types::Fixed;

    let has_radius = phys_radius != Fixed::ZERO;
    if matches!(mode, crate::render::command::CompositeMode::SourceOver) && !has_radius {
        blit_dda(
            dst, src, sx0, sy0, sw, sh, dx0, dy0, dw, dh, clip_x0, clip_y0, clip_x1, clip_y1, opa,
            clip_mask,
        );
        return;
    }

    let sx_step = crate::render::sampling::dda_step(sw, dw);
    let sy_step = crate::render::sampling::dda_step(sh, dh);
    let dst_w_logical = Fixed::from_int(dw);
    let dst_h_logical = Fixed::from_int(dh);
    let r = phys_radius.min(dst_w_logical / 2).min(dst_h_logical / 2);
    let target_w = dst.width() as usize;

    let mut sy_acc: u32 = 0;
    for drow in 0..dh {
        let iy = dy0 + drow;
        if iy < clip_y0 || iy >= clip_y1 {
            sy_acc = sy_acc.wrapping_add(sy_step);
            continue;
        }
        let sy = sy0 + (sy_acc >> 16) as i32;
        sy_acc = sy_acc.wrapping_add(sy_step);
        let row_mask_off = iy as usize * target_w;

        let mut sx_acc: u32 = 0;
        for dcol in 0..dw {
            let ix = dx0 + dcol;
            if ix < clip_x0 || ix >= clip_x1 {
                sx_acc = sx_acc.wrapping_add(sx_step);
                continue;
            }
            let sx = sx0 + (sx_acc >> 16) as i32;
            sx_acc = sx_acc.wrapping_add(sx_step);

            let src_color = src.get_pixel(sx, sy);
            let mut effective_a = ((src_color.a as u16 * opa as u16) / 255) as u8;
            if has_radius {
                let cov = super::rect_fill::rounded_rect_coverage(
                    Fixed::from_int(dcol),
                    Fixed::from_int(drow),
                    dst_w_logical,
                    dst_h_logical,
                    r,
                );
                effective_a = (cov * Fixed::from_int(effective_a as i32))
                    .to_int()
                    .clamp(0, 255) as u8;
            }
            if let Some(mask) = clip_mask {
                let clip_alpha = mask[row_mask_off + ix as usize];
                if clip_alpha == 0 {
                    continue;
                }
                if clip_alpha < 255 {
                    effective_a = ((effective_a as u16 * clip_alpha as u16 + 127) / 255) as u8;
                }
            }
            if effective_a == 0 {
                continue;
            }
            dst.composite_pixel_int(ix, iy, &src_color, effective_a, mode);
        }
    }
}

struct IndexedLut<'a, const N: usize> {
    packed: [u32; N],
    alphas: [u8; N],
    palette_rgba: &'a [u8],
    dst_format: ColorFormat,
    alpha_mode: crate::render::texture::AlphaMode,
}

impl<'a, const N: usize> IndexedLut<'a, N> {
    #[inline]
    fn bake(
        palette_rgba: &'a [u8],
        dst_format: ColorFormat,
        alpha_mode: crate::render::texture::AlphaMode,
    ) -> Self {
        let mut packed = [0u32; N];
        let mut alphas = [0u8; N];
        for ((dst_px, dst_a), rgba) in packed
            .iter_mut()
            .zip(alphas.iter_mut())
            .zip(palette_rgba.chunks_exact(4))
        {
            let a = rgba[3];
            *dst_a = a;
            if a == 255 {
                *dst_px = dst_format.pack(&Color::rgba(rgba[0], rgba[1], rgba[2], 255));
            }
        }
        Self {
            packed,
            alphas,
            palette_rgba,
            dst_format,
            alpha_mode,
        }
    }

    #[inline(always)]
    fn emit_1px<const BPP: usize>(&self, idx: usize, dst_buf: &mut [u8], dst_off: usize) {
        let a = self.alphas[idx];
        if a == 0 {
            return;
        }
        if a == 255 {
            write_packed_pixel::<BPP>(dst_buf, dst_off, self.packed[idx]);
        } else {
            let p = idx * 4;
            let color = Color::rgba(
                self.palette_rgba[p],
                self.palette_rgba[p + 1],
                self.palette_rgba[p + 2],
                a,
            );
            self.dst_format
                .blend_pixel(dst_buf, dst_off, &color, a, self.alpha_mode);
        }
    }

    #[inline(always)]
    fn emit_2x2<const BPP: usize>(&self, idx: usize, dst_buf: &mut [u8], d00: usize, d10: usize) {
        let a = self.alphas[idx];
        if a == 0 {
            return;
        }
        if a == 255 {
            let px = self.packed[idx];
            write_packed_pixel::<BPP>(dst_buf, d00, px);
            write_packed_pixel::<BPP>(dst_buf, d00 + BPP, px);
            write_packed_pixel::<BPP>(dst_buf, d10, px);
            write_packed_pixel::<BPP>(dst_buf, d10 + BPP, px);
        } else {
            let p = idx * 4;
            let color = Color::rgba(
                self.palette_rgba[p],
                self.palette_rgba[p + 1],
                self.palette_rgba[p + 2],
                a,
            );
            self.dst_format
                .blend_pixel(dst_buf, d00, &color, a, self.alpha_mode);
            self.dst_format
                .blend_pixel(dst_buf, d00 + BPP, &color, a, self.alpha_mode);
            self.dst_format
                .blend_pixel(dst_buf, d10, &color, a, self.alpha_mode);
            self.dst_format
                .blend_pixel(dst_buf, d10 + BPP, &color, a, self.alpha_mode);
        }
    }
}

#[inline(always)]
fn write_packed_pixel<const BPP: usize>(dst_buf: &mut [u8], offset: usize, packed: u32) {
    let bytes = packed.to_le_bytes();
    dst_buf[offset..offset + BPP].copy_from_slice(&bytes[..BPP]);
}

#[allow(clippy::too_many_arguments)]
fn blit_1to1_indexed<const N: usize, const IS_I4: bool, const BPP: usize>(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    palette_rgba: &[u8],
    sx0: i32,
    sy0: i32,
    dx0: i32,
    dy0: i32,
    run_w: usize,
    run_h: usize,
) {
    let lut = IndexedLut::<N>::bake(palette_rgba, dst.format(), dst.alpha_mode());
    let src_stride = src.stride();
    let dst_stride = dst.stride();
    let src_buf = src.bytes();
    let dst_buf = dst.bytes_mut();
    let start_nib = usize::from(src.bit_offset() >> 2) + sx0 as usize;

    for row in 0..run_h {
        let src_row_base = (sy0 as usize + row) * src_stride;
        let mut dst_off = (dy0 as usize + row) * dst_stride + dx0 as usize * BPP;
        if IS_I4 {
            let mut rem = run_w;
            let mut byte_idx = src_row_base + (start_nib >> 1);
            if (start_nib & 1) != 0 && rem > 0 {
                lut.emit_1px::<BPP>(usize::from(src_buf[byte_idx] & 0x0f), dst_buf, dst_off);
                dst_off += BPP;
                byte_idx += 1;
                rem -= 1;
            }
            let pairs = rem >> 1;
            for &byte in &src_buf[byte_idx..byte_idx + pairs] {
                lut.emit_1px::<BPP>(usize::from(byte >> 4), dst_buf, dst_off);
                lut.emit_1px::<BPP>(usize::from(byte & 0x0f), dst_buf, dst_off + BPP);
                dst_off += BPP * 2;
            }
            if (rem & 1) != 0 {
                lut.emit_1px::<BPP>(
                    usize::from(src_buf[byte_idx + pairs] >> 4),
                    dst_buf,
                    dst_off,
                );
            }
        } else {
            let src_start = src_row_base + sx0 as usize;
            for &idx in &src_buf[src_start..src_start + run_w] {
                lut.emit_1px::<BPP>(usize::from(idx), dst_buf, dst_off);
                dst_off += BPP;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_2to2_indexed<const N: usize, const IS_I4: bool, const BPP: usize>(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    palette_rgba: &[u8],
    sx0: i32,
    sy0: i32,
    dx0: i32,
    dy0: i32,
    block_w: usize,
    block_h: usize,
) {
    let lut = IndexedLut::<N>::bake(palette_rgba, dst.format(), dst.alpha_mode());
    let src_stride = src.stride();
    let dst_stride = dst.stride();
    let src_buf = src.bytes();
    let dst_buf = dst.bytes_mut();
    let start_nib = usize::from(src.bit_offset() >> 2) + sx0 as usize;
    let step_x = BPP * 2;

    for block_row in 0..block_h {
        let src_row_base = (sy0 as usize + block_row) * src_stride;
        let mut d00 = (dy0 as usize + block_row * 2) * dst_stride + dx0 as usize * BPP;
        let mut d10 = d00 + dst_stride;
        if IS_I4 {
            let mut rem = block_w;
            let mut byte_idx = src_row_base + (start_nib >> 1);
            if (start_nib & 1) != 0 && rem > 0 {
                lut.emit_2x2::<BPP>(usize::from(src_buf[byte_idx] & 0x0f), dst_buf, d00, d10);
                d00 += step_x;
                d10 += step_x;
                byte_idx += 1;
                rem -= 1;
            }
            let pairs = rem >> 1;
            for &byte in &src_buf[byte_idx..byte_idx + pairs] {
                lut.emit_2x2::<BPP>(usize::from(byte >> 4), dst_buf, d00, d10);
                lut.emit_2x2::<BPP>(
                    usize::from(byte & 0x0f),
                    dst_buf,
                    d00 + step_x,
                    d10 + step_x,
                );
                d00 += step_x * 2;
                d10 += step_x * 2;
            }
            if (rem & 1) != 0 {
                lut.emit_2x2::<BPP>(
                    usize::from(src_buf[byte_idx + pairs] >> 4),
                    dst_buf,
                    d00,
                    d10,
                );
            }
        } else {
            let src_start = src_row_base + sx0 as usize;
            for &idx in &src_buf[src_start..src_start + block_w] {
                lut.emit_2x2::<BPP>(usize::from(idx), dst_buf, d00, d10);
                d00 += step_x;
                d10 += step_x;
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sw/blit_fast.rs"]
mod tests;
