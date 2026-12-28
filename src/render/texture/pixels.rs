use super::{AlphaMode, ColorFormat, blend_straight_source_over};
use crate::types::Color;

#[inline(always)]
fn blend_opaque(source: &Color, destination: &Color, alpha: u8) -> Color {
    let (r, b) = crate::render::math::blend_opaque_rb_swar(
        source.r,
        source.b,
        destination.r,
        destination.b,
        alpha,
    );
    let g = crate::render::math::blend_channel_fast(source.g, destination.g, alpha);
    Color::rgb(r, g, b)
}

#[inline(always)]
pub(super) fn pixel_offset(
    width: u16,
    height: u16,
    stride: usize,
    format: ColorFormat,
    x: i32,
    y: i32,
) -> Option<usize> {
    crate::render::math::pixel_byte_offset(width, height, stride, format.bytes_per_pixel(), x, y)
}

impl ColorFormat {
    /// Whether arbitrary-alpha fixed-source rows use the batch span kernel.
    pub(crate) fn can_batch_solid(self, mode: AlphaMode) -> bool {
        mode == AlphaMode::Opaque
            && matches!(
                self,
                Self::RGBA8888 | Self::BGRA8888 | Self::RGB888 | Self::RGB565 | Self::RGB565Swapped
            )
    }

    /// Blend complete pixels with a fixed source and effective alpha.
    pub(crate) fn blend_solid_span(
        self,
        bytes: &mut [u8],
        color: &Color,
        alpha: u8,
        mode: AlphaMode,
    ) {
        if alpha == 0 {
            return;
        }
        if self.can_batch_solid(mode) || alpha == 255 {
            match self {
                Self::RGBA8888 => {
                    blend_constant_bytes::<4>(bytes, [color.r, color.g, color.b], alpha);
                    return;
                }
                Self::BGRA8888 => {
                    blend_constant_bytes::<4>(bytes, [color.b, color.g, color.r], alpha);
                    return;
                }
                Self::RGB888 => {
                    blend_constant_bytes::<3>(bytes, [color.r, color.g, color.b], alpha);
                    return;
                }
                Self::RGB565 => {
                    blend_constant_565::<false>(bytes, color, alpha);
                    return;
                }
                Self::RGB565Swapped => {
                    blend_constant_565::<true>(bytes, color, alpha);
                    return;
                }
            }
        }
        let size = self.bytes_per_pixel();
        for pixel in bytes.chunks_exact_mut(size) {
            self.blend_pixel(pixel, 0, color, alpha, mode);
        }
    }

    #[inline]
    pub(crate) fn blend_pixel(
        self,
        bytes: &mut [u8],
        offset: usize,
        color: &Color,
        alpha: u8,
        alpha_mode: AlphaMode,
    ) {
        if alpha == 0 {
            return;
        }
        if alpha == 255 {
            self.write_pixel(bytes, offset, &Color { a: 255, ..*color });
            return;
        }
        let previous = self.read_pixel(bytes, offset);
        let result = match alpha_mode {
            AlphaMode::Opaque => blend_opaque(color, &previous, alpha),
            AlphaMode::Blend => blend_straight_source_over(color, &previous, alpha),
        };
        self.write_pixel(bytes, offset, &result);
    }

    #[inline(always)]
    pub(super) fn read_pixel(self, bytes: &[u8], offset: usize) -> Color {
        match self {
            Self::RGBA8888 => Color::rgba(
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ),
            Self::BGRA8888 => Color::rgba(
                bytes[offset + 2],
                bytes[offset + 1],
                bytes[offset],
                bytes[offset + 3],
            ),
            Self::RGB888 => Color::rgb(bytes[offset], bytes[offset + 1], bytes[offset + 2]),
            Self::RGB565 | Self::RGB565Swapped => {
                let pair = [bytes[offset], bytes[offset + 1]];
                let pixel = if self == Self::RGB565 {
                    u16::from_le_bytes(pair)
                } else {
                    u16::from_be_bytes(pair)
                };
                let (r, g, b) = crate::render::math::rgb565_unpack(pixel);
                Color::rgb(r, g, b)
            }
        }
    }

