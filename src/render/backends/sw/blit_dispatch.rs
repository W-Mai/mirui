use super::SwRenderer;
use super::blit_fast::{
    blit_1to1_fast, blit_2to2_fast, blit_composite_dda, blit_dda_with_quality,
    blit_rounded_source_over,
};
use crate::render::command::CompositeMode;
use crate::render::texture::{AlphaMode, ColorFormat, Texture, TexturePixels, TexturePixelsMut};
use crate::types::{Fixed, PhysicalRect, Point, Rect};

/// Determine whether `src_rect` within `src` is guaranteed fully opaque (`a == 255`
/// everywhere) for hardware `PixelBlitter` dispatch.
///
/// `Texture::alpha_mode` defaults to `AlphaMode::Opaque` even for `RGBA8888` /
/// `BGRA8888` images with transparent pixels; only alpha-less formats (`RGB565`,
/// `RGB565Swapped`, `RGB888`) or rects whose per-pixel alpha bytes are all `255`
/// are safe for opaque `copy_rect` or non-blending `scale_blit`.
#[inline]
fn effective_blitter_src_alpha(
    src: &TexturePixels<'_>,
    src_rect: PhysicalRect,
    src_alpha_mode: AlphaMode,
) -> AlphaMode {
    if src_alpha_mode == AlphaMode::Blend {
        return AlphaMode::Blend;
    }
    match src.direct_format() {
        Some(ColorFormat::RGB565 | ColorFormat::RGB565Swapped | ColorFormat::RGB888) => {
            AlphaMode::Opaque
        }
        Some(ColorFormat::RGBA8888 | ColorFormat::BGRA8888) => {
            let sx = usize::from(src_rect.x());
            let sy = usize::from(src_rect.y());
            let sw = usize::from(src_rect.width());
            let sh = usize::from(src_rect.height());
            let stride = src.stride();
            let bytes = src.bytes();
            for row in 0..sh {
                let off = (sy + row) * stride + sx * 4;
                if !super::blit_fast::row_all_opaque_rgba(&bytes[off..off + sw * 4]) {
                    return AlphaMode::Blend;
                }
            }
            AlphaMode::Opaque
        }
        None => AlphaMode::Blend,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn blit_unrounded_aligned(
    target: &mut TexturePixelsMut<'_>,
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
    fast_blend_565: bool,
) {
    if opa < 255 || clip_mask.is_some() {
        blit_dda_with_quality(
            target,
            src,
            sx0,
            sy0,
            sw,
            sh,
            dx0,
            dy0,
            dw,
            dh,
            clip_x0,
            clip_y0,
            clip_x1,
            clip_y1,
            opa,
            clip_mask,
            fast_blend_565,
        );
        return;
    }

    let sw_i = sw as i32;
    let sh_i = sh as i32;
    // 1× → format-specialized 1to1 fast path; 2× → 2to2; arbitrary → DDA.
    #[allow(clippy::if_same_then_else)]
    if dw == sw_i && dh == sh_i {
        blit_1to1_fast(
            target, src, sx0, sy0, sw, sh, dx0, dy0, clip_x0, clip_y0, clip_x1, clip_y1,
        );
    } else if dw == sw_i * 2 && dh == sh_i * 2 {
        blit_2to2_fast(
            target, src, sx0, sy0, sw, sh, dx0, dy0, clip_x0, clip_y0, clip_x1, clip_y1,
        );
    } else {
        blit_dda_with_quality(
            target,
            src,
            sx0,
            sy0,
            sw,
            sh,
            dx0,
            dy0,
            dw,
            dh,
            clip_x0,
            clip_y0,
            clip_x1,
            clip_y1,
            255,
            None,
            fast_blend_565,
        );
    }
}

impl SwRenderer<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn blit_inner(
        &mut self,
        src: &Texture,
        src_rect: &Rect,
        dst: Point,
        dst_size: Point,
        clip: &Rect,
        opa: u8,
        radius: Fixed,
        composite: CompositeMode,
    ) {
        if opa == 0 || dst_size.x <= Fixed::ZERO || dst_size.y <= Fixed::ZERO {
            return;
        }
        let Some(pixels) = self.source_pixels(src) else {
            return;
        };
        self.blit_pixels_inner(
            &pixels,
            src.alpha_mode,
            src_rect,
            dst,
            dst_size,
            clip,
            opa,
            radius,
            composite,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn blit_pixels_inner(
        &mut self,
        src: &TexturePixels<'_>,
        src_alpha_mode: AlphaMode,
        src_rect: &Rect,
        dst: Point,
        dst_size: Point,
        clip: &Rect,
        opa: u8,
        radius: Fixed,
        composite: CompositeMode,
    ) {
        let mut phys_dst = self.viewport.point_to_physical(dst);
        let mut phys_dst_size = self.viewport.point_to_physical(dst_size);
        if self.rasterizer.quality().snap_pixels {
            phys_dst = Point::new(phys_dst.x.round(), phys_dst.y.round());
            phys_dst_size = Point::new(
                phys_dst_size.x.round().max(Fixed::ONE),
                phys_dst_size.y.round().max(Fixed::ONE),
            );
        }
        phys_dst = self.local_point(phys_dst);
        let phys_clip = self.physical_draw_clip(*clip);
        let phys_radius = radius * self.viewport.scale();
        let (sx0, sy0, sx1, sy1) = src_rect.pixel_bounds();
        let (Ok(sw), Ok(sh)) = (u16::try_from(sx1 - sx0), u16::try_from(sy1 - sy0)) else {
            return;
        };
        // Negative clip x flowing through to the byte-offset math
        // (`dx0 as usize * 4`) wraps; clamp to target bounds first.
        let target_w = self.target.width as i32;
        let target_h = self.target.height as i32;
        let (raw_x0, raw_y0, raw_x1, raw_y1) = phys_clip.pixel_bounds();
        let clip_x0 = raw_x0.max(0);
        let clip_y0 = raw_y0.max(0);
        let clip_x1 = raw_x1.min(target_w);
        let clip_y1 = raw_y1.min(target_h);
        let dx0 = phys_dst.x.to_int();
        let dy0 = phys_dst.y.to_int();
        let dw = phys_dst_size.x.to_int();
        let dh = phys_dst_size.y.to_int();
        if phys_dst_size.x <= Fixed::ZERO || phys_dst_size.y <= Fixed::ZERO || sw == 0 || sh == 0 {
            return;
        }

        if opa == 0 {
            return;
        }

        let area = Rect::new(phys_dst.x, phys_dst.y, phys_dst_size.x, phys_dst_size.y);
        if self.blitter_state.has_blitter()
            && !self.scratch.has_clip_mask()
            && area.is_aligned()
            && matches!(composite, CompositeMode::SourceOver)
            && phys_radius == Fixed::ZERO
        {
            let vx0 = dx0.max(clip_x0);
            let vy0 = dy0.max(clip_y0);
            let vx1 = (dx0 + dw).min(clip_x1);
            let vy1 = (dy0 + dh).min(clip_y1);
            if vx1 <= vx0 || vy1 <= vy0 {
                return;
            }
            if sx0 >= 0
                && sy0 >= 0
                && sx0 + i32::from(sw) <= i32::from(src.width())
                && sy0 + i32::from(sh) <= i32::from(src.height())
            {
                self.blitter_state.invalidate_solid_fill();
                let Some(mut target) = super::write_pixels_raw(&mut self.target, &mut self.failure)
                else {
                    return;
                };
                let sw_i = i32::from(sw);
                let sh_i = i32::from(sh);
                let handled = if dw == sw_i && dh == sh_i {
                    let dst_origin = (vx0 as u16, vy0 as u16);
                    if let Some(crop_src) = PhysicalRect::new(
                        (sx0 + (vx0 - dx0)) as u16,
                        (sy0 + (vy0 - dy0)) as u16,
                        (vx1 - vx0) as u16,
                        (vy1 - vy0) as u16,
                    ) {
                        let eff_alpha = effective_blitter_src_alpha(src, crop_src, src_alpha_mode);
                        if opa == 255 && eff_alpha == AlphaMode::Opaque {
                            self.blitter_state
                                .try_copy_rect(&mut target, dst_origin, src, crop_src)
                                || self.blitter_state.try_blend_blit(
                                    &mut target,
                                    dst_origin,
                                    src,
                                    crop_src,
                                    opa,
                                    eff_alpha,
                                )
                        } else {
                            self.blitter_state.try_blend_blit(
                                &mut target,
                                dst_origin,
                                src,
                                crop_src,
                                opa,
                                eff_alpha,
                            )
                        }
                    } else {
                        false
                    }
                } else {
                    let rel_x = vx0 - dx0;
                    let rel_y = vy0 - dy0;
                    let vis_w = vx1 - vx0;
                    let vis_h = vy1 - vy0;
                    if let Some(dst_rect) =
                        PhysicalRect::new(vx0 as u16, vy0 as u16, vis_w as u16, vis_h as u16)
                    {
                        if rel_x == 0 && rel_y == 0 && vis_w == dw && vis_h == dh {
                            if let Some(full_src) =
                                PhysicalRect::new(sx0 as u16, sy0 as u16, sw, sh)
                            {
                                let eff_alpha =
                                    effective_blitter_src_alpha(src, full_src, src_alpha_mode);
                                self.blitter_state.try_scale_blit(
                                    &mut target,
                                    dst_rect,
                                    src,
                                    full_src,
                                    opa,
                                    eff_alpha,
                                )
                            } else {
                                false
                            }
                        } else if (rel_x * sw_i) % dw == 0
                            && (rel_y * sh_i) % dh == 0
                            && (vis_w * sw_i) % dw == 0
                            && (vis_h * sh_i) % dh == 0
                        {
                            let sub_sx = sx0 + (rel_x * sw_i) / dw;
                            let sub_sy = sy0 + (rel_y * sh_i) / dh;
                            let sub_sw = (vis_w * sw_i) / dw;
                            let sub_sh = (vis_h * sh_i) / dh;
                            if sub_sw > 0
                                && sub_sh > 0
                                && let Some(crop_src) = PhysicalRect::new(
                                    sub_sx as u16,
                                    sub_sy as u16,
                                    sub_sw as u16,
                                    sub_sh as u16,
                                )
                            {
                                let eff_alpha =
                                    effective_blitter_src_alpha(src, crop_src, src_alpha_mode);
                                self.blitter_state.try_scale_blit(
                                    &mut target,
                                    dst_rect,
                                    src,
                                    crop_src,
                                    opa,
                                    eff_alpha,
                                )
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                };
                if handled {
                    return;
                }
                self.blitter_state.sync();
                let fast_blend_565 = self.rasterizer.quality().fast_blend_565;
                blit_unrounded_aligned(
                    &mut target,
                    src,
                    sx0,
                    sy0,
                    sw,
                    sh,
                    dx0,
                    dy0,
                    dw,
                    dh,
                    clip_x0,
                    clip_y0,
                    clip_x1,
                    clip_y1,
                    opa,
                    None,
                    fast_blend_565,
                );
                return;
            }
        }

        let fast_blend_565 = self.rasterizer.quality().fast_blend_565;
        let Some(mut target) =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };
        let clip_mask = self.scratch.active_clip_mask();
        if !area.is_aligned() {
            super::blit_fractional::blit_fractional(
                &mut target,
                src,
                (sx0, sy0, i32::from(sw), i32::from(sh)),
                area,
                phys_clip,
                opa,
                phys_radius,
                composite,
                clip_mask,
            );
            return;
        }
        if matches!(composite, CompositeMode::SourceOver)
            && phys_radius > Fixed::ZERO
            && clip_mask.is_none()
        {
            blit_rounded_source_over(
                &mut target,
                src,
                sx0,
                sy0,
                sw,
                sh,
                dx0,
                dy0,
                dw,
                dh,
                clip_x0,
                clip_y0,
                clip_x1,
                clip_y1,
                opa,
                phys_radius,
                fast_blend_565,
            );
            return;
        }
        if !matches!(composite, CompositeMode::SourceOver) || phys_radius != Fixed::ZERO {
            blit_composite_dda(
                &mut target,
                src,
                sx0,
                sy0,
                sw,
                sh,
                dx0,
                dy0,
                dw,
                dh,
                clip_x0,
                clip_y0,
                clip_x1,
                clip_y1,
                opa,
                composite,
                phys_radius,
                clip_mask,
            );
            return;
        }

        blit_unrounded_aligned(
            &mut target,
            src,
            sx0,
            sy0,
            sw,
            sh,
            dx0,
            dy0,
            dw,
            dh,
            clip_x0,
            clip_y0,
            clip_x1,
            clip_y1,
            opa,
            clip_mask,
            fast_blend_565,
        );
    }
}
