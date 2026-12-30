use super::SwRenderer;
use super::blitter::SwBlitterState;
#[cfg(test)]
use crate::render::texture::Texture;
use crate::render::texture::{ColorFormat, TexturePixelsMut};
use crate::types::{Color, Fixed, PhysicalRect, Rect};

impl SwRenderer<'_> {
    pub(super) fn fill_rect_inner(
        &mut self,
        area: &Rect,
        clip: &Rect,
        color: &Color,
        radius: Fixed,
        opa: u8,
    ) {
        let mut phys_area = self.viewport.rect_to_physical(*area);
        if self.rasterizer.quality().snap_pixels {
            phys_area = Rect::new(
                phys_area.x.round(),
                phys_area.y.round(),
                phys_area.w.round(),
                phys_area.h.round(),
            );
        }
        phys_area = self.local_rect(phys_area);
        let phys_clip = self.physical_draw_clip(*clip);
        let radius = radius * self.viewport.scale();
        let area = &phys_area;
        let clip = &phys_clip;

        let screen = Rect::new(0, 0, self.target.width(), self.target.height());
        let Some(draw_area) = area.intersect(clip) else {
            return;
        };
        let Some(draw_area) = draw_area.intersect(&screen) else {
            return;
        };

        let r = radius.min(area.w / 2).min(area.h / 2);
        let (px_x0, px_y0, px_x1, px_y1) = draw_area.pixel_bounds();
        let effective_opa = ((color.a as u16 * opa as u16) / 255) as u8;
        if effective_opa == 0 {
            return;
        }
        let opa_norm =
            Fixed::from_int(effective_opa as i32).map_range((0, 255), (Fixed::ZERO, Fixed::ONE));

        let fast_blend_565 = self.rasterizer.quality().fast_blend_565;
        let clip_mask = self.scratch.active_clip_mask();
        if clip_mask.is_some() {
            self.fill_rect_masked(
                area,
                px_x0,
                px_y0,
                px_x1,
                px_y1,
                r,
                color,
                effective_opa,
                opa_norm,
                fast_blend_565,
            );
            return;
        }

        if area.is_aligned() && r == Fixed::ZERO {
            #[cfg(feature = "perf")]
            crate::trace_span!("sw.fill_aligned");
            if px_x1 <= px_x0 || px_y1 <= px_y0 {
                return;
            }
            let Some(local_rect) = PhysicalRect::new(
                px_x0 as u16,
                px_y0 as u16,
                (px_x1 - px_x0) as u16,
                (px_y1 - px_y0) as u16,
            ) else {
                return;
            };
            let solid_opaque = effective_opa == 255;
            let fill_color = Color::rgba(color.r, color.g, color.b, effective_opa);
            if solid_opaque
                && self
                    .blitter_state
                    .is_redundant_solid_fill(local_rect, fill_color)
            {
                return;
            }
            let Some(mut target) = super::write_pixels_raw(&mut self.target, &mut self.failure)
            else {
                return;
            };
            if self
                .blitter_state
                .try_fill_rect(&mut target, local_rect, fill_color)
            {
                if solid_opaque {
                    self.blitter_state.record_solid_fill(local_rect, fill_color);
                } else {
                    self.blitter_state.invalidate_solid_fill();
                }
                return;
            }
            self.blitter_state.sync();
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
            if solid_opaque {
                self.blitter_state.record_solid_fill(local_rect, fill_color);
            } else {
                self.blitter_state.invalidate_solid_fill();
            }
            return;
        }

        // Axis-aligned + rounded: for small radii (`r_px <= 16`) with an
        // integer center band, bulk-fill the center band(s) in 1–3 calls
        // (preserving `fill_first_row_then_replicate`) and evaluate corner AA
        // once per quadrant pixel via 4-corner symmetry (zero `isqrt`).
        // For large radii or narrow slivers, decompose each corner row via
        // `rounded_row_spans` so large interior spans still bulk-fill.
        if area.is_aligned() && r > Fixed::ZERO {
            #[cfg(feature = "perf")]
            crate::trace_span!("sw.fill_aligned_rounded");
            self.blitter_state.invalidate_solid_fill();
            let Some(mut target) = super::write_pixels_raw(&mut self.target, &mut self.failure)
            else {
                return;
            };
            let area_x0 = area.x.to_int();
            let area_y0 = area.y.to_int();
            let area_x1 = (area.x + area.w).to_int();
            let area_y1 = (area.y + area.h).to_int();
            let r_px = r.ceil().to_int();
            let w_px = area_x1 - area_x0;
            let h_px = area_y1 - area_y0;
            let mid_y0 = (area_y0 + r_px).clamp(px_y0, px_y1);
            let mid_y1 = (area_y1 - r_px).clamp(mid_y0, px_y1);

            if r_px <= 16 && w_px >= 2 * r_px && h_px >= 2 * r_px {
                fill_aligned_rounded_small(
                    &mut target,
                    &mut self.blitter_state,
                    *area,
                    r,
                    r_px,
                    (px_x0, px_y0, px_x1, px_y1),
                    (mid_y0, mid_y1),
                    color,
                    effective_opa,
                    opa_norm,
                    fast_blend_565,
                );
                return;
            }

            fill_aligned_rounded_large(
                &mut target,
                &mut self.blitter_state,
                *area,
                r,
                (area_x0, area_x1),
                (px_x0, px_y0, px_x1, px_y1),
                (mid_y0, mid_y1),
                color,
                effective_opa,
                opa_norm,
                fast_blend_565,
            );
            return;
        }

        let Some(mut target) =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };

        // Y-fractional fast path: a row scrolled to a sub-pixel Y
        // offset is X-axis-aligned with a real integer-aligned middle
        // band, so split the fill into top AA strip + memcpy mid +
        // bottom AA strip and skip per-pixel coverage on the bulk.
        let x_is_aligned = area.x.fract() == Fixed::ZERO && area.w.fract() == Fixed::ZERO;
        if x_is_aligned
            && r == Fixed::ZERO
            && area.h >= Fixed::from_int(3)
            && fill_y_fractional(
                &mut target,
                *area,
                (px_x0, px_y0, px_x1, px_y1),
                color,
                effective_opa,
                opa_norm,
                fast_blend_565,
            )
        {
            return;
        }

        fill_aa_general(
            &mut target,
            *area,
            r,
            (px_x0, px_y0, px_x1, px_y1),
            color,
            effective_opa,
            opa_norm,
            fast_blend_565,
        );
    }

    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn fill_rect_masked(
        &mut self,
        area: &Rect,
        px_x0: i32,
        px_y0: i32,
        px_x1: i32,
        py_y1: i32,
        r: Fixed,
        color: &Color,
        _effective_opa: u8,
        opa_norm: Fixed,
        fast_blend_565: bool,
    ) {
        let Some(clip_mask) = self.scratch.active_clip_mask() else {
            return;
        };
        let target_w = self.target.width() as usize;
        let area_x_end = area.x + area.w;
        let area_y_end = area.y + area.h;
        let has_corners = r > Fixed::ZERO;

        let Some(mut target) =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };
        for py in px_y0..py_y1 {
            let pixel_top = Fixed::from_int(py);
            let pixel_bot = Fixed::from_int(py + 1);
            let cov_y = if pixel_top >= area.y && pixel_bot <= area_y_end {
                Fixed::ONE
            } else {
                (pixel_bot.min(area_y_end) - pixel_top.max(area.y))
                    .max(Fixed::ZERO)
                    .min(Fixed::ONE)
            };
            if cov_y <= Fixed::ZERO {
                continue;
            }
            let row_mask_off = py as usize * target_w;
            for px in px_x0..px_x1 {
                let clip_alpha = clip_mask[row_mask_off + px as usize];
                if clip_alpha == 0 {
                    continue;
                }
                let pixel_left = Fixed::from_int(px);
                let pixel_right = Fixed::from_int(px + 1);
                let cov_x = if pixel_left >= area.x && pixel_right <= area_x_end {
                    Fixed::ONE
                } else {
                    (pixel_right.min(area_x_end) - pixel_left.max(area.x))
                        .max(Fixed::ZERO)
                        .min(Fixed::ONE)
                };
                if cov_x <= Fixed::ZERO {
                    continue;
                }
                let cov = if has_corners {
                    let dx = Fixed::from_int(px) - area.x;
                    let dy = Fixed::from_int(py) - area.y;
                    if dx >= r
                        && dx + Fixed::ONE <= area.w - r
                        && dy >= r
                        && dy + Fixed::ONE <= area.h - r
                    {
                        cov_x * cov_y
                    } else {
                        rounded_rect_pixel_coverage(dx, dy, area.w, area.h, r)
                    }
                } else {
                    cov_x * cov_y
                } * opa_norm;
                let base_alpha = cov.map01(255).to_int() as u8;
                if base_alpha == 0 {
                    continue;
                }
                let final_alpha = ((base_alpha as u16 * clip_alpha as u16 + 127) / 255) as u8;
                if final_alpha > 0 {
                    blend_pixel_with_quality(
                        &mut target,
                        px,
                        py,
                        color,
                        final_alpha,
                        fast_blend_565,
                    );
                }
            }
        }
    }
}

