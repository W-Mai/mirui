//! Packed direct-format rows for the existing nearest-neighbor sampling paths.
use crate::render::math::{rgb565_pack, rgb565_unpack};
use crate::render::sampling::SampleAxis;
use crate::render::texture::pixels::{
    ROUND_565, blend_565_pixel, blend_565_pixel_fast, blend_565_pixel_fast_a5, blend_565_span,
    blend_565_span_fast, fill_565_opaque_span,
};
use crate::render::texture::{AlphaMode, ColorFormat, TexturePixels, TexturePixelsMut};
use crate::types::{Color, Fixed, Rect};

#[inline]
fn accepts_source_bounds(src: &TexturePixels<'_>, rect: (i32, i32, i32, i32)) -> bool {
    let (x, y, w, h) = rect;
    x >= 0
        && y >= 0
        && w > 0
        && h > 0
        && i64::from(x) + i64::from(w) <= i64::from(src.width())
        && i64::from(y) + i64::from(h) <= i64::from(src.height())
}

fn accepts(
    dst: &TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    rect: (i32, i32, i32, i32),
) -> bool {
    dst.format() == ColorFormat::RGBA8888
        && src.direct_format() == Some(ColorFormat::RGBA8888)
        && accepts_source_bounds(src, rect)
}

#[inline(always)]
fn pack_565_bytes<const SWAPPED: bool>(r: u8, g: u8, b: u8) -> [u8; 2] {
    let px = rgb565_pack(r, g, b);
    if SWAPPED {
        px.to_be_bytes()
    } else {
        px.to_le_bytes()
    }
}

#[inline]
fn over(dst: &mut [u8], src: &[u8], alpha: u8, mode: AlphaMode) {
    if alpha == 255 {
        dst.copy_from_slice(&[src[0], src[1], src[2], 255]);
    } else if alpha != 0 {
        ColorFormat::RGBA8888.blend_pixel(
            dst,
            0,
            &Color::rgba(src[0], src[1], src[2], src[3]),
            alpha,
            mode,
        );
    }
}