    #[inline(always)]
    pub(super) fn write_pixel(self, bytes: &mut [u8], offset: usize, color: &Color) {
        match self {
            Self::RGB565 | Self::RGB565Swapped => {
                let px = crate::render::math::rgb565_pack(color.r, color.g, color.b);
                let packed = if self == Self::RGB565 {
                    px.to_le_bytes()
                } else {
                    px.to_be_bytes()
                };
                bytes[offset..offset + 2].copy_from_slice(&packed);
            }
            Self::RGB888 => {
                bytes[offset..offset + 3].copy_from_slice(&[color.r, color.g, color.b]);
            }
            Self::RGBA8888 => {
                bytes[offset..offset + 4].copy_from_slice(&[color.r, color.g, color.b, color.a]);
            }
            Self::BGRA8888 => {
                bytes[offset..offset + 4].copy_from_slice(&[color.b, color.g, color.r, color.a]);
            }
        }
    }

    pub(super) fn copy_row_from(self, destination: &mut [u8], source: Self, samples: &[u8]) {
        match (source, self) {
            (a, b) if a == b => destination.copy_from_slice(samples),
            (Self::RGBA8888, Self::RGB565) => copy_opaque_to_565::<false>(samples, destination),
            (Self::RGBA8888, Self::RGB565Swapped) => {
                copy_opaque_to_565::<true>(samples, destination);
            }
            _ => {
                let src_bpp = source.bytes_per_pixel();
                let dst_bpp = self.bytes_per_pixel();
                for (src_px, dst_px) in samples
                    .chunks_exact(src_bpp)
                    .zip(destination.chunks_exact_mut(dst_bpp))
                {
                    let color = source.read_pixel(src_px, 0);
                    self.write_pixel(dst_px, 0, &color);
                }
            }
        }
    }
}

fn copy_opaque_to_565<const SWAPPED: bool>(source: &[u8], destination: &mut [u8]) {
    let format = if SWAPPED {
        ColorFormat::RGB565Swapped
    } else {
        ColorFormat::RGB565
    };
    for (rgba, out) in source.chunks_exact(4).zip(destination.chunks_exact_mut(2)) {
        out.copy_from_slice(
            &(format.pack(&Color::rgb(rgba[0], rgba[1], rgba[2])) as u16).to_le_bytes(),
        );
    }
}

#[inline]
pub(crate) fn pack_565(color: &Color, swapped: bool) -> [u8; 2] {
    let px = crate::render::math::rgb565_pack(color.r, color.g, color.b);
    if swapped {
        px.to_be_bytes()
    } else {
        px.to_le_bytes()
    }
}

#[inline]
pub(crate) fn fill_565_opaque_span(bytes: &mut [u8], pair: [u8; 2]) {
    let quad = [pair[0], pair[1], pair[0], pair[1]];
    let mut chunks = bytes.chunks_exact_mut(4);
    for chunk in &mut chunks {
        chunk.copy_from_slice(&quad);
    }
    let rem = chunks.into_remainder();
    if rem.len() >= 2 {
        rem[..2].copy_from_slice(&pair);
    }
}

/// Rounding bias (`+16` per packed channel in `0x07E0_F81F` layout) for 5-bit SWAR RGB565 blending.
pub(crate) const ROUND_565: u32 = 0x0200_8010;

/// Exact 5-bit alpha weights `(n * 17 + 4) >> 3` for 4-bit glyph coverage nibbles `0..=15`.
pub(crate) const COV4_A5: [u32; 16] = [0, 2, 4, 6, 9, 11, 13, 15, 17, 19, 21, 23, 26, 28, 30, 32];

/// 5-bit SWAR RGB565 blend on native-order `u16` pixels with pre-quantized `a5` (`0..=32`).
#[inline(always)]
pub(crate) fn blend_565_u16_fast_a5(dst_le: u16, src_le: u16, a5: u32) -> u16 {
    let inv = 32 - a5;
    let d = u32::from(dst_le);
    let s = u32::from(src_le);
    let dp = (d | (d << 16)) & 0x07E0_F81F;
    let sp = (s | (s << 16)) & 0x07E0_F81F;
    let out = ((sp * a5 + dp * inv + ROUND_565) >> 5) & 0x07E0_F81F;
    (out | (out >> 16)) as u16
}