/// AA loop over `[y0, y1)`, used by the X-axis-aligned split. Caller
/// has verified there are no rounded corners; X coverage is implicitly
/// 1.0 so only Y coverage and `effective_opa` contribute.
#[allow(clippy::too_many_arguments)]
fn fill_aa_band(
    target: &mut TexturePixelsMut<'_>,
    area: Rect,
    y0: i32,
    y1: i32,
    x0: i32,
    x1: i32,
    color: &Color,
    effective_opa: u8,
    opa_norm: Fixed,
    fast_blend_565: bool,
) {
    let area_y_end = area.y + area.h;
    for py in y0..y1 {
        let pixel_top = Fixed::from_int(py);
        let pixel_bot = Fixed::from_int(py + 1);
        let cov_y = if pixel_top >= area.y && pixel_bot <= area_y_end {
            Fixed::ONE
        } else {
            (pixel_bot.min(area_y_end) - pixel_top.max(area.y))
                .max(Fixed::ZERO)
                .min(Fixed::ONE)
        };
        if cov_y <= Fixed::ZERO {
            continue;
        }
        let final_opa = if cov_y == Fixed::ONE {
            effective_opa
        } else {
            (cov_y * opa_norm).map01(255).to_int() as u8
        };
        if final_opa == 0 {
            continue;
        }
        fill_axis_aligned_with_quality(
            target,
            x0,
            py,
            x1,
            py + 1,
            color,
            final_opa,
            fast_blend_565,
        );
    }
}