pub(super) fn try_dda(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    rect: (i32, i32, u16, u16),
    destination: (i32, i32, i32, i32),
    clip: (i32, i32, i32, i32),
    opacity: u8,
    fast_blend_565: bool,
) -> bool {
    let (sx, sy, sw, sh) = rect;
    let (dx, dy, dw, dh) = destination;
    if dw <= 0 || dh <= 0 || !accepts_source_bounds(src, (sx, sy, i32::from(sw), i32::from(sh))) {
        return false;
    }
    let Some(src_fmt) = src.direct_format() else {
        return false;
    };
    let dst_fmt = dst.format();
    let supported = matches!(
        (src_fmt, dst_fmt),
        (
            ColorFormat::RGBA8888,
            ColorFormat::RGBA8888 | ColorFormat::RGB565 | ColorFormat::RGB565Swapped
        ) | (ColorFormat::RGB565, ColorFormat::RGB565)
            | (ColorFormat::RGB565Swapped, ColorFormat::RGB565Swapped)
    );
    if !supported {
        return false;
    }
    if opacity == 0 {
        return true;
    }
    let (cx0, cy0, cx1, cy1) = clip;
    let x0 = i64::from(dx).max(i64::from(cx0)).max(0);
    let y0 = i64::from(dy).max(i64::from(cy0)).max(0);
    let x1 = (i64::from(dx) + i64::from(dw))
        .min(i64::from(cx1))
        .min(i64::from(dst.width()));
    let y1 = (i64::from(dy) + i64::from(dh))
        .min(i64::from(cy1))
        .min(i64::from(dst.height()));
    if x0 >= x1 || y0 >= y1 {
        return true;
    }
    let xs = crate::render::sampling::dda_step(sw, dw);
    let ys = crate::render::sampling::dda_step(sh, dh);
    let first_x = (x0 - i64::from(dx)) as u32;
    let y_acc = ((y0 - i64::from(dy)) as u32).wrapping_mul(ys);
    let bounds = (x0 as usize, y0 as usize, x1 as usize, y1 as usize);
    match (src_fmt, dst_fmt) {
        (ColorFormat::RGBA8888, ColorFormat::RGBA8888) => {
            dda_rgba_to_rgba(dst, src, rect, bounds, first_x, y_acc, xs, ys, opacity);
        }
        (ColorFormat::RGBA8888, ColorFormat::RGB565) => {
            dda_rgba_to_565::<false>(
                dst,
                src,
                rect,
                bounds,
                first_x,
                y_acc,
                xs,
                ys,
                opacity,
                fast_blend_565,
            );
        }
        (ColorFormat::RGBA8888, ColorFormat::RGB565Swapped) => {
            dda_rgba_to_565::<true>(
                dst,
                src,
                rect,
                bounds,
                first_x,
                y_acc,
                xs,
                ys,
                opacity,
                fast_blend_565,
            );
        }
        (ColorFormat::RGB565, ColorFormat::RGB565) => {
            dda_565_same::<false>(
                dst,
                src,
                rect,
                bounds,
                first_x,
                y_acc,
                xs,
                ys,
                opacity,
                fast_blend_565,
            );
        }
        (ColorFormat::RGB565Swapped, ColorFormat::RGB565Swapped) => {
            dda_565_same::<true>(
                dst,
                src,
                rect,
                bounds,
                first_x,
                y_acc,
                xs,
                ys,
                opacity,
                fast_blend_565,
            );
        }
        _ => return false,
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn dda_rgba_to_rgba(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    rect: (i32, i32, u16, u16),
    bounds: (usize, usize, usize, usize),
    first_x: u32,
    mut y_acc: u32,
    xs: u32,
    ys: u32,
    opacity: u8,
) {
    let (sx, sy, sw, _) = rect;
    let (x0, y0, x1, y1) = bounds;
    let src_stride = src.stride();
    let dst_stride = dst.stride();
    let mode = dst.alpha_mode();
    let source = src.bytes();
    let target = dst.bytes_mut();
    let reuse_rows = opacity == 255 && ys < 1 << 16;
    let mut previous_row = None;
    for y in y0..y1 {
        let row = (sy as usize + (y_acc >> 16) as usize) * src_stride + sx as usize * 4;
        y_acc = y_acc.wrapping_add(ys);
        let pixels = &source[row..row + usize::from(sw) * 4];
        let begin = y * dst_stride + x0 * 4;
        let end = y * dst_stride + x1 * 4;
        let mut row_opaque = false;
        if reuse_rows {
            match previous_row {
                Some((source_row, completed_row, opaque)) if source_row == row => {
                    if opaque {
                        let (completed, destination) = target.split_at_mut(begin);
                        destination[..end - begin].copy_from_slice(
                            &completed[completed_row..completed_row + end - begin],
                        );
                        continue;
                    }
                }
                _ => {
                    row_opaque = super::blit_fast::row_all_opaque_rgba(pixels);
                    previous_row = Some((row, begin, row_opaque));
                }
            }
        }
        let mut x_acc = first_x.wrapping_mul(xs);
        if row_opaque {
            for pixel in target[begin..end].chunks_exact_mut(4) {
                let index = (x_acc >> 16) as usize * 4;
                pixel.copy_from_slice(&pixels[index..index + 4]);
                x_acc = x_acc.wrapping_add(xs);
            }
        } else {
            for pixel in target[begin..end].chunks_exact_mut(4) {
                let index = (x_acc >> 16) as usize * 4;
                let color = &pixels[index..index + 4];
                x_acc = x_acc.wrapping_add(xs);
                let alpha = (u16::from(color[3]) * u16::from(opacity) / 255) as u8;
                over(pixel, color, alpha, mode);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn dda_rgba_to_565<const SWAPPED: bool>(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    rect: (i32, i32, u16, u16),
    bounds: (usize, usize, usize, usize),
    first_x: u32,
    mut y_acc: u32,
    xs: u32,
    ys: u32,
    opacity: u8,
    fast_blend_565: bool,
) {
    let (sx, sy, sw, _) = rect;
    let (x0, y0, x1, y1) = bounds;
    let format = if SWAPPED {
        ColorFormat::RGB565Swapped
    } else {
        ColorFormat::RGB565
    };
    let src_stride = src.stride();
    let dst_stride = dst.stride();
    let mode = dst.alpha_mode();
    let source = src.bytes();
    let target = dst.bytes_mut();
    let width_px = x1 - x0;
    let reuse_rows = opacity == 255 && ys < (1 << 16);
    // Only batch horizontal runs at >= 2x magnification; slight spring
    // overshoots (e.g. 1.01x..1.12x) have 1-pixel runs where run-length
    // tracking and per-pixel span calls cost more than a straight loop.
    let upscale_x = xs <= (1 << 15);
    let opa_a5 = (u32::from(opacity) + 4) >> 3;
    let opa_inv = 32 - opa_a5;
    let fast_opaque_blend = fast_blend_565 && mode == AlphaMode::Opaque && opacity < 255;
    let mut previous_row: Option<(usize, usize, bool)> = None;

    for y in y0..y1 {
        let row = (sy as usize + (y_acc >> 16) as usize) * src_stride + sx as usize * 4;
        y_acc = y_acc.wrapping_add(ys);
        let pixels = &source[row..row + usize::from(sw) * 4];
        let begin = y * dst_stride + x0 * 2;
        let end = y * dst_stride + x1 * 2;
        let mut row_opaque = false;
        if reuse_rows {
            match previous_row {
                Some((source_row, completed_row, opaque)) if source_row == row => {
                    if opaque {
                        let (completed, destination) = target.split_at_mut(begin);
                        destination[..end - begin].copy_from_slice(
                            &completed[completed_row..completed_row + end - begin],
                        );
                        continue;
                    }
                }
                _ => {
                    row_opaque = super::blit_fast::row_all_opaque_rgba(pixels);
                    previous_row = Some((row, begin, row_opaque));
                }
            }
        } else if (opacity == 255 && usize::from(sw) <= width_px)
            || (fast_opaque_blend && usize::from(sw) <= width_px * 2)
        {
            row_opaque = super::blit_fast::row_all_opaque_rgba(pixels);
        }

        let dst_row = &mut target[begin..end];
        let mut x_acc = first_x.wrapping_mul(xs);
        if upscale_x {
            let mut col = 0usize;
            while col < width_px {
                let sample = (x_acc >> 16) as usize;
                let run_start = col;
                x_acc = x_acc.wrapping_add(xs);
                col += 1;
                while col < width_px && (x_acc >> 16) as usize == sample {
                    x_acc = x_acc.wrapping_add(xs);
                    col += 1;
                }
                let off = sample * 4;
                let r = pixels[off];
                let g = pixels[off + 1];
                let b = pixels[off + 2];
                let src_a = pixels[off + 3];
                let alpha = if row_opaque {
                    opacity
                } else if src_a == 0 {
                    continue;
                } else if src_a == 255 {
                    opacity
                } else if opacity == 255 {
                    src_a
                } else {
                    ((u16::from(src_a) * u16::from(opacity)) / 255) as u8
                };
                if alpha == 0 {
                    continue;
                }
                let span = &mut dst_row[run_start * 2..col * 2];
                if alpha == 255 {
                    fill_565_opaque_span(span, pack_565_bytes::<SWAPPED>(r, g, b));
                } else if mode == AlphaMode::Opaque {
                    if fast_blend_565 {
                        blend_565_span_fast(span, &Color::rgba(r, g, b, src_a), alpha, SWAPPED);
                    } else {
                        blend_565_span(span, &Color::rgba(r, g, b, src_a), alpha, SWAPPED);
                    }
                } else {
                    format.blend_solid_span(span, &Color::rgba(r, g, b, src_a), alpha, mode);
                }
            }
        } else if row_opaque && opacity == 255 {
            let mut chunks = dst_row.chunks_exact_mut(4);
            for quad in &mut chunks {
                let i0 = (x_acc >> 16) as usize * 4;
                x_acc = x_acc.wrapping_add(xs);
                let i1 = (x_acc >> 16) as usize * 4;
                x_acc = x_acc.wrapping_add(xs);
                let p0 = pack_565_bytes::<SWAPPED>(pixels[i0], pixels[i0 + 1], pixels[i0 + 2]);
                let p1 = pack_565_bytes::<SWAPPED>(pixels[i1], pixels[i1 + 1], pixels[i1 + 2]);
                quad.copy_from_slice(&[p0[0], p0[1], p1[0], p1[1]]);
            }
            let rem = chunks.into_remainder();
            if rem.len() >= 2 {
                let i0 = (x_acc >> 16) as usize * 4;
                rem[..2].copy_from_slice(&pack_565_bytes::<SWAPPED>(
                    pixels[i0],
                    pixels[i0 + 1],
                    pixels[i0 + 2],
                ));
            }
        } else if row_opaque && fast_opaque_blend {
            if opa_a5 == 0 {
                continue;
            }
            if opa_a5 >= 32 {
                for pixel in dst_row.chunks_exact_mut(2) {
                    let off = (x_acc >> 16) as usize * 4;
                    x_acc = x_acc.wrapping_add(xs);
                    pixel.copy_from_slice(&pack_565_bytes::<SWAPPED>(
                        pixels[off],
                        pixels[off + 1],
                        pixels[off + 2],
                    ));
                }
            } else {
                for pixel in dst_row.chunks_exact_mut(2) {
                    let off = (x_acc >> 16) as usize * 4;
                    x_acc = x_acc.wrapping_add(xs);
                    let s = u32::from(rgb565_pack(pixels[off], pixels[off + 1], pixels[off + 2]));
                    let sp = (s | (s << 16)) & 0x07E0_F81F;
                    let d = u32::from(if SWAPPED {
                        u16::from_be_bytes([pixel[0], pixel[1]])
                    } else {
                        u16::from_le_bytes([pixel[0], pixel[1]])
                    });
                    let dp = (d | (d << 16)) & 0x07E0_F81F;
                    let out = ((sp * opa_a5 + dp * opa_inv + ROUND_565) >> 5) & 0x07E0_F81F;
                    let packed = if SWAPPED {
                        ((out | (out >> 16)) as u16).to_be_bytes()
                    } else {
                        ((out | (out >> 16)) as u16).to_le_bytes()
                    };
                    pixel[0] = packed[0];
                    pixel[1] = packed[1];
                }
            }
        } else if fast_opaque_blend {
            if opa_a5 == 0 {
                continue;
            }
            for pixel in dst_row.chunks_exact_mut(2) {
                let off = (x_acc >> 16) as usize * 4;
                x_acc = x_acc.wrapping_add(xs);
                let src_a = pixels[off + 3];
                if src_a == 0 {
                    continue;
                }
                let src_le = rgb565_pack(pixels[off], pixels[off + 1], pixels[off + 2]);
                let a5 = if src_a == 255 {
                    opa_a5
                } else {
                    let alpha = ((u16::from(src_a) * u16::from(opacity)) / 255) as u8;
                    (u32::from(alpha) + 4) >> 3
                };
                blend_565_pixel_fast_a5(pixel, src_le, a5, SWAPPED);
            }
        } else {
            for pixel in dst_row.chunks_exact_mut(2) {
                let off = (x_acc >> 16) as usize * 4;
                x_acc = x_acc.wrapping_add(xs);
                let src_a = pixels[off + 3];
                if src_a == 0 {
                    continue;
                }
                let alpha = if src_a == 255 {
                    opacity
                } else if opacity == 255 {
                    src_a
                } else {
                    ((u16::from(src_a) * u16::from(opacity)) / 255) as u8
                };
                if alpha == 0 {
                    continue;
                }
                if alpha == 255 {
                    pixel.copy_from_slice(&pack_565_bytes::<SWAPPED>(
                        pixels[off],
                        pixels[off + 1],
                        pixels[off + 2],
                    ));
                } else {
                    let color = Color::rgba(pixels[off], pixels[off + 1], pixels[off + 2], src_a);
                    if mode == AlphaMode::Opaque {
                        if fast_blend_565 {
                            blend_565_pixel_fast(pixel, &color, alpha, SWAPPED);
                        } else {
                            blend_565_pixel(pixel, &color, alpha, SWAPPED);
                        }
                    } else {
                        format.blend_pixel(pixel, 0, &color, alpha, mode);
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn dda_565_same<const SWAPPED: bool>(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    rect: (i32, i32, u16, u16),
    bounds: (usize, usize, usize, usize),
    first_x: u32,
    mut y_acc: u32,
    xs: u32,
    ys: u32,
    opacity: u8,
    fast_blend_565: bool,
) {
    let (sx, sy, sw, _) = rect;
    let (x0, y0, x1, y1) = bounds;
    let format = if SWAPPED {
        ColorFormat::RGB565Swapped
    } else {
        ColorFormat::RGB565
    };
    let src_stride = src.stride();
    let dst_stride = dst.stride();
    let mode = dst.alpha_mode();
    let source = src.bytes();
    let target = dst.bytes_mut();
    let width_px = x1 - x0;
    let reuse_rows = opacity == 255 && ys < (1 << 16);
    let upscale_x = xs <= (1 << 15);
    let opa_a5 = (u32::from(opacity) + 4) >> 3;
    let opa_inv = 32 - opa_a5;
    let fast_opaque_blend = fast_blend_565 && mode == AlphaMode::Opaque && opacity < 255;
    let mut previous_row: Option<(usize, usize)> = None;

    for y in y0..y1 {
        let row = (sy as usize + (y_acc >> 16) as usize) * src_stride + sx as usize * 2;
        y_acc = y_acc.wrapping_add(ys);
        let pixels = &source[row..row + usize::from(sw) * 2];
        let begin = y * dst_stride + x0 * 2;
        let end = y * dst_stride + x1 * 2;
        if reuse_rows {
            if let Some((source_row, completed_row)) = previous_row
                && source_row == row
            {
                let (completed, destination) = target.split_at_mut(begin);
                destination[..end - begin]
                    .copy_from_slice(&completed[completed_row..completed_row + end - begin]);
                continue;
            }
            previous_row = Some((row, begin));
        }

        let dst_row = &mut target[begin..end];
        let mut x_acc = first_x.wrapping_mul(xs);
        if opacity == 255 {
            if upscale_x {
                let mut col = 0usize;
                while col < width_px {
                    let sample = (x_acc >> 16) as usize;
                    let run_start = col;
                    x_acc = x_acc.wrapping_add(xs);
                    col += 1;
                    while col < width_px && (x_acc >> 16) as usize == sample {
                        x_acc = x_acc.wrapping_add(xs);
                        col += 1;
                    }
                    let off = sample * 2;
                    fill_565_opaque_span(
                        &mut dst_row[run_start * 2..col * 2],
                        [pixels[off], pixels[off + 1]],
                    );
                }
            } else {
                let mut chunks = dst_row.chunks_exact_mut(4);
                for quad in &mut chunks {
                    let i0 = (x_acc >> 16) as usize * 2;
                    x_acc = x_acc.wrapping_add(xs);
                    let i1 = (x_acc >> 16) as usize * 2;
                    x_acc = x_acc.wrapping_add(xs);
                    quad.copy_from_slice(&[pixels[i0], pixels[i0 + 1], pixels[i1], pixels[i1 + 1]]);
                }
                let rem = chunks.into_remainder();
                if rem.len() >= 2 {
                    let i0 = (x_acc >> 16) as usize * 2;
                    rem[..2].copy_from_slice(&[pixels[i0], pixels[i0 + 1]]);
                }
            }
        } else if upscale_x {
            let mut col = 0usize;
            while col < width_px {
                let sample = (x_acc >> 16) as usize;
                let run_start = col;
                x_acc = x_acc.wrapping_add(xs);
                col += 1;
                while col < width_px && (x_acc >> 16) as usize == sample {
                    x_acc = x_acc.wrapping_add(xs);
                    col += 1;
                }
                let off = sample * 2;
                let raw = if SWAPPED {
                    u16::from_be_bytes([pixels[off], pixels[off + 1]])
                } else {
                    u16::from_le_bytes([pixels[off], pixels[off + 1]])
                };
                let (r, g, b) = rgb565_unpack(raw);
                let color = Color::rgb(r, g, b);
                let span = &mut dst_row[run_start * 2..col * 2];
                if mode == AlphaMode::Opaque {
                    if fast_blend_565 {
                        blend_565_span_fast(span, &color, opacity, SWAPPED);
                    } else {
                        blend_565_span(span, &color, opacity, SWAPPED);
                    }
                } else {
                    format.blend_solid_span(span, &color, opacity, mode);
                }
            }
        } else if fast_opaque_blend {
            if opa_a5 == 0 {
                continue;
            }
            if opa_a5 >= 32 {
                for pixel in dst_row.chunks_exact_mut(2) {
                    let off = (x_acc >> 16) as usize * 2;
                    x_acc = x_acc.wrapping_add(xs);
                    pixel[0] = pixels[off];
                    pixel[1] = pixels[off + 1];
                }
            } else {
                for pixel in dst_row.chunks_exact_mut(2) {
                    let off = (x_acc >> 16) as usize * 2;
                    x_acc = x_acc.wrapping_add(xs);
                    let s = u32::from(if SWAPPED {
                        u16::from_be_bytes([pixels[off], pixels[off + 1]])
                    } else {
                        u16::from_le_bytes([pixels[off], pixels[off + 1]])
                    });
                    let sp = (s | (s << 16)) & 0x07E0_F81F;
                    let d = u32::from(if SWAPPED {
                        u16::from_be_bytes([pixel[0], pixel[1]])
                    } else {
                        u16::from_le_bytes([pixel[0], pixel[1]])
                    });
                    let dp = (d | (d << 16)) & 0x07E0_F81F;
                    let out = ((sp * opa_a5 + dp * opa_inv + ROUND_565) >> 5) & 0x07E0_F81F;
                    let packed = if SWAPPED {
                        ((out | (out >> 16)) as u16).to_be_bytes()
                    } else {
                        ((out | (out >> 16)) as u16).to_le_bytes()
                    };
                    pixel[0] = packed[0];
                    pixel[1] = packed[1];
                }
            }
        } else {
            for pixel in dst_row.chunks_exact_mut(2) {
                let off = (x_acc >> 16) as usize * 2;
                x_acc = x_acc.wrapping_add(xs);
                let raw = if SWAPPED {
                    u16::from_be_bytes([pixels[off], pixels[off + 1]])
                } else {
                    u16::from_le_bytes([pixels[off], pixels[off + 1]])
                };
                let (r, g, b) = rgb565_unpack(raw);
                let color = Color::rgb(r, g, b);
                if mode == AlphaMode::Opaque {
                    blend_565_pixel(pixel, &color, opacity, SWAPPED);
                } else {
                    format.blend_pixel(pixel, 0, &color, opacity, mode);
                }
            }
        }
    }
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn blend_fractional_edge_run(
    slice: &mut [u8],
    pixels: &[u8],
    xs: &mut SampleAxis,
    sw: i32,
    start_x: i32,
    area_x: Fixed,
    right: Fixed,
    opacity: u8,
    mode: AlphaMode,
) {
    for (i, pixel) in slice.chunks_exact_mut(4).enumerate() {
        let index = xs.next(sw) as usize * 4;
        let color = &pixels[index..index + 4];
        let src_a = color[3];
        if src_a == 0 {
            continue;
        }
        let a = if src_a == 255 {
            opacity
        } else if opacity == 255 {
            src_a
        } else {
            ((u16::from(src_a) * u16::from(opacity) + 127) / 255) as u8
        };
        let cov = super::rect_fill::pixel_axis_coverage(area_x, right, start_x + i as i32);
        let alpha = (Fixed::from_int(i32::from(a)) * cov).to_int() as u8;
        over(pixel, color, alpha, mode);
    }
}

pub(super) fn try_fractional(
    dst: &mut TexturePixelsMut<'_>,
    src: &TexturePixels<'_>,
    rect: (i32, i32, i32, i32),
    area: Rect,
    clip: Rect,
    opacity: u8,
) -> bool {
    if area.w <= Fixed::ZERO || area.h <= Fixed::ZERO || !accepts(dst, src, rect) {
        return false;
    }
    if opacity == 0 {
        return true;
    }
    let Some(draw) = area
        .intersect(&clip)
        .and_then(|r| r.intersect(&Rect::new(0, 0, dst.width(), dst.height())))
    else {
        return true;
    };
    let (x0, y0, x1, y1) = draw.pixel_bounds();
    let (sx, sy, sw, sh) = rect;
    let first_x = SampleAxis::new(x0, area.x, area.w, sw);
    let mut ys = SampleAxis::new(y0, area.y, area.h, sh);
    let right = area.x + area.w;
    let bottom = area.y + area.h;
    let left_full = area.x.ceil().to_int();
    let right_full = right.floor().to_int();
    let ix0 = x0.max(left_full);
    let ix1 = x1.min(right_full);
    let source_stride = src.stride();
    let target_stride = dst.stride();
    let mode = dst.alpha_mode();
    let source = src.bytes();
    let target = dst.bytes_mut();
    let batch_pixels = mode == AlphaMode::Opaque && Fixed::from_int(sw) * 2 <= area.w;
    let reuse_rows = opacity == 255 && Fixed::from_int(sh) < area.h && ix0 < ix1;
    let interior_bytes = if ix0 < ix1 {
        (ix1 - ix0) as usize * 4
    } else {
        0
    };
    let mut previous_row: Option<(usize, usize, bool)> = None;
    for y in y0..y1 {
        let source_y = ys.next(sh);
        let coverage_y = super::rect_fill::pixel_axis_coverage(area.y, bottom, y);
        if (Fixed::from_int(i32::from(opacity)) * coverage_y).to_int() == 0 {
            continue;
        }
        let row = (sy + source_y) as usize * source_stride + sx as usize * 4;
        let pixels = &source[row..row + sw as usize * 4];
        let begin = y as usize * target_stride + x0 as usize * 4;
        let end = y as usize * target_stride + x1 as usize * 4;

        if reuse_rows && coverage_y == Fixed::ONE {
            let cur_interior = y as usize * target_stride + ix0 as usize * 4;
            match previous_row {
                Some((prev_row, completed_interior, true)) if prev_row == row => {
                    let (completed, destination) = target.split_at_mut(cur_interior);
                    destination[..interior_bytes].copy_from_slice(
                        &completed[completed_interior..completed_interior + interior_bytes],
                    );
                    if x0 < ix0 {
                        let mut xs = first_x;
                        for (i, pixel) in
                            target[begin..cur_interior].chunks_exact_mut(4).enumerate()
                        {
                            let index = xs.next(sw) as usize * 4;
                            let color = &pixels[index..index + 4];
                            let x = x0 + i as i32;
                            let cov = super::rect_fill::pixel_axis_coverage(area.x, right, x);
                            let alpha = (Fixed::from_int(i32::from(color[3])) * cov).to_int() as u8;
                            over(pixel, color, alpha, mode);
                        }
                    }
                    if ix1 < x1 {
                        let right_begin = cur_interior + interior_bytes;
                        let mut xs = SampleAxis::new(ix1, area.x, area.w, sw);
                        for (i, pixel) in target[right_begin..end].chunks_exact_mut(4).enumerate() {
                            let index = xs.next(sw) as usize * 4;
                            let color = &pixels[index..index + 4];
                            let x = ix1 + i as i32;
                            let cov = super::rect_fill::pixel_axis_coverage(area.x, right, x);
                            let alpha = (Fixed::from_int(i32::from(color[3])) * cov).to_int() as u8;
                            over(pixel, color, alpha, mode);
                        }
                    }
                    continue;
                }
                _ => {
                    let row_opaque = pixels.chunks_exact(4).all(|p| p[3] == 255);
                    previous_row = Some((row, cur_interior, row_opaque));
                }
            }
        }

        let mut xs = first_x;
        if batch_pixels {
            let target_row = &mut target[begin..end];
            let mut x = x0;
            while x < x1 {
                let interior = x >= left_full && x < right_full;
                let limit = if interior {
                    (x1.min(right_full) - x) as u32
                } else {
                    1
                };
                let (sample, count) = xs.next_run(sw, limit);
                let index = sample as usize * 4;
                let color = Color::rgba(
                    pixels[index],
                    pixels[index + 1],
                    pixels[index + 2],
                    pixels[index + 3],
                );
                let mut alpha = ((u16::from(color.a) * u16::from(opacity) + 127) / 255) as u8;
                let coverage = if interior {
                    coverage_y
                } else {
                    super::rect_fill::pixel_axis_coverage(area.x, right, x) * coverage_y
                };
                if coverage != Fixed::ONE {
                    alpha = (Fixed::from_int(i32::from(alpha)) * coverage).to_int() as u8;
                }
                let offset = (x - x0) as usize * 4;
                ColorFormat::RGBA8888.blend_solid_span(
                    &mut target_row[offset..offset + count as usize * 4],
                    &color,
                    alpha,
                    mode,
                );
                x += count as i32;
            }
            continue;
        }
        if coverage_y == Fixed::ONE && ix0 < ix1 {
            let left_bytes = (ix0 - x0) as usize * 4;
            let mid_bytes = (ix1 - ix0) as usize * 4;
            let row_slice = &mut target[begin..end];
            let (left_sl, rest) = row_slice.split_at_mut(left_bytes);
            let (mid_sl, right_sl) = rest.split_at_mut(mid_bytes);
            blend_fractional_edge_run(
                left_sl, pixels, &mut xs, sw, x0, area.x, right, opacity, mode,
            );
            for pixel in mid_sl.chunks_exact_mut(4) {
                let index = xs.next(sw) as usize * 4;
                let color = &pixels[index..index + 4];
                let src_a = color[3];
                if src_a == 0 {
                    continue;
                }
                let alpha = if src_a == 255 {
                    opacity
                } else if opacity == 255 {
                    src_a
                } else {
                    ((u16::from(src_a) * u16::from(opacity) + 127) / 255) as u8
                };
                over(pixel, color, alpha, mode);
            }
            blend_fractional_edge_run(
                right_sl, pixels, &mut xs, sw, ix1, area.x, right, opacity, mode,
            );
        } else {
            for (i, pixel) in target[begin..end].chunks_exact_mut(4).enumerate() {
                let index = xs.next(sw) as usize * 4;
                let color = &pixels[index..index + 4];
                if color[3] == 0 {
                    continue;
                }
                let mut alpha = if color[3] == 255 {
                    opacity
                } else {
                    ((u16::from(color[3]) * u16::from(opacity) + 127) / 255) as u8
                };
                let x = x0 + i as i32;
                if coverage_y != Fixed::ONE || x < left_full || x >= right_full {
                    let coverage =
                        super::rect_fill::pixel_axis_coverage(area.x, right, x) * coverage_y;
                    alpha = (Fixed::from_int(i32::from(alpha)) * coverage).to_int() as u8;
                }
                over(pixel, color, alpha, mode);
            }
        }
    }
    true
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sw/blit_rgba.rs"]
mod tests;
