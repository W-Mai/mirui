use crate::render::command::{CompositeMode, DrawCommand};
use crate::render::sw::blur::{alpha_for_radius, iir_blur_inplace};
use crate::render::texture::{ColorFormat, Texture};
use crate::types::{Fixed, Point, Rect, Transform};

/// Downsample an `RGBA8888` pixel buffer `2×2` in place into its leading
/// `half_w × half_h` tightly-packed bytes (zero heap allocations).
///
/// Every output pixel `(dx, dy)` writes to `dy * half_w * 4 + dx * 4`, which
/// is strictly `<=` the source offset `(2 * dy) * src_stride + (2 * dx) * 4`
/// for all `(dx, dy) != (0, 0)` (and reads before writing at `(0, 0)`), so a
/// single ascending pass never clobbers unread source pixels.
fn downsample_2x2_rgba8888_inplace(
    buf: &mut [u8],
    src_w: usize,
    src_h: usize,
    src_stride: usize,
) -> (usize, usize) {
    let half_w = src_w.div_ceil(2);
    let half_h = src_h.div_ceil(2);
    let full_pairs_x = src_w / 2;
    let dst_stride = half_w * 4;
    for dy in 0..half_h {
        let sy0 = dy * 2;
        let sy1 = (sy0 + 1).min(src_h - 1);
        let r0 = sy0 * src_stride;
        let r1 = sy1 * src_stride;
        let drow = dy * dst_stride;
        for dx in 0..full_pairs_x {
            let s0 = r0 + dx * 8;
            let s1 = r1 + dx * 8;
            let p0 = u32::from_ne_bytes([buf[s0], buf[s0 + 1], buf[s0 + 2], buf[s0 + 3]]);
            let p1 = u32::from_ne_bytes([buf[s0 + 4], buf[s0 + 5], buf[s0 + 6], buf[s0 + 7]]);
            let p2 = u32::from_ne_bytes([buf[s1], buf[s1 + 1], buf[s1 + 2], buf[s1 + 3]]);
            let p3 = u32::from_ne_bytes([buf[s1 + 4], buf[s1 + 5], buf[s1 + 6], buf[s1 + 7]]);
            let rb = (((p0 & 0x00ff_00ff)
                + (p1 & 0x00ff_00ff)
                + (p2 & 0x00ff_00ff)
                + (p3 & 0x00ff_00ff)
                + 0x0002_0002)
                >> 2)
                & 0x00ff_00ff;
            let ga = ((((p0 >> 8) & 0x00ff_00ff)
                + ((p1 >> 8) & 0x00ff_00ff)
                + ((p2 >> 8) & 0x00ff_00ff)
                + ((p3 >> 8) & 0x00ff_00ff)
                + 0x0002_0002)
                >> 2)
                & 0x00ff_00ff;
            let d = drow + dx * 4;
            buf[d..d + 4].copy_from_slice(&(rb | (ga << 8)).to_ne_bytes());
        }
        if full_pairs_x < half_w {
            let sx = src_w - 1;
            let s0 = r0 + sx * 4;
            let s1 = r1 + sx * 4;
            let p0 = u32::from_ne_bytes([buf[s0], buf[s0 + 1], buf[s0 + 2], buf[s0 + 3]]);
            let p2 = u32::from_ne_bytes([buf[s1], buf[s1 + 1], buf[s1 + 2], buf[s1 + 3]]);
            let rb = (((p0 & 0x00ff_00ff) + (p2 & 0x00ff_00ff) + 0x0001_0001) >> 1) & 0x00ff_00ff;
            let ga = ((((p0 >> 8) & 0x00ff_00ff) + ((p2 >> 8) & 0x00ff_00ff) + 0x0001_0001) >> 1)
                & 0x00ff_00ff;
            let d = drow + full_pairs_x * 4;
            buf[d..d + 4].copy_from_slice(&(rb | (ga << 8)).to_ne_bytes());
        }
    }
    (half_w, half_h)
}

#[crate::component]
#[mirui::native(component)]
#[derive(Clone, Copy)]
pub struct BackgroundBlur {
    pub radius: Fixed,
    pub spread: Fixed,
}

#[mirui::native]
impl BackgroundBlur {
    pub fn new(radius: impl Into<Fixed>) -> Self {
        Self {
            radius: radius.into(),
            spread: Fixed::ZERO,
        }
    }

    pub fn with_spread(mut self, spread: impl Into<Fixed>) -> Self {
        self.spread = spread.into();
        self
    }
}

