//! Platform-independent software-framebuffer presentation helpers for
//! `mirui-mirvm-playground` (mode parsing, Q8.8 scale conversion, and dirty-rect
//! pixel unpacking from any `mirui::render::texture::ColorFormat` to RGBA8888).

use mirui::render::RenderError;
use mirui::render::texture::ColorFormat;
use mirui::types::{Fixed, PhysicalRect};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RenderBackendMode {
    #[default]
    WebCanvas,
    Software(ColorFormat),
}

impl RenderBackendMode {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "web" | "canvas" | "canvas2d" => Some(Self::WebCanvas),
            "sw:rgba8888" | "rgba8888" => Some(Self::Software(ColorFormat::RGBA8888)),
            "sw:bgra8888" | "bgra8888" => Some(Self::Software(ColorFormat::BGRA8888)),
            "sw:rgb888" | "rgb888" => Some(Self::Software(ColorFormat::RGB888)),
            "sw:rgb565" | "rgb565" => Some(Self::Software(ColorFormat::RGB565)),
            "sw:rgb565_swapped" | "sw:rgb565be" | "rgb565_swapped" | "rgb565be" => {
                Some(Self::Software(ColorFormat::RGB565Swapped))
            }
            _ => None,
        }
    }

    pub(crate) fn color_format(self) -> ColorFormat {
        match self {
            Self::WebCanvas => ColorFormat::RGBA8888,
            Self::Software(fmt) => fmt,
        }
    }
}

/// Convert a wire Q8.8 scale (`256 = 1x`, `512 = 2x`, `0 = clear override`) into `Option<Fixed>`.
pub(crate) fn scale_from_q8(scale_q8: u16) -> Option<Fixed> {
    if scale_q8 == 0 {
        None
    } else {
        Some(Fixed::from_ratio(i32::from(scale_q8), 256))
    }
}

/// Clip `area` against `(fb_w, fb_h)` and unpack that dirty region from `src` (`fmt`)
/// into `rgba_scratch` (growing only as needed). Returns `Ok(None)` when the clipped
/// region is empty, or `Ok(Some((clipped, byte_len)))`.
pub(crate) fn unpack_fb_region_to_rgba(
    src: &[u8],
    fb_w: u16,
    fb_h: u16,
    fmt: ColorFormat,
    area: PhysicalRect,
    rgba_scratch: &mut Vec<u8>,
) -> Result<Option<(PhysicalRect, usize)>, RenderError> {
    if fb_w == 0 || fb_h == 0 || area.is_empty() {
        return Ok(None);
    }
    let bpp = fmt.bytes_per_pixel();
    let expected_src = usize::from(fb_w)
        .checked_mul(usize::from(fb_h))
        .and_then(|px| px.checked_mul(bpp))
        .ok_or(RenderError::InvalidGeometry)?;
    if src.len() < expected_src {
        return Err(RenderError::InvalidGeometry);
    }
    let Some(bounds) = PhysicalRect::new(0, 0, fb_w, fb_h) else {
        return Ok(None);
    };
    let Some(clipped) = area.intersection(bounds) else {
        return Ok(None);
    };
    let ax = usize::from(clipped.x());
    let ay = usize::from(clipped.y());
    let aw = usize::from(clipped.width());
    let ah = usize::from(clipped.height());
    let needed = aw
        .checked_mul(ah)
        .and_then(|px| px.checked_mul(4))
        .ok_or(RenderError::InvalidGeometry)?;
    if rgba_scratch.len() < needed {
        rgba_scratch.resize(needed, 0);
    }

    let src_stride = usize::from(fb_w) * bpp;
    let dst = &mut rgba_scratch[..needed];

    match fmt {
        ColorFormat::RGBA8888 => {
            let row_bytes = aw * 4;
            for row in 0..ah {
                let s0 = (ay + row) * src_stride + ax * 4;
                let d0 = row * row_bytes;
                dst[d0..d0 + row_bytes].copy_from_slice(&src[s0..s0 + row_bytes]);
            }
        }
        ColorFormat::BGRA8888 => {
            for row in 0..ah {
                let s_row = (ay + row) * src_stride + ax * 4;
                let d_row = row * aw * 4;
                for col in 0..aw {
                    let s = s_row + col * 4;
                    let d = d_row + col * 4;
                    dst[d] = src[s + 2];
                    dst[d + 1] = src[s + 1];
                    dst[d + 2] = src[s];
                    dst[d + 3] = src[s + 3];
                }
            }
        }
        ColorFormat::RGB888 => {
            for row in 0..ah {
                let s_row = (ay + row) * src_stride + ax * 3;
                let d_row = row * aw * 4;
                for col in 0..aw {
                    let s = s_row + col * 3;
                    let d = d_row + col * 4;
                    dst[d] = src[s];
                    dst[d + 1] = src[s + 1];
                    dst[d + 2] = src[s + 2];
                    dst[d + 3] = 255;
                }
            }
        }
        ColorFormat::RGB565 => {
            for row in 0..ah {
                let s_row = (ay + row) * src_stride + ax * 2;
                let d_row = row * aw * 4;
                for col in 0..aw {
                    let s = s_row + col * 2;
                    let px = u16::from_le_bytes([src[s], src[s + 1]]);
                    let r5 = ((px >> 11) & 0x1F) as u8;
                    let g6 = ((px >> 5) & 0x3F) as u8;
                    let b5 = (px & 0x1F) as u8;
                    let d = d_row + col * 4;
                    dst[d] = (r5 << 3) | (r5 >> 2);
                    dst[d + 1] = (g6 << 2) | (g6 >> 4);
                    dst[d + 2] = (b5 << 3) | (b5 >> 2);
                    dst[d + 3] = 255;
                }
            }
        }
        ColorFormat::RGB565Swapped => {
            for row in 0..ah {
                let s_row = (ay + row) * src_stride + ax * 2;
                let d_row = row * aw * 4;
                for col in 0..aw {
                    let s = s_row + col * 2;
                    let px = u16::from_be_bytes([src[s], src[s + 1]]);
                    let r5 = ((px >> 11) & 0x1F) as u8;
                    let g6 = ((px >> 5) & 0x3F) as u8;
                    let b5 = (px & 0x1F) as u8;
                    let d = d_row + col * 4;
                    dst[d] = (r5 << 3) | (r5 >> 2);
                    dst[d + 1] = (g6 << 2) | (g6 >> 4);
                    dst[d + 2] = (b5 << 3) | (b5 >> 2);
                    dst[d + 3] = 255;
                }
            }
        }
    }

    Ok(Some((clipped, needed)))
}

#[cfg(test)]
#[path = "../tests/unit/sw_present.rs"]
mod tests;
