use super::SwRenderer;
use super::blit_fast::{
    blit_1to1_fast, blit_2to2_fast, blit_composite_dda, blit_dda, blit_rounded_source_over,
};
use crate::render::command::CompositeMode;
use crate::render::texture::{Texture, TexturePixels, TexturePixelsMut};
use crate::types::{Fixed, Point, Rect};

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
) {
    if opa < 255 || clip_mask.is_some() {
        blit_dda(
            target, src, sx0, sy0, sw, sh, dx0, dy0, dw, dh, clip_x0, clip_y0, clip_x1, clip_y1,
            opa, clip_mask,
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
        blit_dda(
            target, src, sx0, sy0, sw, sh, dx0, dy0, dw, dh, clip_x0, clip_y0, clip_x1, clip_y1,
            255, None,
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
            &pixels, src_rect, dst, dst_size, clip, opa, radius, composite,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn blit_pixels_inner(
        &mut self,
        src: &TexturePixels<'_>,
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

        let Some(mut target) = super::write_pixels(&mut self.target, &mut self.failure) else {
            return;
        };
        let clip_mask = self.scratch.clip_stack.last().map(|m| m.alpha.as_slice());
        let area = Rect::new(phys_dst.x, phys_dst.y, phys_dst_size.x, phys_dst_size.y);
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
        );
    }
}
