use super::SwRenderer;
use super::rect_fill::{
    fill_axis_aligned_with_quality, pixel_axis_coverage, rect_pixel_coverage,
    rounded_rect_coverage, rounded_row_spans,
};
use crate::render::texture::pixels::{blend_565_pixel, blend_565_pixel_fast_packed, pack_565};
use crate::render::texture::{AlphaMode, ColorFormat};
use crate::types::{Color, Fixed, Point, Rect};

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
        let quality = self.rasterizer.quality();
        let mut phys_area = self.viewport.rect_to_physical(*area);
        if quality.snap_pixels {
            phys_area = Rect::new(
                phys_area.x.round(),
                phys_area.y.round(),
                phys_area.w.round(),
                phys_area.h.round(),
            );
        }
        phys_area = self.local_rect(phys_area);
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
        if quality.analytic_circle_border
            && !self.scratch.has_clip_mask()
            && r > Fixed::ZERO
            && r * 2 == area.w
            && r * 2 == area.h
            && r.to_bits() <= (1 << 20)
            && bw > Fixed::ZERO
            && bw < r
            && let Some(arc) = self.rasterizer.arc
        {
            let effective_opa = ((u16::from(color.a) * u16::from(opa)) / 255) as u8;
            if effective_opa == 0 {
                return;
            }
            (arc.draw_analytic_circle_ring)(
                self,
                Point {
                    x: area.x + r,
                    y: area.y + r,
                },
                r,
                r - bw,
                *clip,
                color,
                effective_opa,
            );
            return;
        }
        let fast_blend_565 = quality.fast_blend_565;
        let (px_x0, px_y0, px_x1, px_y1) = draw_area.pixel_bounds();
        let opa_norm = Fixed::from_int(opa as i32).map_range((0, 255), (Fixed::ZERO, Fixed::ONE));

        let inner_r = (r - bw).max(Fixed::ZERO);
        let inner_w = (area.w - bw * 2).max(Fixed::ZERO);
        let inner_h = (area.h - bw * 2).max(Fixed::ZERO);

        let clip_mask = self.scratch.active_clip_mask();
        let target_w = self.target.width as usize;

        let Some(mut target) =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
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
                fill_axis_aligned_with_quality(
                    &mut target,
                    px_x0,
                    px_y0,
                    px_x1,
                    px_y1,
                    color,
                    effective_opa,
                    fast_blend_565,
                );
            } else {
                for (left, top, right, bottom) in [
                    (px_x0, px_y0, px_x1, y0),
                    (px_x0, y1, px_x1, px_y1),
                    (px_x0, y0, x0, y1),
                    (x1, y0, px_x1, y1),
                ] {
                    fill_axis_aligned_with_quality(
                        &mut target,
                        left,
                        top,
                        right,
                        bottom,
                        color,
                        effective_opa,
                        fast_blend_565,
                    );
                }
            }
            return;
        }
        // Axis-aligned rounded border with integer width: handle arbitrary
        // radii including full circular rings (`w == 2r`, `h == 2r`) and
        // capsules by skipping outside-outer and inside-inner spans per row,
        // bulk-filling straight and solid ring spans via `fill_axis_aligned_with_quality`,
        // and running SDF only on the ~4px outer/inner AA bands.
        if r > Fixed::ZERO && clip_mask.is_none() && area.is_aligned() && bw.is_integer() {
            let ax0 = area.x.to_int();
            let ay0 = area.y.to_int();
            let ax1 = (area.x + area.w).to_int();
            let ay1 = (area.y + area.h).to_int();
            let bw_px = bw.to_int();
            let c_px = r.ceil().to_int().max(bw_px);
            let base_opa = opa_norm.map01(255).to_int() as u8;
            let effective_opa = ((u16::from(color.a) * u16::from(base_opa)) / 255) as u8;
            let inner = Rect::new(area.x + bw, area.y + bw, inner_w, inner_h);
            let has_inner = inner_w > Fixed::ZERO && inner_h > Fixed::ZERO;
            let inner_y0 = inner.y.to_int();
            let inner_y1 = (inner.y + inner.h).to_int();

            // Straight middle vertical band `[mid_y0..mid_y1)` has zero curvature
            // on both outer and inner rings: bulk-fill only the left & right bars.
            let mid_y0 = (ay0 + c_px).clamp(px_y0, px_y1);
            let mid_y1 = (ay1 - c_px).clamp(mid_y0, px_y1);
            if mid_y1 > mid_y0 {
                if !has_inner {
                    fill_axis_aligned_with_quality(
                        &mut target,
                        ax0.max(px_x0),
                        mid_y0,
                        ax1.min(px_x1),
                        mid_y1,
                        color,
                        effective_opa,
                        fast_blend_565,
                    );
                } else {
                    for (left, right) in [(ax0, ax0 + bw_px), (ax1 - bw_px, ax1)] {
                        fill_axis_aligned_with_quality(
                            &mut target,
                            left.max(px_x0),
                            mid_y0,
                            right.min(px_x1),
                            mid_y1,
                            color,
                            effective_opa,
                            fast_blend_565,
                        );
                    }
                }
            }

            let format = target.format();
            let use_565_direct = target.alpha_mode() == AlphaMode::Opaque
                && matches!(format, ColorFormat::RGB565 | ColorFormat::RGB565Swapped);
            let swapped = format == ColorFormat::RGB565Swapped;
            let packed_565 = pack_565(color, swapped);
            let src_le_565 = crate::render::math::rgb565_pack(color.r, color.g, color.b);

            let eval_span = |target: &mut crate::render::texture::TexturePixelsMut<'_>,
                             py: i32,
                             x_start: i32,
                             x_end: i32| {
                let rel_y = Fixed::from_int(py) - area.y;
                let inner_rel_y = rel_y - bw;
                let row_hits_inner = has_inner && py >= inner_y0 && py < inner_y1;
                if use_565_direct {
                    let stride = target.stride();
                    let pixels = target.bytes_mut();
                    let row_base = py as usize * stride;
                    for px in x_start..x_end {
                        let rel_x = Fixed::from_int(px) - area.x;
                        let outer_cov = rounded_rect_coverage(rel_x, rel_y, area.w, area.h, r);
                        if outer_cov == Fixed::ZERO {
                            continue;
                        }
                        let inner_cov = if row_hits_inner {
                            rect_pixel_coverage(inner, px, py)
                                * rounded_rect_coverage(
                                    rel_x - bw,
                                    inner_rel_y,
                                    inner_w,
                                    inner_h,
                                    inner_r,
                                )
                        } else {
                            Fixed::ZERO
                        };
                        let border_cov = (outer_cov - inner_cov).max(Fixed::ZERO);
                        let final_opa = (border_cov * opa_norm).map01(255).to_int() as u8;
                        if final_opa == 0 {
                            continue;
                        }
                        let a = ((u16::from(color.a) * u16::from(final_opa)) / 255) as u8;
                        let off = row_base + px as usize * 2;
                        if a == 255 {
                            pixels[off] = packed_565[0];
                            pixels[off + 1] = packed_565[1];
                        } else if a > 0 {
                            if fast_blend_565 {
                                blend_565_pixel_fast_packed(
                                    &mut pixels[off..off + 2],
                                    src_le_565,
                                    a,
                                    swapped,
                                );
                            } else {
                                blend_565_pixel(&mut pixels[off..off + 2], color, a, swapped);
                            }
                        }
                    }
                    return;
                }
                for px in x_start..x_end {
                    let rel_x = Fixed::from_int(px) - area.x;
                    let outer_cov = rounded_rect_coverage(rel_x, rel_y, area.w, area.h, r);
                    if outer_cov == Fixed::ZERO {
                        continue;
                    }
                    let inner_cov = if row_hits_inner {
                        rect_pixel_coverage(inner, px, py)
                            * rounded_rect_coverage(
                                rel_x - bw,
                                inner_rel_y,
                                inner_w,
                                inner_h,
                                inner_r,
                            )
                    } else {
                        Fixed::ZERO
                    };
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
            };

            for (band_y0, band_y1) in [(px_y0, mid_y0), (mid_y1, px_y1)] {
                for py in band_y0..band_y1 {
                    let (ox0, os0, os1, ox1) = rounded_row_spans(*area, r, py);
                    let cx0 = ox0.max(px_x0);
                    let cx1 = ox1.min(px_x1);
                    if cx0 >= cx1 {
                        continue;
                    }
                    let os0 = os0.clamp(cx0, cx1);
                    let os1 = os1.clamp(os0, cx1);

                    let row_has_inner = has_inner && py >= inner_y0 && py < inner_y1;
                    if !row_has_inner {
                        if os1 > os0 {
                            fill_axis_aligned_with_quality(
                                &mut target,
                                os0,
                                py,
                                os1,
                                py + 1,
                                color,
                                effective_opa,
                                fast_blend_565,
                            );
                        }
                        eval_span(&mut target, py, cx0, os0);
                        eval_span(&mut target, py, os1, cx1);
                        continue;
                    }

                    let (ix0_raw, is0_raw, is1_raw, ix1_raw) =
                        rounded_row_spans(inner, inner_r, py);
                    let ix0 = ix0_raw.clamp(cx0, cx1);
                    let ix1 = ix1_raw.clamp(ix0, cx1);
                    if ix0 >= ix1 {
                        if os1 > os0 {
                            fill_axis_aligned_with_quality(
                                &mut target,
                                os0,
                                py,
                                os1,
                                py + 1,
                                color,
                                effective_opa,
                                fast_blend_565,
                            );
                        }
                        eval_span(&mut target, py, cx0, os0);
                        eval_span(&mut target, py, os1, cx1);
                        continue;
                    }

                    let (is0, is1) = if is0_raw < is1_raw {
                        let s0 = is0_raw.clamp(ix0, ix1);
                        let s1 = is1_raw.clamp(s0, ix1);
                        (s0, s1)
                    } else {
                        (ix0, ix0)
                    };

                    // Left half `[cx0 .. is0)`: solid where `outer == 1 && inner == 0`.
                    let lss = os0.min(is0);
                    let lse = ix0.min(os1).min(is0);
                    if lss < lse {
                        eval_span(&mut target, py, cx0, lss);
                        fill_axis_aligned_with_quality(
                            &mut target,
                            lss,
                            py,
                            lse,
                            py + 1,
                            color,
                            effective_opa,
                            fast_blend_565,
                        );
                        eval_span(&mut target, py, lse, is0);
                    } else {
                        eval_span(&mut target, py, cx0, is0);
                    }

                    // Right half `[is1 .. cx1)`: solid where `outer == 1 && inner == 0`.
                    let rss = ix1.max(os0).max(is1).min(cx1);
                    let rse = os1.max(rss).min(cx1);
                    if rss < rse {
                        eval_span(&mut target, py, is1, rss);
                        fill_axis_aligned_with_quality(
                            &mut target,
                            rss,
                            py,
                            rse,
                            py + 1,
                            color,
                            effective_opa,
                            fast_blend_565,
                        );
                        eval_span(&mut target, py, rse, cx1);
                    } else {
                        eval_span(&mut target, py, is1, cx1);
                    }
                }
            }
            return;
        }
        let format = target.format();
        let use_565_direct = target.alpha_mode() == AlphaMode::Opaque
            && matches!(format, ColorFormat::RGB565 | ColorFormat::RGB565Swapped);
        let swapped = format == ColorFormat::RGB565Swapped;
        let packed_565 = pack_565(color, swapped);
        let src_le_565 = crate::render::math::rgb565_pack(color.r, color.g, color.b);
        let stride = target.stride();
        let inner = Rect::new(area.x + bw, area.y + bw, inner_w, inner_h);
        let has_inner = inner_w > Fixed::ZERO && inner_h > Fixed::ZERO;
        let inner_x0 = inner.x.ceil().to_int().clamp(px_x0, px_x1);
        let inner_x1 = (inner.x + inner.w).floor().to_int().clamp(inner_x0, px_x1);
        for py in px_y0..px_y1 {
            let row_mask_off = py as usize * target_w;
            let (ox0, _, _, ox1) = if r > Fixed::ZERO {
                rounded_row_spans(*area, r, py)
            } else {
                (px_x0, px_x0, px_x1, px_x1)
            };
            let cx0 = ox0.max(px_x0);
            let cx1 = ox1.min(px_x1);
            if cx0 >= cx1 {
                continue;
            }
            let (skip_start, skip_end) =
                if has_inner && pixel_axis_coverage(inner.y, inner.y + inner.h, py) == Fixed::ONE {
                    let (_, is0, is1, _) = if inner_r > Fixed::ZERO {
                        rounded_row_spans(inner, inner_r, py)
                    } else {
                        (inner_x0, inner_x0, inner_x1, inner_x1)
                    };
                    let s0 = is0.max(inner_x0).clamp(cx0, cx1);
                    let s1 = is1.min(inner_x1).clamp(s0, cx1);
                    (s0, s1)
                } else {
                    (cx1, cx1)
                };
            let spans = if skip_start < skip_end {
                [(cx0, skip_start), (skip_end, cx1)]
            } else {
                [(cx0, cx1), (cx1, cx1)]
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
                        if use_565_direct {
                            let a = ((u16::from(color.a) * u16::from(final_opa)) / 255) as u8;
                            if a > 0 {
                                let off = py as usize * stride + px as usize * 2;
                                let pixels = target.bytes_mut();
                                if a == 255 {
                                    pixels[off] = packed_565[0];
                                    pixels[off + 1] = packed_565[1];
                                } else if fast_blend_565 {
                                    blend_565_pixel_fast_packed(
                                        &mut pixels[off..off + 2],
                                        src_le_565,
                                        a,
                                        swapped,
                                    );
                                } else {
                                    blend_565_pixel(&mut pixels[off..off + 2], color, a, swapped);
                                }
                            }
                        } else {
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
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sw/rect_stroke.rs"]
mod tests;