#[cfg(any(test, kani))]
pub(super) fn fill_axis_aligned(
    target: &mut TexturePixelsMut<'_>,
    px_x0: i32,
    px_y0: i32,
    px_x1: i32,
    px_y1: i32,
    color: &Color,
    opa: u8,
) {
    fill_axis_aligned_with_quality(target, px_x0, px_y0, px_x1, px_y1, color, opa, false);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fill_axis_aligned_with_quality(
    target: &mut TexturePixelsMut<'_>,
    px_x0: i32,
    px_y0: i32,
    px_x1: i32,
    px_y1: i32,
    color: &Color,
    opa: u8,
    fast_blend_565: bool,
) {
    // Caller may pass an empty sub-rect when clip only overlaps one of
    // the rounded fast path's bands; the negative width otherwise
    // underflows `(px_x1 - px_x0) as usize` and panics on slice access.
    if px_x1 <= px_x0 || px_y1 <= px_y0 {
        return;
    }
    // Blend mode + partially transparent source must accumulate
    // dst.a via source-over per pixel; the memcpy fast path below
    // would clobber the destination's existing alpha and break the
    // silhouette for any downstream sampler.
    let blend_aware =
        target.alpha_mode() == crate::render::texture::AlphaMode::Blend && color.a < 255;
    if opa == 255 && !blend_aware {
        overwrite_rect(target, px_x0, px_y0, px_x1, px_y1, color);
    } else if opa > 0 {
        let format = target.format();
        let stride = target.stride();
        let bpp = format.bytes_per_pixel();
        let alpha_mode = target.alpha_mode();
        let x0 = px_x0.max(0).min(i32::from(target.width())) as usize;
        let x1 = px_x1.max(0).min(i32::from(target.width())) as usize;
        let y0 = px_y0.max(0).min(i32::from(target.height())) as usize;
        let y1 = px_y1.max(0).min(i32::from(target.height())) as usize;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let row_start = x0 * bpp;
        let row_end = x1 * bpp;
        let use_fast_565 = fast_blend_565
            && alpha_mode == crate::render::texture::AlphaMode::Opaque
            && matches!(format, ColorFormat::RGB565 | ColorFormat::RGB565Swapped);
        let swapped = format == ColorFormat::RGB565Swapped;
        let buf = target.bytes_mut();
        if use_fast_565 {
            for py in y0..y1 {
                let base = py * stride;
                crate::render::texture::pixels::blend_565_span_fast(
                    &mut buf[base + row_start..base + row_end],
                    color,
                    opa,
                    swapped,
                );
            }
        } else {
            for py in y0..y1 {
                let base = py * stride;
                format.blend_solid_span(
                    &mut buf[base + row_start..base + row_end],
                    color,
                    opa,
                    alpha_mode,
                );
            }
        }
    }
}

#[inline(always)]
fn blend_pixel_with_quality(
    target: &mut TexturePixelsMut<'_>,
    px: i32,
    py: i32,
    color: &Color,
    alpha: u8,
    fast_blend_565: bool,
) {
    if fast_blend_565
        && target.alpha_mode() == crate::render::texture::AlphaMode::Opaque
        && matches!(
            target.format(),
            ColorFormat::RGB565 | ColorFormat::RGB565Swapped
        )
    {
        let swapped = target.format() == ColorFormat::RGB565Swapped;
        let off = py as usize * target.stride() + px as usize * 2;
        crate::render::texture::pixels::blend_565_pixel_fast(
            &mut target.bytes_mut()[off..off + 2],
            color,
            alpha,
            swapped,
        );
    } else {
        target.blend_pixel_int(px, py, color, alpha);
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn fill_axis_aligned_blitter_or_cpu(
    target: &mut TexturePixelsMut<'_>,
    blitter_state: &mut SwBlitterState<'_>,
    px_x0: i32,
    px_y0: i32,
    px_x1: i32,
    px_y1: i32,
    color: &Color,
    effective_opa: u8,
    fast_blend_565: bool,
) {
    if px_x1 <= px_x0 || px_y1 <= px_y0 {
        return;
    }
    let Some(rect) = PhysicalRect::new(
        px_x0 as u16,
        px_y0 as u16,
        (px_x1 - px_x0) as u16,
        (px_y1 - px_y0) as u16,
    ) else {
        return;
    };
    let fill_color = Color::rgba(color.r, color.g, color.b, effective_opa);
    if blitter_state.try_fill_rect(target, rect, fill_color) {
        return;
    }
    blitter_state.sync();
    fill_axis_aligned_with_quality(
        target,
        px_x0,
        px_y0,
        px_x1,
        px_y1,
        color,
        effective_opa,
        fast_blend_565,
    );
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn fill_aligned_rounded_large(
    target: &mut TexturePixelsMut<'_>,
    blitter_state: &mut SwBlitterState<'_>,
    area: Rect,
    r: Fixed,
    (area_x0, area_x1): (i32, i32),
    (px_x0, px_y0, px_x1, px_y1): (i32, i32, i32, i32),
    (mid_y0, mid_y1): (i32, i32),
    color: &Color,
    effective_opa: u8,
    opa_norm: Fixed,
    fast_blend_565: bool,
) {
    if mid_y1 > mid_y0 {
        fill_axis_aligned_blitter_or_cpu(
            target,
            blitter_state,
            area_x0.max(px_x0),
            mid_y0,
            area_x1.min(px_x1),
            mid_y1,
            color,
            effective_opa,
            fast_blend_565,
        );
    }
    let corner_bands = [(px_y0, mid_y0), (mid_y1, px_y1)];
    if corner_bands[0].0 < corner_bands[0].1 || corner_bands[1].0 < corner_bands[1].1 {
        blitter_state.sync();
    }
    for (band_y0, band_y1) in corner_bands {
        for py in band_y0..band_y1 {
            let (ox0, sx0, sx1, ox1) = rounded_row_spans(area, r, py);
            let cx0 = ox0.max(px_x0);
            let cx1 = ox1.min(px_x1);
            if cx0 >= cx1 {
                continue;
            }
            let solid_x0 = sx0.clamp(cx0, cx1);
            let solid_x1 = sx1.clamp(solid_x0, cx1);
            if solid_x1 > solid_x0 {
                fill_axis_aligned_with_quality(
                    target,
                    solid_x0,
                    py,
                    solid_x1,
                    py + 1,
                    color,
                    effective_opa,
                    fast_blend_565,
                );
            }
            let rel_y = Fixed::from_int(py) - area.y;
            for edge in [cx0..solid_x0, solid_x1..cx1] {
                for px in edge {
                    let cov = rounded_rect_pixel_coverage(
                        Fixed::from_int(px) - area.x,
                        rel_y,
                        area.w,
                        area.h,
                        r,
                    );
                    let final_opa = if cov == Fixed::ONE {
                        effective_opa
                    } else {
                        (cov * opa_norm).map01(255).to_int() as u8
                    };
                    if final_opa > 0 {
                        blend_pixel_with_quality(target, px, py, color, final_opa, fast_blend_565);
                    }
                }
            }
        }
    }
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn fill_y_fractional(
    target: &mut TexturePixelsMut<'_>,
    area: Rect,
    (px_x0, px_y0, px_x1, px_y1): (i32, i32, i32, i32),
    color: &Color,
    effective_opa: u8,
    opa_norm: Fixed,
    fast_blend_565: bool,
) -> bool {
    let area_x_end_int = (area.x + area.w).to_int();
    let area_x_int = area.x.to_int();
    let mid_y0_aligned = area.y.ceil().to_int();
    let mid_y1_aligned = (area.y + area.h).floor().to_int();
    if mid_y1_aligned <= mid_y0_aligned {
        return false;
    }
    let clip_x0 = area_x_int.max(px_x0);
    let clip_x1 = area_x_end_int.min(px_x1);
    let clip_mid_y0 = mid_y0_aligned.max(px_y0);
    let clip_mid_y1 = mid_y1_aligned.min(px_y1);
    if clip_x1 <= clip_x0 || clip_mid_y1 <= clip_mid_y0 {
        return false;
    }
    #[cfg(feature = "perf")]
    crate::trace_span!("sw.fill_aa_split_mid");
    fill_axis_aligned_with_quality(
        target,
        clip_x0,
        clip_mid_y0,
        clip_x1,
        clip_mid_y1,
        color,
        effective_opa,
        fast_blend_565,
    );
    let aa_top_y0 = px_y0;
    let aa_top_y1 = mid_y0_aligned.min(px_y1);
    let aa_bot_y0 = mid_y1_aligned.max(px_y0);
    let aa_bot_y1 = px_y1;
    if aa_top_y1 > aa_top_y0 {
        #[cfg(feature = "perf")]
        crate::trace_span!("sw.fill_aa_split_top");
        fill_aa_band(
            target,
            area,
            aa_top_y0,
            aa_top_y1,
            px_x0,
            px_x1,
            color,
            effective_opa,
            opa_norm,
            fast_blend_565,
        );
    }
    if aa_bot_y1 > aa_bot_y0 {
        #[cfg(feature = "perf")]
        crate::trace_span!("sw.fill_aa_split_bot");
        fill_aa_band(
            target,
            area,
            aa_bot_y0,
            aa_bot_y1,
            px_x0,
            px_x1,
            color,
            effective_opa,
            opa_norm,
            fast_blend_565,
        );
    }
    true
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn fill_aa_general(
    target: &mut TexturePixelsMut<'_>,
    area: Rect,
    r: Fixed,
    (px_x0, px_y0, px_x1, px_y1): (i32, i32, i32, i32),
    color: &Color,
    effective_opa: u8,
    opa_norm: Fixed,
    fast_blend_565: bool,
) {
    #[cfg(feature = "perf")]
    crate::trace_span!("sw.fill_aa_loop");
    let area_x_end = area.x + area.w;
    let area_y_end = area.y + area.h;
    let r_int = if r > Fixed::ZERO {
        r.ceil()
    } else {
        Fixed::ZERO
    };
    let full_x0 = area.x.ceil().to_int();
    let full_x1 = area_x_end.floor().to_int();
    let full_y0 = area.y.ceil().to_int();
    let full_y1 = area_y_end.floor().to_int();
    let mid_x0 = (area.x + r_int).ceil().to_int();
    let mid_x1 = (area_x_end - r_int).floor().to_int();
    let mid_y0 = (area.y + r_int).ceil().to_int();
    let mid_y1 = (area_y_end - r_int).floor().to_int();
    let has_corners = r > Fixed::ZERO;
    let opa_full = effective_opa == 255;

    let fx0 = full_x0.max(px_x0);
    let fx1 = full_x1.min(px_x1);
    let fy0 = full_y0.max(px_y0);
    let fy1 = full_y1.min(px_y1);
    let ix0 = mid_x0.max(px_x0);
    let ix1 = mid_x1.min(px_x1);
    let iy0 = mid_y0.max(px_y0);
    let iy1 = mid_y1.min(px_y1);
    let has_mid_band = iy0 < iy1 && fx0 < fx1;
    let top_y1 = if has_mid_band { iy0.min(fy1) } else { fy1 };
    let has_top_strip = ix0 < ix1 && fy0 < top_y1;
    let has_bot_strip = has_mid_band && ix0 < ix1 && iy1 < fy1;
    if has_mid_band {
        fill_axis_aligned_with_quality(
            target,
            fx0,
            iy0,
            fx1,
            iy1,
            color,
            effective_opa,
            fast_blend_565,
        );
    }
    if has_top_strip {
        fill_axis_aligned_with_quality(
            target,
            ix0,
            fy0,
            ix1,
            top_y1,
            color,
            effective_opa,
            fast_blend_565,
        );
    }
    if has_bot_strip {
        fill_axis_aligned_with_quality(
            target,
            ix0,
            iy1,
            ix1,
            fy1,
            color,
            effective_opa,
            fast_blend_565,
        );
    }

    let format = target.format();
    let stride = target.stride();
    let pixel_bytes = format.bytes_per_pixel();
    let alpha_mode = target.alpha_mode();
    let use_fast_565 = fast_blend_565
        && alpha_mode == crate::render::texture::AlphaMode::Opaque
        && matches!(format, ColorFormat::RGB565 | ColorFormat::RGB565Swapped);
    let swapped = format == ColorFormat::RGB565Swapped;
    let src_le_565 = crate::render::math::rgb565_pack(color.r, color.g, color.b);
    let pixels = target.bytes_mut();
    for py in px_y0..px_y1 {
        let row_start = py as usize * stride;
        let pixel_top = Fixed::from_int(py);
        let pixel_bot = Fixed::from_int(py + 1);
        let cov_y = if pixel_top >= area.y && pixel_bot <= area_y_end {
            Fixed::ONE
        } else {
            (pixel_bot.min(area_y_end) - pixel_top.max(area.y))
                .max(Fixed::ZERO)
                .min(Fixed::ONE)
        };
        let row_full_y = cov_y == Fixed::ONE;
        let in_mid_y = py >= mid_y0 && py < mid_y1;

        let (left_end, right_start) = if has_mid_band && py >= iy0 && py < iy1 {
            (fx0, fx1)
        } else if (has_top_strip && py >= fy0 && py < top_y1)
            || (has_bot_strip && py >= iy1 && py < fy1)
        {
            (ix0, ix1)
        } else {
            (px_x1, px_x1)
        };
        for columns in [px_x0..left_end, right_start..px_x1] {
            for px in columns {
                let pixel_left = Fixed::from_int(px);
                let pixel_right = Fixed::from_int(px + 1);
                let col_full_x = pixel_left >= area.x && pixel_right <= area_x_end;
                let in_mid_x = px >= mid_x0 && px < mid_x1;

                if row_full_y && col_full_x && (in_mid_y || in_mid_x) && opa_full {
                    format.blend_pixel(
                        pixels,
                        row_start + px as usize * pixel_bytes,
                        color,
                        255,
                        alpha_mode,
                    );
                    continue;
                }

                let cov = if has_corners && !(in_mid_y || in_mid_x) {
                    rounded_rect_pixel_coverage(
                        Fixed::from_int(px) - area.x,
                        Fixed::from_int(py) - area.y,
                        area.w,
                        area.h,
                        r,
                    )
                } else {
                    let cov_x = if col_full_x {
                        Fixed::ONE
                    } else {
                        (pixel_right.min(area_x_end) - pixel_left.max(area.x))
                            .max(Fixed::ZERO)
                            .min(Fixed::ONE)
                    };
                    cov_x * cov_y
                };
                let final_opa = if cov == Fixed::ONE {
                    effective_opa
                } else {
                    (cov * opa_norm).map01(255).to_int() as u8
                };
                if final_opa > 0 {
                    let off = row_start + px as usize * pixel_bytes;
                    if use_fast_565 {
                        crate::render::texture::pixels::blend_565_pixel_fast_packed(
                            &mut pixels[off..off + 2],
                            src_le_565,
                            final_opa,
                            swapped,
                        );
                    } else {
                        format.blend_pixel(pixels, off, color, final_opa, alpha_mode);
                    }
                }
            }
        }
    }
}

/// Replaces a pixel rectangle, including source alpha. Coordinates outside the
/// destination plane are clipped before writing.
pub(super) fn overwrite_rect(
    target: &mut TexturePixelsMut<'_>,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    color: &Color,
) {
    let x0 = x0.max(0).min(i32::from(target.width()));
    let x1 = x1.max(0).min(i32::from(target.width()));
    let y0 = y0.max(0).min(i32::from(target.height()));
    let y1 = y1.max(0).min(i32::from(target.height()));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let format = target.format();
    let stride = target.stride();
    let row_bytes = (x1 - x0) as usize * format.bytes_per_pixel();
    let pixel = format.pack(color).to_le_bytes();
    let buf = target.bytes_mut();
    match format {
        ColorFormat::RGB565 | ColorFormat::RGB565Swapped => {
            fill_first_row_then_replicate::<2>(
                buf,
                stride,
                x0,
                y0,
                y1,
                row_bytes,
                [pixel[0], pixel[1]],
            );
        }
        ColorFormat::RGB888 => {
            fill_first_row_then_replicate::<3>(
                buf,
                stride,
                x0,
                y0,
                y1,
                row_bytes,
                [pixel[0], pixel[1], pixel[2]],
            );
        }
        ColorFormat::RGBA8888 | ColorFormat::BGRA8888 => {
            fill_first_row_then_replicate::<4>(buf, stride, x0, y0, y1, row_bytes, pixel);
        }
    }
}

#[inline]
fn fill_first_row_then_replicate<const BPP: usize>(
    buf: &mut [u8],
    stride: usize,
    px_x0: i32,
    px_y0: i32,
    px_y1: i32,
    row_bytes: usize,
    pixel: [u8; BPP],
) {
    if px_y0 >= px_y1 {
        return;
    }
    let first_start = px_y0 as usize * stride + px_x0 as usize * BPP;
    let first_row = &mut buf[first_start..first_start + row_bytes];
    if BPP == 2 {
        crate::render::texture::pixels::fill_565_opaque_span(first_row, [pixel[0], pixel[1]]);
    } else {
        for chunk in first_row.chunks_exact_mut(BPP) {
            chunk.copy_from_slice(&pixel);
        }
    }
    let remaining_rows = (px_y1 - px_y0 - 1) as usize;
    if remaining_rows == 0 {
        return;
    }
    let end = first_start + remaining_rows * stride + row_bytes;
    let (head, tail) = buf[..end].split_at_mut(first_start + stride);
    let source = &head[first_start..first_start + row_bytes];
    for row in tail.chunks_mut(stride) {
        row[..row_bytes].copy_from_slice(source);
    }
}

pub(super) fn rect_pixel_coverage(rect: Rect, x: i32, y: i32) -> Fixed {
    pixel_axis_coverage(rect.x, rect.x + rect.w, x)
        * pixel_axis_coverage(rect.y, rect.y + rect.h, y)
}

pub(super) fn pixel_axis_coverage(start: Fixed, end: Fixed, pixel: i32) -> Fixed {
    let pixel = Fixed::from_int(pixel);
    let left = pixel.max(start);
    let right = (pixel + Fixed::ONE).min(end);
    if left < right {
        right - left
    } else {
        Fixed::ZERO
    }
}

/// Fast path for axis-aligned rounded rects with `r_px <= 16` and non-overlapping
/// corners: bulk-fills the center band via blitter/CPU, then sweeps the top and
/// bottom corner bands using the monotonic TL quadrant frontier so each row writes
/// one contiguous solid interior span plus only the ~1–3 AA arc pixels per corner.
#[allow(clippy::too_many_arguments)]
fn fill_aligned_rounded_small(
    target: &mut TexturePixelsMut<'_>,
    blitter_state: &mut SwBlitterState<'_>,
    area: Rect,
    r: Fixed,
    r_px: i32,
    clip: (i32, i32, i32, i32),
    mid_y: (i32, i32),
    color: &Color,
    effective_opa: u8,
    opa_norm: Fixed,
    fast_blend_565: bool,
) {
    let (px_x0, px_y0, px_x1, px_y1) = clip;
    let (mid_y0, mid_y1) = mid_y;
    let area_x0 = area.x.to_int();
    let area_y0 = area.y.to_int();
    let area_x1 = (area.x + area.w).to_int();
    let area_y1 = (area.y + area.h).to_int();

    if mid_y1 > mid_y0 {
        fill_axis_aligned_blitter_or_cpu(
            target,
            blitter_state,
            area_x0.max(px_x0),
            mid_y0,
            area_x1.min(px_x1),
            mid_y1,
            color,
            effective_opa,
            fast_blend_565,
        );
    }

    let has_top = px_y0 < mid_y0;
    let has_bot = px_y1 > mid_y1;
    if !has_top && !has_bot {
        return;
    }

    if r.fract() != Fixed::ZERO {
        let inner_x0 = (area_x0 + r_px).max(px_x0);
        let inner_x1 = (area_x1 - r_px).min(px_x1);
        if inner_x1 > inner_x0 {
            if mid_y1 > mid_y0 {
                if has_top {
                    fill_axis_aligned_blitter_or_cpu(
                        target,
                        blitter_state,
                        inner_x0,
                        area_y0.max(px_y0),
                        inner_x1,
                        mid_y0,
                        color,
                        effective_opa,
                        fast_blend_565,
                    );
                }
                if has_bot {
                    fill_axis_aligned_blitter_or_cpu(
                        target,
                        blitter_state,
                        inner_x0,
                        mid_y1,
                        inner_x1,
                        area_y1.min(px_y1),
                        color,
                        effective_opa,
                        fast_blend_565,
                    );
                }
            } else {
                fill_axis_aligned_blitter_or_cpu(
                    target,
                    blitter_state,
                    inner_x0,
                    area_y0.max(px_y0),
                    inner_x1,
                    area_y1.min(px_y1),
                    color,
                    effective_opa,
                    fast_blend_565,
                );
            }
        }
        blitter_state.sync();
        let unclipped =
            px_x0 <= area_x0 && px_x1 >= area_x1 && px_y0 <= area_y0 && px_y1 >= area_y1;
        for ly in 0..r_px {
            let y_top = area_y0 + ly;
            let y_bot = area_y1 - 1 - ly;
            let top_in = y_top >= px_y0 && y_top < px_y1;
            let bot_in = y_bot != y_top && y_bot >= px_y0 && y_bot < px_y1;
            if !top_in && !bot_in {
                continue;
            }
            let fy = Fixed::from_int(ly);
            for lx in 0..r_px {
                let x_left = area_x0 + lx;
                let x_right = area_x1 - 1 - lx;
                let left_in = unclipped || (x_left >= px_x0 && x_left < px_x1);
                let right_in =
                    x_right != x_left && (unclipped || (x_right >= px_x0 && x_right < px_x1));
                if !left_in && !right_in {
                    continue;
                }
                let cov = rounded_rect_coverage(Fixed::from_int(lx), fy, area.w, area.h, r);
                let final_opa = if cov == Fixed::ONE {
                    effective_opa
                } else if cov == Fixed::ZERO {
                    continue;
                } else {
                    (cov * opa_norm).map01(255).to_int() as u8
                };
                if final_opa == 0 {
                    continue;
                }
                if top_in {
                    if left_in {
                        blend_pixel_with_quality(
                            target,
                            x_left,
                            y_top,
                            color,
                            final_opa,
                            fast_blend_565,
                        );
                    }
                    if right_in {
                        blend_pixel_with_quality(
                            target,
                            x_right,
                            y_top,
                            color,
                            final_opa,
                            fast_blend_565,
                        );
                    }
                }
                if bot_in {
                    if left_in {
                        blend_pixel_with_quality(
                            target,
                            x_left,
                            y_bot,
                            color,
                            final_opa,
                            fast_blend_565,
                        );
                    }
                    if right_in {
                        blend_pixel_with_quality(
                            target,
                            x_right,
                            y_bot,
                            color,
                            final_opa,
                            fast_blend_565,
                        );
                    }
                }
            }
        }
        return;
    }

    blitter_state.sync();

    let format = target.format();
    let alpha_mode = target.alpha_mode();
    let stride = target.stride();
    let swapped_565 = format == ColorFormat::RGB565Swapped;
    let is_565 = swapped_565 || format == ColorFormat::RGB565;
    let opaque_565 = is_565 && alpha_mode == crate::render::texture::AlphaMode::Opaque;
    let use_fast_565 = fast_blend_565 && opaque_565;
    let (src_le_565, packed_565) = if is_565 {
        let le = crate::render::math::rgb565_pack(color.r, color.g, color.b);
        let pair = if swapped_565 {
            le.to_be_bytes()
        } else {
            le.to_le_bytes()
        };
        (le, pair)
    } else {
        (0, [0, 0])
    };
    let sp_565 = if use_fast_565 {
        let s = u32::from(src_le_565);
        (s | (s << 16)) & 0x07E0_F81F
    } else {
        0
    };
    let unclipped = px_x0 <= area_x0 && px_x1 >= area_x1 && px_y0 <= area_y0 && px_y1 >= area_y1;

    // For integer radius `r == r_px`, every sample in `(lx, ly) ∈ [0..r_px)²` lies strictly
    // inside the top-left corner quadrant (`x_s < r, y_s < r`), so `corner_quadrant_hits_int` is
    // monotonically non-decreasing in both `lx` and `ly` and bit-exact with `rounded_rect_coverage`.
    // Track the solid interior frontier `solid_lx` downward across rows: each row fills
    // `[area_x0 + solid_lx .. area_x1 - solid_lx)` in one contiguous span and evaluates only the
    // ~1–3 AA arc pixels before `hits == 0`.
    let mut solid_lx = r_px;
    for ly in 0..r_px {
        let y_top = area_y0 + ly;
        let y_bot = area_y1 - 1 - ly;
        let top_in = y_top >= px_y0 && y_top < px_y1;
        let bot_in = y_bot != y_top && y_bot >= px_y0 && y_bot < px_y1;
        if !top_in && !bot_in {
            continue;
        }
        while solid_lx > 0 && corner_quadrant_hits_int(solid_lx - 1, ly, r_px) == 16 {
            solid_lx -= 1;
        }

        let span_x0 = (area_x0 + solid_lx).max(px_x0);
        let span_x1 = (area_x1 - solid_lx).min(px_x1);
        if span_x1 > span_x0 {
            if opaque_565 && effective_opa == 255 {
                let buf = target.bytes_mut();
                let x0_b = span_x0 as usize * 2;
                let x1_b = span_x1 as usize * 2;
                if top_in {
                    let row = y_top as usize * stride;
                    crate::render::texture::pixels::fill_565_opaque_span(
                        &mut buf[row + x0_b..row + x1_b],
                        packed_565,
                    );
                }
                if bot_in {
                    let row = y_bot as usize * stride;
                    crate::render::texture::pixels::fill_565_opaque_span(
                        &mut buf[row + x0_b..row + x1_b],
                        packed_565,
                    );
                }
            } else {
                if top_in {
                    fill_axis_aligned_with_quality(
                        target,
                        span_x0,
                        y_top,
                        span_x1,
                        y_top + 1,
                        color,
                        effective_opa,
                        fast_blend_565,
                    );
                }
                if bot_in {
                    fill_axis_aligned_with_quality(
                        target,
                        span_x0,
                        y_bot,
                        span_x1,
                        y_bot + 1,
                        color,
                        effective_opa,
                        fast_blend_565,
                    );
                }
            }
        }

        let mut lx = solid_lx;
        while lx > 0 {
            lx -= 1;
            let hits = corner_quadrant_hits_int(lx, ly, r_px);
            if hits == 0 {
                break;
            }
            let x_left = area_x0 + lx;
            let x_right = area_x1 - 1 - lx;
            let left_in = unclipped || (x_left >= px_x0 && x_left < px_x1);
            let right_in =
                x_right != x_left && (unclipped || (x_right >= px_x0 && x_right < px_x1));
            if !left_in && !right_in {
                continue;
            }
            if use_fast_565 {
                let a5 = if effective_opa == 255 {
                    u32::from(hits) << 1
                } else {
                    let final_opa = if hits == 16 {
                        effective_opa
                    } else {
                        (Fixed::from_bits(i32::from(hits) << 4) * opa_norm)
                            .map01(255)
                            .to_int() as u8
                    };
                    if final_opa == 0 {
                        continue;
                    }
                    (u32::from(final_opa) + 4) >> 3
                };
                if a5 == 0 {
                    continue;
                }
                let inv = 32 - a5;
                let sp_a5_r = sp_565 * a5 + crate::render::texture::pixels::ROUND_565;
                let buf = target.bytes_mut();
                if top_in {
                    let row = y_top as usize * stride;
                    if left_in {
                        blend_corner_565_pre(
                            &mut buf[row + x_left as usize * 2..][..2],
                            src_le_565,
                            a5,
                            sp_a5_r,
                            inv,
                            swapped_565,
                        );
                    }
                    if right_in {
                        blend_corner_565_pre(
                            &mut buf[row + x_right as usize * 2..][..2],
                            src_le_565,
                            a5,
                            sp_a5_r,
                            inv,
                            swapped_565,
                        );
                    }
                }
                if bot_in {
                    let row = y_bot as usize * stride;
                    if left_in {
                        blend_corner_565_pre(
                            &mut buf[row + x_left as usize * 2..][..2],
                            src_le_565,
                            a5,
                            sp_a5_r,
                            inv,
                            swapped_565,
                        );
                    }
                    if right_in {
                        blend_corner_565_pre(
                            &mut buf[row + x_right as usize * 2..][..2],
                            src_le_565,
                            a5,
                            sp_a5_r,
                            inv,
                            swapped_565,
                        );
                    }
                }
            } else {
                let final_opa = if hits == 16 {
                    effective_opa
                } else if effective_opa == 255 {
                    ((u32::from(hits) * 255) >> 4) as u8
                } else {
                    (Fixed::from_bits(i32::from(hits) << 4) * opa_norm)
                        .map01(255)
                        .to_int() as u8
                };
                if final_opa == 0 {
                    continue;
                }
                if top_in {
                    if left_in {
                        target.blend_pixel_int(x_left, y_top, color, final_opa);
                    }
                    if right_in {
                        target.blend_pixel_int(x_right, y_top, color, final_opa);
                    }
                }
                if bot_in {
                    if left_in {
                        target.blend_pixel_int(x_left, y_bot, color, final_opa);
                    }
                    if right_in {
                        target.blend_pixel_int(x_right, y_bot, color, final_opa);
                    }
                }
            }
        }
    }
}

/// Bit-exact 4×4 supersample hit count (`0..=16`) for integer radius `r_px ∈ 1..=16`
/// inside the top-left corner quadrant `(lx, ly) ∈ [0..r_px)²`.
///
/// Dividing both sample offsets and radius by `32` in Q24.8 cancels `32²` identically
/// so the entire test runs in small `u32` arithmetic (`<= 16384`) with zero branches
/// outside the `r ± 1` ring.
#[inline(always)]
fn corner_quadrant_hits_int(lx: i32, ly: i32, r_px: i32) -> u8 {
    let dx2 = ((r_px - lx) << 1) - 1;
    let dy2 = ((r_px - ly) << 1) - 1;
    let dist2_sq = (dx2 * dx2 + dy2 * dy2) as u32;
    if r_px > 1 {
        let r_in2 = ((r_px - 1) << 1) as u32;
        if dist2_sq <= r_in2 * r_in2 {
            return 16;
        }
    }
    let r_out2 = ((r_px + 1) << 1) as u32;
    if dist2_sq >= r_out2 * r_out2 {
        return 0;
    }
    let r8 = (r_px << 3) as u32;
    let r8_sq = r8 * r8;
    let ax0 = (((r_px - lx) << 3) - 1) as u32;
    let ay0 = (((r_px - ly) << 3) - 1) as u32;
    let mut hits = 0u8;
    let mut ay = ay0;
    for _ in 0..4 {
        let dy_sq = ay * ay;
        let mut ax = ax0;
        for _ in 0..4 {
            if ax * ax + dy_sq <= r8_sq {
                hits += 1;
            }
            ax = ax.wrapping_sub(2);
        }
        ay = ay.wrapping_sub(2);
    }
    hits
}

#[inline]
fn blend_corner_565_pre(
    pixel: &mut [u8],
    src_le: u16,
    a5: u32,
    sp_a5_r: u32,
    inv: u32,
    swapped: bool,
) {
    let out = if a5 >= 32 {
        src_le
    } else {
        let raw = if swapped {
            u16::from_be_bytes([pixel[0], pixel[1]])
        } else {
            u16::from_le_bytes([pixel[0], pixel[1]])
        };
        let d = u32::from(raw);
        let dp = (d | (d << 16)) & 0x07E0_F81F;
        let mixed = ((sp_a5_r + dp * inv) >> 5) & 0x07E0_F81F;
        (mixed | (mixed >> 16)) as u16
    };
    let packed = if swapped {
        out.to_be_bytes()
    } else {
        out.to_le_bytes()
    };
    pixel[0] = packed[0];
    pixel[1] = packed[1];
}

/// Exact integer square root of a `u64` clamped to `i32::MAX`, preferring 32-bit
/// arithmetic whenever the operand fits in `u32`.
#[inline]
fn isqrt_u64_to_i32(value: u64) -> i32 {
    if value <= u64::from(u32::MAX) {
        (value as u32).isqrt() as i32
    } else {
        value.isqrt().min(i32::MAX as u64) as i32
    }
}

/// Conservative integer-row span decomposition `(outer_x0, solid_x0, solid_x1, outer_x1)`
/// for [`rounded_rect_coverage`] on integer pixel row `py` (zero floats, zero allocs):
/// - Every pixel `px < outer_x0` or `px >= outer_x1` is guaranteed `rounded_rect_coverage == 0`.
/// - Every pixel `px` in `[solid_x0 .. solid_x1)` is guaranteed `rounded_rect_coverage == 1`.
/// - Only `[outer_x0 .. solid_x0)` and `[solid_x1 .. outer_x1)` (~3–5 px/side) need SDF evaluation.
#[inline]
pub(super) fn rounded_row_spans(area: Rect, r: Fixed, py: i32) -> (i32, i32, i32, i32) {
    let ax0 = area.x.floor().to_int();
    let ax1 = (area.x + area.w).ceil().to_int();
    if ax1 <= ax0 {
        return (ax0, ax0, ax0, ax0);
    }
    let rel_y = Fixed::from_int(py) - area.y;
    if r <= Fixed::ZERO || (rel_y >= r && rel_y < area.h - r) {
        return (ax0, ax0, ax1, ax1);
    }

    let cy = if rel_y < r { r } else { area.h - r };
    let dy_abs = (rel_y - cy + Fixed::HALF).to_bits().unsigned_abs();
    let dy_sq = u64::from(dy_abs) * u64::from(dy_abs);

    let has_horiz_mid = area.w > r * 2;
    let mid_left_floor = (area.x + r).floor().to_int();
    let mid_right_ceil = (area.x + area.w - r).ceil().to_int();
    let mid_left_ceil = (area.x + r).ceil().to_int();
    let mid_right_floor = (area.x + area.w - r).floor().to_int();

    let r_out_abs = (r + Fixed::ONE).to_bits().unsigned_abs();
    let r_out_sq = u64::from(r_out_abs) * u64::from(r_out_abs);
    let (outer_x0, outer_x1) = if dy_sq >= r_out_sq {
        if has_horiz_mid {
            let ox0 = mid_left_floor.clamp(ax0, ax1);
            let ox1 = mid_right_ceil.clamp(ox0, ax1);
            (ox0, ox1)
        } else {
            return (ax0, ax0, ax0, ax0);
        }
    } else {
        let out_dx_bits = isqrt_u64_to_i32(r_out_sq - dy_sq);
        let out_dx = Fixed::from_bits(out_dx_bits) + Fixed::from_int(2);
        let ox0 = (area.x + r - Fixed::HALF - out_dx)
            .floor()
            .to_int()
            .max(ax0);
        let ox1 = (area.x + area.w - r - Fixed::HALF + out_dx)
            .ceil()
            .to_int()
            .min(ax1);
        if ox1 <= ox0 {
            return (ax0, ax0, ax0, ax0);
        }
        (ox0, ox1)
    };

    const SAFETY_BITS: i32 = 512; // 2px in Q24.8
    const MIN_RAW_FOR_SOLID: i32 = 768; // guarantees `in_dx > Fixed::ONE` (> 0.5 px)
    let (solid_x0, solid_x1) = if r > Fixed::ONE {
        let r_in_abs = (r - Fixed::ONE).to_bits().unsigned_abs();
        let r_in_sq = u64::from(r_in_abs) * u64::from(r_in_abs);
        if dy_sq <= r_in_sq {
            let raw_dx = isqrt_u64_to_i32(r_in_sq - dy_sq);
            if raw_dx > MIN_RAW_FOR_SOLID {
                let in_dx = Fixed::from_bits(raw_dx - SAFETY_BITS);
                let sx0 = (area.x + r - Fixed::HALF - in_dx)
                    .ceil()
                    .to_int()
                    .clamp(outer_x0, outer_x1);
                let sx1 = ((area.x + area.w - r - Fixed::HALF + in_dx).floor().to_int() + 1)
                    .clamp(sx0, outer_x1);
                (sx0, sx1)
            } else if has_horiz_mid {
                let sx0 = mid_left_ceil.clamp(outer_x0, outer_x1);
                let sx1 = mid_right_floor.clamp(sx0, outer_x1);
                (sx0, sx1)
            } else {
                (outer_x0, outer_x0)
            }
        } else if has_horiz_mid {
            let sx0 = mid_left_ceil.clamp(outer_x0, outer_x1);
            let sx1 = mid_right_floor.clamp(sx0, outer_x1);
            (sx0, sx1)
        } else {
            (outer_x0, outer_x0)
        }
    } else if has_horiz_mid {
        let sx0 = mid_left_ceil.clamp(outer_x0, outer_x1);
        let sx1 = mid_right_floor.clamp(sx0, outer_x1);
        (sx0, sx1)
    } else {
        (outer_x0, outer_x0)
    };

    (outer_x0, solid_x0, solid_x1, outer_x1)
}

/// Exact 4×4 supersampled coverage of the rounded rectangle `[0, w] × [0, h]`
/// with corner radius `r` (`0 < r <= min(w, h) / 2`) over `[px, px+1] × [py, py+1]`.
///
/// Evaluates both the box bounds and corner circles on the same 16 subpixel
/// samples so fractional scaled pills and circles have linear subpixel AA
/// without double-attenuating `cov_x * cov_y * corner_cov` or clipping pixels
/// straddling the straight-to-arc transition lines.
#[inline]
pub(super) fn rounded_rect_pixel_coverage(
    px: Fixed,
    py: Fixed,
    w: Fixed,
    h: Fixed,
    r: Fixed,
) -> Fixed {
    if px + Fixed::ONE <= Fixed::ZERO || px >= w || py + Fixed::ONE <= Fixed::ZERO || py >= h {
        return Fixed::ZERO;
    }
    let inside_box =
        px >= Fixed::ZERO && px + Fixed::ONE <= w && py >= Fixed::ZERO && py + Fixed::ONE <= h;
    if inside_box {
        let straddles_x =
            (px < r && px + Fixed::ONE > r) || (px < w - r && px + Fixed::ONE > w - r);
        let straddles_y =
            (py < r && py + Fixed::ONE > r) || (py < h - r && py + Fixed::ONE > h - r);
        if !straddles_x && !straddles_y {
            return rounded_rect_coverage(px, py, w, h, r);
        }
    }

    let r_bits = u64::from(r.to_bits().unsigned_abs());
    let r_sq_bits = r_bits * r_bits;
    let step = Fixed::ONE / 4;
    let half_step = step / 2;
    let base_x = px + half_step;
    let base_y = py + half_step;
    let rx_hi = w - r;
    let ry_hi = h - r;
    let mut hits: i32 = 0;
    for sy in 0..4 {
        let y = base_y + step * Fixed::from_int(sy);
        if y < Fixed::ZERO || y > h {
            continue;
        }
        let dy_sq = if y < r {
            Some(crate::render::math::sq_q16_u64((y - r).to_bits()))
        } else if y > ry_hi {
            Some(crate::render::math::sq_q16_u64((y - ry_hi).to_bits()))
        } else {
            None
        };
        for sx in 0..4 {
            let x = base_x + step * Fixed::from_int(sx);
            if x < Fixed::ZERO || x > w {
                continue;
            }
            if let Some(dy2) = dy_sq {
                let dx_b = if x < r {
                    Some((x - r).to_bits())
                } else if x > rx_hi {
                    Some((x - rx_hi).to_bits())
                } else {
                    None
                };
                if let Some(dx_b) = dx_b
                    && crate::render::math::sq_q16_u64(dx_b) + dy2 > r_sq_bits
                {
                    continue;
                }
            }
            hits += 1;
        }
    }
    Fixed::from_int(hits) / 16
}

pub(super) fn rounded_rect_coverage(px: Fixed, py: Fixed, w: Fixed, h: Fixed, r: Fixed) -> Fixed {
    if r <= Fixed::ZERO {
        return Fixed::ONE;
    }

    let (cx, cy) = if px < r && py < r {
        (r, r)
    } else if px >= w - r && py < r {
        (w - r, r)
    } else if px < r && py >= h - r {
        (r, h - r)
    } else if px >= w - r && py >= h - r {
        (w - r, h - r)
    } else {
        return Fixed::ONE;
    };

    // 4×4 supersample on the AA boundary; single-sample looks flat-topped
    // because all the curvature collapses into one pixel row. Inside r-1
    // and outside r+1 short-circuit so only the ~2-px ring pays the 16
    // samples. Standard UI radii (`r <= 178.9 px`, up to 357×357 circles)
    // run in pure 32-bit `u32` (single-cycle `mull`, hoisted `dy²`); giant
    // radii fall back to `u64` Q48.16 so `r >= 2048` never overflows.
    let dx_pc_bits = (px - cx).to_bits().saturating_add(128);
    let dy_pc_bits = (py - cy).to_bits().saturating_add(128);
    let r_bits_u32 = r.to_bits() as u32;
    if r_bits_u32 <= crate::render::math::DIST_SQ_U32_MAX_RADIUS_BITS
        && dx_pc_bits.unsigned_abs() <= crate::render::math::DIST_SQ_U32_MAX_ABS as u32
        && dy_pc_bits.unsigned_abs() <= crate::render::math::DIST_SQ_U32_MAX_ABS as u32
    {
        let dist_sq = crate::render::math::dist_sq_q16_u32(dx_pc_bits, dy_pc_bits);
        let r_sq = r_bits_u32 * r_bits_u32;
        if r_bits_u32 > 256 {
            let r_inner = r_bits_u32 - 256;
            if dist_sq <= r_inner * r_inner {
                return Fixed::ONE;
            }
        }
        let r_outer = r_bits_u32 + 256;
        if dist_sq >= r_outer * r_outer {
            return Fixed::ZERO;
        }
        let mut hits: i32 = 0;
        let base_x = (px - cx).to_bits() + 32;
        let mut dy_bits = (py - cy).to_bits() + 32;
        for _ in 0..4 {
            let dy_sq = crate::render::math::sq_q16_u32(dy_bits);
            let mut dx_bits = base_x;
            for _ in 0..4 {
                if crate::render::math::sq_q16_u32(dx_bits) + dy_sq <= r_sq {
                    hits += 1;
                }
                dx_bits += 64;
            }
            dy_bits += 64;
        }
        return Fixed::from_bits(hits << 4);
    }

    let dist_sq = crate::render::math::dist_sq_q16_u64(
        (px - cx + Fixed::HALF).to_bits(),
        (py - cy + Fixed::HALF).to_bits(),
    );
    let r_bits = u64::from(r_bits_u32);
    let r_sq = r_bits * r_bits;
    if r_bits > 256 {
        let r_inner = r_bits - 256;
        if dist_sq <= r_inner * r_inner {
            return Fixed::ONE;
        }
    }
    let r_outer = r_bits + 256;
    if dist_sq >= r_outer * r_outer {
        return Fixed::ZERO;
    }
    let mut hits: i32 = 0;
    let step = Fixed::ONE / 4;
    let half_step = step / 2;
    let base_x = px - cx + half_step;
    let base_y = py - cy + half_step;
    for sy in 0..4 {
        let dy_sq =
            crate::render::math::sq_q16_u64((base_y + step * Fixed::from_int(sy)).to_bits());
        for sx in 0..4 {
            let dx_sq =
                crate::render::math::sq_q16_u64((base_x + step * Fixed::from_int(sx)).to_bits());
            if dx_sq + dy_sq <= r_sq {
                hits += 1;
            }
        }
    }
    Fixed::from_bits(hits << 4)
}

#[cfg(all(test, feature = "std"))]
#[path = "../../../../tests/unit/render/backends/sw/rect_fill/corner_check.rs"]
mod corner_check;

#[cfg(all(test, feature = "std"))]
#[path = "../../../../tests/unit/render/backends/sw/rect_fill/clip_mask_check.rs"]
mod clip_mask_check;

#[cfg(kani)]
#[path = "../../../../proofs/kani/render/backends/sw/rect_fill.rs"]
mod kani_proofs;