#[inline(always)]
pub(crate) fn blend_565_pixel_fast_a5(pixel: &mut [u8], src_le: u16, a5: u32, swapped: bool) {
    if a5 == 0 {
        return;
    }
    let out = if a5 >= 32 {
        src_le
    } else {
        let raw = if swapped {
            u16::from_be_bytes([pixel[0], pixel[1]])
        } else {
            u16::from_le_bytes([pixel[0], pixel[1]])
        };
        blend_565_u16_fast_a5(raw, src_le, a5)
    };
    let packed = if swapped {
        out.to_be_bytes()
    } else {
        out.to_le_bytes()
    };
    pixel[0] = packed[0];
    pixel[1] = packed[1];
}

#[inline(always)]
pub(crate) fn blend_565_pixel_fast_packed(pixel: &mut [u8], src_le: u16, alpha: u8, swapped: bool) {
    let a5 = (u32::from(alpha) + 4) >> 3;
    blend_565_pixel_fast_a5(pixel, src_le, a5, swapped);
}

#[inline(always)]
pub(crate) fn blend_565_pixel_fast(pixel: &mut [u8], color: &Color, alpha: u8, swapped: bool) {
    let src_le = crate::render::math::rgb565_pack(color.r, color.g, color.b);
    blend_565_pixel_fast_packed(pixel, src_le, alpha, swapped);
}

pub(crate) fn blend_565_span_fast(bytes: &mut [u8], color: &Color, alpha: u8, swapped: bool) {
    if alpha == 0 {
        return;
    }
    if alpha == 255 {
        fill_565_opaque_span(bytes, pack_565(color, swapped));
        return;
    }
    let a5 = (u32::from(alpha) + 4) >> 3;
    if a5 == 0 {
        return;
    }
    if a5 >= 32 {
        fill_565_opaque_span(bytes, pack_565(color, swapped));
        return;
    }
    let inv = 32 - a5;
    let s = u32::from(crate::render::math::rgb565_pack(color.r, color.g, color.b));
    let sp = (s | (s << 16)) & 0x07E0_F81F;
    let sp_a5_r = sp * a5 + ROUND_565;
    if swapped {
        for pixel in bytes.chunks_exact_mut(2) {
            let d = u32::from(u16::from_be_bytes([pixel[0], pixel[1]]));
            let dp = (d | (d << 16)) & 0x07E0_F81F;
            let out = ((sp_a5_r + dp * inv) >> 5) & 0x07E0_F81F;
            let packed = ((out | (out >> 16)) as u16).to_be_bytes();
            pixel[0] = packed[0];
            pixel[1] = packed[1];
        }
    } else {
        // Process 2 native little-endian RGB565 pixels per u32 word, caching the
        // last blended pixel pair (initialized to `(s, s) -> (s, s)`, a bit-exact
        // fixed point of the 5-bit SWAR formula) so uniform-background spans skip
        // redundant math and same-color spans skip PSRAM writes altogether.
        let s_pair = (s & 0xFFFF) | ((s & 0xFFFF) << 16);
        let mut prev_in = s_pair;
        let mut prev_out = s_pair;
        let mut chunks = bytes.chunks_exact_mut(4);
        for pair in &mut chunks {
            let w = u32::from_le_bytes([pair[0], pair[1], pair[2], pair[3]]);
            if w == prev_in {
                if prev_out != prev_in {
                    pair.copy_from_slice(&prev_out.to_le_bytes());
                }
                continue;
            }
            let d0 = w & 0xFFFF;
            let d1 = w >> 16;
            let dp0 = (d0 | (d0 << 16)) & 0x07E0_F81F;
            let dp1 = (d1 | (d1 << 16)) & 0x07E0_F81F;
            let o0 = ((sp_a5_r + dp0 * inv) >> 5) & 0x07E0_F81F;
            let o1 = ((sp_a5_r + dp1 * inv) >> 5) & 0x07E0_F81F;
            let p0 = (o0 | (o0 >> 16)) & 0xFFFF;
            let p1 = (o1 | (o1 >> 16)) & 0xFFFF;
            let out_w = p0 | (p1 << 16);
            prev_in = w;
            prev_out = out_w;
            pair.copy_from_slice(&out_w.to_le_bytes());
        }
        let rem = chunks.into_remainder();
        if rem.len() >= 2 {
            let d = u32::from(u16::from_le_bytes([rem[0], rem[1]]));
            let dp = (d | (d << 16)) & 0x07E0_F81F;
            let out = ((sp_a5_r + dp * inv) >> 5) & 0x07E0_F81F;
            let packed = ((out | (out >> 16)) as u16).to_le_bytes();
            rem[0] = packed[0];
            rem[1] = packed[1];
        }
    }
}