#[crate::view(component = BackgroundBlur, name = "BackgroundBlur", priority = 45)]
fn background_blur_render(bg: component!(), paint: paint!()) {
    if bg.radius <= Fixed::ZERO {
        return;
    }

    let base_rect = paint.transform().apply_rect_bbox(paint.rect());
    let alpha = alpha_for_radius(bg.radius);

    let radius = bg.radius.clamp(Fixed::ZERO, Fixed::from_int(256));
    let spread = bg.spread.clamp(Fixed::ZERO, Fixed::from_int(256));
    let output_rect = if spread > Fixed::ZERO {
        base_rect.inflate(spread)
    } else {
        base_rect
    };
    let sample_rect = output_rect.inflate(radius);

    let mut tmp = match paint.sample_target_region(sample_rect) {
        Some(texture) => texture,
        None => return,
    };
    let format = tmp.format;
    let bpp = format.bytes_per_pixel();
    let (crop_x, crop_y, crop_w, crop_h) = {
        match tmp.pixels_mut() {
            Ok(mut pixels) => {
                let src_w = usize::from(pixels.width());
                let src_h = usize::from(pixels.height());
                if src_w == 0
                    || src_h == 0
                    || sample_rect.w <= Fixed::ZERO
                    || sample_rect.h <= Fixed::ZERO
                {
                    return;
                }
                // On HiDPI targets (`scale >= 1.75×`) with `radius >= 4`, blur at
                // half physical resolution (`2×2` box downsample in-place, zero
                // heap allocations) with half the radius — matching physical blur
                // width at 4× fewer IIR pixels and letting the SW 2× blit fast path
                // reconstruct the smooth backdrop.
                let use_half_res = format == ColorFormat::RGBA8888
                    && radius >= Fixed::from_int(4)
                    && src_w >= 64
                    && src_h >= 32
                    && Fixed::from_int(src_w as i32) >= sample_rect.w * Fixed::from_ratio(7, 4)
                    && Fixed::from_int(src_h as i32) >= sample_rect.h * Fixed::from_ratio(7, 4);
                let (work_w, work_h, work_stride) = if use_half_res {
                    let src_stride = pixels.stride();
                    let buf = pixels.bytes_mut();
                    let (half_w, half_h) =
                        downsample_2x2_rgba8888_inplace(buf, src_w, src_h, src_stride);
                    let half_bytes = half_w * half_h * bpp;
                    let half_alpha = alpha_for_radius(radius / Fixed::from_int(2));
                    let half_r = Rect::new(
                        Fixed::ZERO,
                        Fixed::ZERO,
                        Fixed::from_int(half_w as i32),
                        Fixed::from_int(half_h as i32),
                    );
                    if let Ok(mut half_tex) =
                        Texture::new(&mut buf[..half_bytes], half_w as u16, half_h as u16, format)
                        && let Ok(mut half_pixels) = half_tex.pixels_mut()
                    {
                        iir_blur_inplace(&mut half_pixels, half_alpha, half_r);
                    }
                    (half_w, half_h, half_w * bpp)
                } else {
                    let r = Rect::new(
                        Fixed::ZERO,
                        Fixed::ZERO,
                        Fixed::from_int(src_w as i32),
                        Fixed::from_int(src_h as i32),
                    );
                    iir_blur_inplace(&mut pixels, alpha, r);
                    (src_w, src_h, pixels.stride())
                };

                let map_px = |delta: Fixed, total: Fixed, px: usize| -> usize {
                    let scaled = (delta * Fixed::from_int(px as i32)) / total;
                    scaled.round().to_int().clamp(0, px as i32) as usize
                };
                let cx = map_px(output_rect.x - sample_rect.x, sample_rect.w, work_w)
                    .min(work_w.saturating_sub(1));
                let cy = map_px(output_rect.y - sample_rect.y, sample_rect.h, work_h)
                    .min(work_h.saturating_sub(1));
                let cw = map_px(output_rect.w, sample_rect.w, work_w).clamp(1, work_w - cx);
                let ch = map_px(output_rect.h, sample_rect.h, work_h).clamp(1, work_h - cy);

                // Compact the inner output_rect rows in-place to the start of `tmp` (zero heap allocs).
                if cx != 0 || cy != 0 || cw != work_w || ch != work_h {
                    let dst_stride = cw * bpp;
                    let buf = pixels.bytes_mut();
                    for y in 0..ch {
                        let src_start = (cy + y) * work_stride + cx * bpp;
                        let dst_start = y * dst_stride;
                        if src_start != dst_start {
                            buf.copy_within(src_start..src_start + dst_stride, dst_start);
                        }
                    }
                }
                (cx, cy, cw as u16, ch as u16)
            }
            Err(error) => {
                paint.fail(error);
                return;
            }
        }
    };

    let corner_radius = paint.style().border_radius;
    // output_rect already has the paint transform baked in; applying it again would double-translate.
    if crop_x != 0 || crop_y != 0 || crop_w != tmp.width || crop_h != tmp.height {
        let Ok(Some(pixels)) = tmp.pixels() else {
            return;
        };
        let byte_len = usize::from(crop_w) * usize::from(crop_h) * bpp;
        let Ok(mut cropped) =
            Texture::from_ref(&pixels.bytes()[..byte_len], crop_w, crop_h, format)
        else {
            return;
        };
        cropped.alpha_mode = tmp.alpha_mode;
        cropped.transient = true;
        paint.draw(&DrawCommand::Blit {
            pos: Point::new(output_rect.x, output_rect.y),
            size: Point::new(output_rect.w, output_rect.h),
            transform: Transform::IDENTITY,
            quad: None,
            texture: &cropped,
            src_rect: None,
            opa: 255,
            radius: corner_radius,
            composite: CompositeMode::SourceOver,
        });
    } else {
        paint.draw(&DrawCommand::Blit {
            pos: Point::new(output_rect.x, output_rect.y),
            size: Point::new(output_rect.w, output_rect.h),
            transform: Transform::IDENTITY,
            quad: None,
            texture: &tmp,
            src_rect: None,
            opa: 255,
            radius: corner_radius,
            composite: CompositeMode::SourceOver,
        });
    }
    paint.recycle_sampled_target(tmp);
}

pub(crate) use background_blur_render::declaration as view_declaration;
pub use background_blur_render::view;

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/background_blur.rs"]
mod tests;
