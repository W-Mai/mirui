use super::SwRenderer;
use crate::render::texture::{AlphaMode, ColorFormat, pixels};
use crate::types::{Color, Fixed, Fixed64, Point, Rect};

impl SwRenderer<'_> {
    pub(super) fn aligned_line_rect(&self, p1: Point, p2: Point, width: Fixed) -> Option<Rect> {
        if width <= Fixed::ZERO || p1 == p2 || self.scratch.has_clip_mask() {
            return None;
        }
        let half = Fixed64::from_fixed(width / 2);
        let (x, y, w, h) = if p1.x == p2.x {
            (
                Fixed64::from_fixed(p1.x) - half,
                Fixed64::from_fixed(p1.y.min(p2.y)),
                Fixed64::from_fixed(width),
                Fixed64::from_fixed(p1.y.max(p2.y)) - Fixed64::from_fixed(p1.y.min(p2.y)),
            )
        } else if p1.y == p2.y {
            (
                Fixed64::from_fixed(p1.x.min(p2.x)),
                Fixed64::from_fixed(p1.y) - half,
                Fixed64::from_fixed(p1.x.max(p2.x)) - Fixed64::from_fixed(p1.x.min(p2.x)),
                Fixed64::from_fixed(width),
            )
        } else {
            return None;
        };
        let fixed = |value: Fixed64| {
            (value >= Fixed64::from_fixed(Fixed::MIN) && value <= Fixed64::from_fixed(Fixed::MAX))
                .then(|| value.to_fixed())
        };
        let (Some(x), Some(y), Some(w), Some(h)) = (fixed(x), fixed(y), fixed(w), fixed(h)) else {
            return None;
        };
        let area = Rect::new(x, y, w, h);
        if !self.viewport.rect_to_physical(area).is_aligned() {
            return None;
        }
        Some(area)
    }

    pub(super) fn try_aligned_line(
        &mut self,
        p1: Point,
        p2: Point,
        clip: &Rect,
        width: Fixed,
        color: &Color,
        opacity: u8,
    ) -> bool {
        let Some(area) = self.aligned_line_rect(p1, p2, width) else {
            return false;
        };
        let alpha = super::solid_alpha(opacity, color.a).map01(255).to_int() as u8;
        self.fill_rect_inner(&area, clip, &Color { a: 255, ..*color }, Fixed::ZERO, alpha);
        true
    }

    /// Direct stack-only convex-quad scanline rasterizer for straight butt-capped
    /// lines when `path_aa == false` (e.g. `SwQuality::CRISP` / `FAST`) and no
    /// clip mask is active. Bypasses `offset_polygon_into` + AET sorting completely.
    pub(super) fn try_crisp_line(
        &mut self,
        p1: Point,
        p2: Point,
        clip: &Rect,
        width: Fixed,
        color: &Color,
        opacity: u8,
    ) -> bool {
        let quality = self.rasterizer.quality();
        if quality.path_aa || self.scratch.has_clip_mask() {
            return false;
        }
        let alpha = super::solid_alpha(opacity, color.a).map01(255).to_int() as u8;
        if alpha == 0 {
            return true;
        }
        let a = self.local_point(self.viewport.point_to_physical(p1));
        let b = self.local_point(self.viewport.point_to_physical(p2));
        let phys_w = i64::from((width * self.viewport.scale()).to_bits());
        if phys_w <= 0 {
            return true;
        }
        let dx = i64::from(b.x.to_bits()) - i64::from(a.x.to_bits());
        let dy = i64::from(b.y.to_bits()) - i64::from(a.y.to_bits());
        let len_sq = dx * dx + dy * dy;
        if len_sq == 0 {
            return true;
        }
        let len = (len_sq as u64).isqrt() as i64;
        if len == 0 {
            return true;
        }
        // Round normal offset to nearest Q8 half-width.
        let denom = len * 2;
        let nx = (-dy * phys_w) / denom;
        let ny = (dx * phys_w) / denom;
        let ax = i64::from(a.x.to_bits());
        let ay = i64::from(a.y.to_bits());
        let bx = i64::from(b.x.to_bits());
        let by = i64::from(b.y.to_bits());
        let vx = [ax + nx, bx + nx, bx - nx, ax - nx];
        let vy = [ay + ny, by + ny, by - ny, ay - ny];

        let phys_clip = self.physical_draw_clip(*clip);
        let (cx0, cy0, cx1, cy1) = phys_clip.pixel_bounds();
        let target_w = i32::from(self.target.width);
        let target_h = i32::from(self.target.height);
        let clip_x0 = cx0.max(0);
        let clip_y0 = cy0.max(0);
        let clip_x1 = cx1.min(target_w);
        let clip_y1 = cy1.min(target_h);
        if clip_x0 >= clip_x1 || clip_y0 >= clip_y1 {
            return true;
        }

        let min_y_q8 = vy[0].min(vy[1]).min(vy[2]).min(vy[3]);
        let max_y_q8 = vy[0].max(vy[1]).max(vy[2]).max(vy[3]);
        let y0 = ((min_y_q8 >> 8) as i32).max(clip_y0);
        let y1 = (((max_y_q8 + 255) >> 8) as i32).min(clip_y1);
        if y0 >= y1 {
            return true;
        }

        let Some(mut target) =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return true;
        };
        let format = target.format();
        let alpha_mode = target.alpha_mode();
        if !format.can_batch_solid(alpha_mode) {
            return false;
        }
        let stride = target.stride();
        let bpp = format.bytes_per_pixel();
        let is_565 = matches!(format, ColorFormat::RGB565 | ColorFormat::RGB565Swapped);
        let swapped = format == ColorFormat::RGB565Swapped;
        let fast_565 = quality.fast_blend_565 && is_565 && alpha_mode == AlphaMode::Opaque;
        let packed_565 = if is_565 {
            pixels::pack_565(color, swapped)
        } else {
            [0, 0]
        };
        let buf = target.bytes_mut();

        for py in y0..y1 {
            let yc = (i64::from(py) << 8) + 128;
            let mut x_min = i64::MAX;
            let mut x_max = i64::MIN;
            for i in 0..4 {
                let j = (i + 1) & 3;
                let y_a = vy[i];
                let y_b = vy[j];
                if (y_a <= yc && yc < y_b) || (y_b <= yc && yc < y_a) {
                    let x_cross = vx[i] + ((yc - y_a) * (vx[j] - vx[i])) / (y_b - y_a);
                    if x_cross < x_min {
                        x_min = x_cross;
                    }
                    if x_cross > x_max {
                        x_max = x_cross;
                    }
                }
            }
            if x_min >= x_max {
                continue;
            }
            let sx0 = (((x_min + 127) >> 8) as i32).max(clip_x0);
            let sx1 = (((x_max + 127) >> 8) as i32).min(clip_x1);
            if sx0 >= sx1 {
                continue;
            }
            let row_base = py as usize * stride;
            let span = &mut buf[row_base + sx0 as usize * bpp..row_base + sx1 as usize * bpp];
            if is_565 && alpha == 255 {
                pixels::fill_565_opaque_span(span, packed_565);
            } else if fast_565 {
                pixels::blend_565_span_fast(span, color, alpha, swapped);
            } else {
                format.blend_solid_span(span, color, alpha, alpha_mode);
            }
        }
        true
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sw/line.rs"]
mod tests;