pub(crate) fn blend_565_pixel(pixel: &mut [u8], color: &Color, alpha: u8, swapped: bool) {
    let raw = if swapped {
        u16::from_be_bytes([pixel[0], pixel[1]])
    } else {
        u16::from_le_bytes([pixel[0], pixel[1]])
    };
    let (dst_r, dst_g, dst_b) = crate::render::math::rgb565_unpack(raw);
    let (r, b) = crate::render::math::blend_opaque_rb_swar(color.r, color.b, dst_r, dst_b, alpha);
    let g = crate::render::math::blend_channel_fast(color.g, dst_g, alpha);
    let out = crate::render::math::rgb565_pack(r, g, b);
    let packed = if swapped {
        out.to_be_bytes()
    } else {
        out.to_le_bytes()
    };
    pixel[0] = packed[0];
    pixel[1] = packed[1];
}

pub(crate) fn blend_565_span(bytes: &mut [u8], color: &Color, alpha: u8, swapped: bool) {
    if swapped {
        blend_constant_565::<true>(bytes, color, alpha);
    } else {
        blend_constant_565::<false>(bytes, color, alpha);
    }
}

fn blend_constant_565<const SWAPPED: bool>(bytes: &mut [u8], color: &Color, alpha: u8) {
    if alpha == 255 {
        fill_565_opaque_span(bytes, pack_565(color, SWAPPED));
        return;
    }
    let a = u32::from(alpha);
    let inv = 255 - a;
    let src_rb = (u32::from(color.r) | (u32::from(color.b) << 16)) * a + 0x007F_007F;
    let src_g = u32::from(color.g) * a + 127;
    for pixel in bytes.chunks_exact_mut(2) {
        let pair = [pixel[0], pixel[1]];
        let raw = if SWAPPED {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        };
        let (dst_r, dst_g, dst_b) = crate::render::math::rgb565_unpack(raw);
        let rb_sum = src_rb + (u32::from(dst_r) | (u32::from(dst_b) << 16)) * inv;
        let rb = (rb_sum + ((rb_sum >> 8) & 0x00FF_00FF)) >> 8;
        let g_sum = src_g + u32::from(dst_g) * inv;
        let g = (g_sum + (g_sum >> 8)) >> 8;
        let out = (((rb & 0xF8) << 8) | ((g & 0xFC) << 3) | ((rb >> 19) & 0x1F)) as u16;
        let packed = if SWAPPED {
            out.to_be_bytes()
        } else {
            out.to_le_bytes()
        };
        pixel.copy_from_slice(&packed);
    }
}

fn blend_constant_bytes<const BPP: usize>(bytes: &mut [u8], color: [u8; 3], alpha: u8) {
    if alpha == 255 {
        for pixel in bytes.chunks_exact_mut(BPP) {
            pixel[..3].copy_from_slice(&color);
            if BPP == 4 {
                pixel[3] = 255;
            }
        }
        return;
    }
    let alpha = u16::from(alpha);
    let inverse = 255 - alpha;
    let source = color.map(|channel| u16::from(channel) * alpha + 127);
    for pixel in bytes.chunks_exact_mut(BPP) {
        for channel in 0..3 {
            let sum = u16::from(pixel[channel]) * inverse + source[channel];
            pixel[channel] = ((sum + (sum >> 8)) >> 8) as u8;
        }
        if BPP == 4 {
            pixel[3] = 255;
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/render/texture/pixels.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../proofs/kani/render/texture/pixels.rs"]
mod kani_proofs;
