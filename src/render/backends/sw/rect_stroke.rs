use super::SwRenderer;
use super::rect_fill::{fill_axis_aligned, rect_pixel_coverage, rounded_rect_coverage};
use crate::types::{Color, Fixed, Rect};

impl SwRenderer<'_> {
    pub(super) fn stroke_rect_inner(
        &mut self,
        area: &Rect,
        clip: &Rect,
        width: Fixed,
        color: &Color,
        radius: Fixed,
        opa: u8,
    ) {
        let phys_area = self.viewport.rect_to_physical(*area);
        let phys_clip = self.physical_draw_clip(*clip);
        let width = width * self.viewport.scale();
        if width <= Fixed::ZERO || opa == 0 {
            return;
        }
        let radius = radius * self.viewport.scale();
        let area = &phys_area;
        let clip = &phys_clip;

        let screen = Rect::new(0, 0, self.target.width, self.target.height);
        let Some(draw_area) = area.intersect(clip) else {
            return;
        };
        let Some(draw_area) = draw_area.intersect(&screen) else {
            return;
        };

        let r = radius.min(area.w / 2).min(area.h / 2);
        let bw = width;
        let (px_x0, px_y0, px_x1, px_y1) = draw_area.pixel_bounds();
        let opa_norm = Fixed::from_int(opa as i32).map_range((0, 255), (Fixed::ZERO, Fixed::ONE));

        let inner_r = (r - bw).max(Fixed::ZERO);
        let inner_w = (area.w - bw * 2).max(Fixed::ZERO);
        let inner_h = (area.h - bw * 2).max(Fixed::ZERO);

        let clip_mask = self.scratch.clip_stack.last().map(|m| m.alpha.as_slice());
        let target_w = self.target.width as usize;

        let Some(mut target) = super::write_pixels(&mut self.target, &mut self.failure) else {
            return;
        };
        if r == Fixed::ZERO && clip_mask.is_none() && area.is_aligned() && bw.is_integer() {
            let base_opa = opa_norm.map01(255).to_int() as u8;
            let effective_opa = ((u16::from(color.a) * u16::from(base_opa)) / 255) as u8;
            let x0 = (area.x + bw).ceil().to_int().clamp(px_x0, px_x1);
            let y0 = (area.y + bw).ceil().to_int().clamp(px_y0, px_y1);
            let x1 = (area.x + bw + inner_w).ceil().to_int().clamp(px_x0, px_x1);
            let y1 = (area.y + bw + inner_h).ceil().to_int().clamp(px_y0, px_y1);
            if x0 >= x1 || y0 >= y1 {
                fill_axis_aligned(
                    &mut target,
                    px_x0,
                    px_y0,
                    px_x1,
                    px_y1,
                    color,
                    effective_opa,
                );
            } else {
                for (left, top, right, bottom) in [
                    (px_x0, px_y0, px_x1, y0),
                    (px_x0, y1, px_x1, px_y1),
                    (px_x0, y0, x0, y1),
                    (x1, y0, px_x1, y1),
                ] {
                    fill_axis_aligned(&mut target, left, top, right, bottom, color, effective_opa);
                }
            }
            return;
        }
        // Axis-aligned rounded border with integer width: bulk-fill the four
        // straight edge segments via `fill_axis_aligned` and evaluate the ring
        // SDF only inside the four `max(ceil(r), bw)` corner boxes.
        if r > Fixed::ZERO && clip_mask.is_none() && area.is_aligned() && bw.is_integer() {
            let ax0 = area.x.to_int();
            let ay0 = area.y.to_int();
            let ax1 = (area.x + area.w).to_int();
            let ay1 = (area.y + area.h).to_int();
            let bw_px = bw.to_int();
            let c_px = r.ceil().to_int().max(bw_px);
            if ax1 - ax0 > 2 * c_px && ay1 - ay0 > 2 * c_px {
                let base_opa = opa_norm.map01(255).to_int() as u8;
                let effective_opa = ((u16::from(color.a) * u16::from(base_opa)) / 255) as u8;
                let cx0 = ax0 + c_px;
                let cx1 = ax1 - c_px;
                let cy0 = ay0 + c_px;
                let cy1 = ay1 - c_px;
                for (left, top, right, bottom) in [
                    (cx0, ay0, cx1, ay0 + bw_px),
                    (cx0, ay1 - bw_px, cx1, ay1),
                    (ax0, cy0, ax0 + bw_px, cy1),
                    (ax1 - bw_px, cy0, ax1, cy1),
                ] {
                    fill_axis_aligned(
                        &mut target,
                        left.max(px_x0),
                        top.max(px_y0),
                        right.min(px_x1),
                        bottom.min(px_y1),
                        color,
                        effective_opa,
                    );
                }
                let inner = Rect::new(area.x + bw, area.y + bw, inner_w, inner_h);
                for (qx0, qy0, qx1, qy1) in [
                    (ax0, ay0, cx0, cy0),
                    (cx1, ay0, ax1, cy0),
                    (ax0, cy1, cx0, ay1),
                    (cx1, cy1, ax1, ay1),
                ] {
                    let bx0 = qx0.max(px_x0);
                    let by0 = qy0.max(px_y0);
                    let bx1 = qx1.min(px_x1);
                    let by1 = qy1.min(px_y1);
                    for py in by0..by1 {
                        let rel_y = Fixed::from_int(py) - area.y;
                        let inner_rel_y = rel_y - bw;
                        for px in bx0..bx1 {
                            let rel_x = Fixed::from_int(px) - area.x;
                            let outer_cov = rounded_rect_coverage(rel_x, rel_y, area.w, area.h, r);
                            if outer_cov == Fixed::ZERO {
                                continue;
                            }
                            let inner_cov = rect_pixel_coverage(inner, px, py)
                                * rounded_rect_coverage(
                                    rel_x - bw,
                                    inner_rel_y,
                                    inner_w,
                                    inner_h,
                                    inner_r,
                                );
                            let border_cov = (outer_cov - inner_cov).max(Fixed::ZERO);
                            let final_opa = (border_cov * opa_norm).map01(255).to_int() as u8;
                            if final_opa > 0 {
                                target.blend_pixel(
                                    Fixed::from_int(px),
                                    Fixed::from_int(py),
                                    color,
                                    final_opa,
                                );
                            }
                        }
                    }
                }
                return;
            }
        }
        let inner = Rect::new(area.x + bw, area.y + bw, inner_w, inner_h);
        let inner_x0 = inner.x.ceil().to_int().clamp(px_x0, px_x1);
        // If no whole pixel fits, the interval to skip is empty.
        let inner_x1 = (inner.x + inner.w).floor().to_int().clamp(inner_x0, px_x1);
        let inner_y0 = inner.y.ceil().to_int();
        let inner_y1 = (inner.y + inner.h).floor().to_int();
        // Pixels wholly inside the inner rect and outside its corner boxes
        // have full inner coverage, so the border leaves them untouched.
        // Skipping them turns a full-area scan into a scan of the ring.
        let straight_y0 = (inner.y + inner_r).ceil().to_int();
        let straight_y1 = (inner.y + inner.h - inner_r).ceil().to_int();
        let cross_x0 = (inner.x + inner_r)
            .ceil()
            .to_int()
            .clamp(inner_x0, inner_x1);
        let cross_x1 = (inner.x + inner.w - inner_r)
            .ceil()
            .to_int()
            .clamp(inner_x0, inner_x1);
        for py in px_y0..px_y1 {
            let row_mask_off = py as usize * target_w;
            let (skip_start, skip_end) = if py < inner_y0 || py >= inner_y1 {
                (px_x1, px_x1)
            } else if py >= straight_y0 && py < straight_y1 {
                (inner_x0, inner_x1)
            } else {
                (cross_x0, cross_x1)
            };
            let spans = if skip_start < skip_end {
                [(px_x0, skip_start), (skip_end, px_x1)]
            } else {
                [(px_x0, px_x1), (px_x1, px_x1)]
            };
            for (start, end) in spans {
                for px in start..end {
                    let rel_x = Fixed::from_int(px) - area.x;
                    let rel_y = Fixed::from_int(py) - area.y;

                    let outer_cov = rect_pixel_coverage(*area, px, py)
                        * rounded_rect_coverage(rel_x, rel_y, area.w, area.h, r);
                    if outer_cov == Fixed::ZERO {
                        continue;
                    }

                    let inner_rel_x = rel_x - bw;
                    let inner_rel_y = rel_y - bw;
                    let inner_cov = rect_pixel_coverage(inner, px, py)
                        * rounded_rect_coverage(
                            inner_rel_x,
                            inner_rel_y,
                            inner_w,
                            inner_h,
                            inner_r,
                        );

                    let border_cov = (outer_cov - inner_cov).max(Fixed::ZERO);
                    let base_opa = (border_cov * opa_norm).map01(255).to_int() as u8;
                    if base_opa == 0 {
                        continue;
                    }
                    let final_opa = match clip_mask {
                        Some(m) => {
                            let clip_alpha = m[row_mask_off + px as usize];
                            if clip_alpha == 0 {
                                continue;
                            }
                            ((base_opa as u16 * clip_alpha as u16 + 127) / 255) as u8
                        }
                        None => base_opa,
                    };
                    if final_opa > 0 {
                        target.blend_pixel(
                            Fixed::from_int(px),
                            Fixed::from_int(py),
                            color,
                            final_opa,
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sw/rect_stroke.rs"]
mod tests;
