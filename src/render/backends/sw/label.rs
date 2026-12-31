mod bitmap;
pub(super) mod sdf;

use super::SwRenderer;
use crate::render::font::scalar::ScalarField;
use crate::render::font::sdf::SignedDistanceField;
use crate::render::font::{Font, FontSurfaceId, GlyphKind, PositionedRaster, magnified_bitmap};
use crate::render::renderer::{RenderError, RenderFeature};
use crate::render::texture::TexturePixelsMut;
use crate::types::{Color, Fixed, Fixed64, Point, Rect, Transform, Transform3D, fixed::storage};

/// Pre-clipped glyph writers share mask lookup and source-over blending.
struct GlyphTarget<'a> {
    pixels: TexturePixelsMut<'a>,
    mask: Option<&'a [u8]>,
    width: usize,
    color: &'a Color,
    packed_565: [u8; 2],
    src_le_565: u16,
    opaque_565: bool,
    swapped_565: bool,
    fast_565: bool,
}

impl GlyphTarget<'_> {
    fn blend(&mut self, x: i32, y: i32, mut alpha: u8) {
        if alpha == 0 {
            return;
        }
        if self.opaque_565 {
            let off = y as usize * self.pixels.stride() + x as usize * 2;
            let buf = self.pixels.bytes_mut();
            if alpha == 255 {
                buf[off] = self.packed_565[0];
                buf[off + 1] = self.packed_565[1];
            } else if self.fast_565 {
                crate::render::texture::pixels::blend_565_pixel_fast_packed(
                    &mut buf[off..off + 2],
                    self.src_le_565,
                    alpha,
                    self.swapped_565,
                );
            } else {
                crate::render::texture::pixels::blend_565_pixel(
                    &mut buf[off..off + 2],
                    self.color,
                    alpha,
                    self.swapped_565,
                );
            }
            return;
        }
        if let Some(mask) = self.mask {
            alpha = scale_opacity(alpha, mask[y as usize * self.width + x as usize]);
        }
        if alpha != 0 {
            self.pixels.blend_pixel_int(x, y, self.color, alpha);
        }
    }

    fn fill_row_span(&mut self, xs: core::ops::Range<i32>, y: i32, alpha: u8) {
        if alpha == 0 || xs.is_empty() {
            return;
        }
        if self.opaque_565 {
            let stride = self.pixels.stride();
            let start = y as usize * stride + xs.start as usize * 2;
            let end = y as usize * stride + xs.end as usize * 2;
            let slice = &mut self.pixels.bytes_mut()[start..end];
            if alpha == 255 {
                crate::render::texture::pixels::fill_565_opaque_span(slice, self.packed_565);
            } else if self.fast_565 {
                crate::render::texture::pixels::blend_565_span_fast(
                    slice,
                    self.color,
                    alpha,
                    self.swapped_565,
                );
            } else {
                crate::render::texture::pixels::blend_565_span(
                    slice,
                    self.color,
                    alpha,
                    self.swapped_565,
                );
            }
            return;
        }
        if self.mask.is_none() {
            let format = self.pixels.format();
            let alpha_mode = self.pixels.alpha_mode();
            let bpp = format.bytes_per_pixel();
            let stride = self.pixels.stride();
            let start = y as usize * stride + xs.start as usize * bpp;
            let end = y as usize * stride + xs.end as usize * bpp;
            format.blend_solid_span(
                &mut self.pixels.bytes_mut()[start..end],
                self.color,
                alpha,
                alpha_mode,
            );
            return;
        }
        for px in xs {
            self.blend(px, y, alpha);
        }
    }

    fn fill_rect(&mut self, xs: core::ops::Range<i32>, ys: core::ops::Range<i32>, alpha: u8) {
        if alpha == 0 || xs.is_empty() || ys.is_empty() {
            return;
        }
        for py in ys {
            self.fill_row_span(xs.clone(), py, alpha);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct RasterInverse {
    m00: Fixed64,
    m01: Fixed64,
    tx: Fixed64,
    m10: Fixed64,
    m11: Fixed64,
    ty: Fixed64,
}

impl RasterInverse {
    fn new(transform: &Transform) -> Option<Self> {
        let m00 = Fixed64::from(transform.m00);
        let m01 = Fixed64::from(transform.m01);
        let tx = Fixed64::from(transform.tx);
        let m10 = Fixed64::from(transform.m10);
        let m11 = Fixed64::from(transform.m11);
        let ty = Fixed64::from(transform.ty);
        let determinant = m00 * m11 - m01 * m10;
        if determinant.is_zero() {
            return None;
        }
        let inverse_determinant = Fixed64::ONE / determinant;
        Some(Self {
            m00: m11 * inverse_determinant,
            m01: -m01 * inverse_determinant,
            tx: (m01 * ty - m11 * tx) * inverse_determinant,
            m10: -m10 * inverse_determinant,
            m11: m00 * inverse_determinant,
            ty: (m10 * tx - m00 * ty) * inverse_determinant,
        })
    }

    fn apply(self, x: Fixed64, y: Fixed64) -> (Fixed64, Fixed64) {
        (
            self.m00 * x + self.m01 * y + self.tx,
            self.m10 * x + self.m11 * y + self.ty,
        )
    }
}

pub(super) struct TransformedRun<'a> {
    pub(super) pos: &'a Point,
    pub(super) glyphs: &'a [textflow::shaping::PositionedGlyph],
    pub(super) font: &'a Font,
    pub(super) transform: &'a Transform,
    pub(super) clip: Rect,
    pub(super) color: &'a Color,
    pub(super) opacity: u8,
}

pub(super) struct PosedRun<'a> {
    pub(super) pos: &'a Point,
    pub(super) glyphs: &'a [textflow::shaping::PositionedGlyph],
    pub(super) frames: &'a [textflow::placement::GlyphFrame],
    pub(super) font: &'a Font,
    pub(super) transform: &'a Transform,
    pub(super) clip: Rect,
    pub(super) color: &'a Color,
    pub(super) opacity: u8,
}

pub(super) struct ProjectiveRun<'a> {
    pub(super) pos: &'a Point,
    pub(super) glyphs: &'a [textflow::shaping::PositionedGlyph],
    pub(super) font: &'a Font,
    pub(super) transform: &'a Transform3D,
    pub(super) clip: Rect,
    pub(super) color: &'a Color,
    pub(super) opacity: u8,
}

pub(super) struct ProjectivePosedRun<'a> {
    pub(super) pos: &'a Point,
    pub(super) glyphs: &'a [textflow::shaping::PositionedGlyph],
    pub(super) frames: &'a [textflow::placement::GlyphFrame],
    pub(super) font: &'a Font,
    pub(super) command_transform: &'a Transform,
    pub(super) projective_transform: &'a Transform3D,
    pub(super) clip: Rect,
    pub(super) color: &'a Color,
    pub(super) opacity: u8,
}

impl<'a> GlyphTarget<'a> {
    #[inline]
    fn new(
        width: usize,
        pixels: TexturePixelsMut<'a>,
        mask: Option<&'a [u8]>,
        color: &'a Color,
        fast_565: bool,
    ) -> Self {
        let format = pixels.format();
        let swapped_565 = format == crate::render::texture::ColorFormat::RGB565Swapped;
        let is_565 = swapped_565 || format == crate::render::texture::ColorFormat::RGB565;
        let opaque_565 = mask.is_none()
            && is_565
            && pixels.alpha_mode() == crate::render::texture::AlphaMode::Opaque;
        let (packed_565, src_le_565) = if is_565 {
            let src_le = crate::render::math::rgb565_pack(color.r, color.g, color.b);
            let packed = if swapped_565 {
                src_le.to_be_bytes()
            } else {
                src_le.to_le_bytes()
            };
            (packed, src_le)
        } else {
            ([0, 0], 0)
        };
        Self {
            width,
            pixels,
            mask,
            color,
            packed_565,
            src_le_565,
            opaque_565,
            swapped_565,
            fast_565,
        }
    }
}

impl SwRenderer<'_> {
    fn glyph_target<'a>(&'a mut self, color: &'a Color) -> Option<GlyphTarget<'a>> {
        let width = usize::from(self.target.width);
        let pixels =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)?;
        let mask = self.scratch.active_clip_mask();
        let fast_565 = self.rasterizer.quality().fast_blend_565;
        Some(GlyphTarget::new(width, pixels, mask, color, fast_565))
    }

    pub(super) fn draw_glyph_run_inner(
        &mut self,
        pos: &Point,
        glyphs: &[textflow::shaping::PositionedGlyph],
        font: &Font,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        use ::mirx::font::FontRepresentationKind::{Coverage, SignedDistance};

        if glyphs.is_empty() || opa == 0 {
            return;
        }
        let pos = self.local_point(self.viewport.point_to_physical(*pos));
        let bounds = self.physical_draw_clip(*clip).pixel_bounds();
        let mut skip = 0usize;
        if let Some(sdf_ops) = self.rasterizer.sdf_font
            && self.scratch.sdf_cache.is_some()
        {
            match (sdf_ops.draw_sdf_run)(self, pos, glyphs, font, bounds, color, opa) {
                None => return,
                Some(done) => skip = done,
            }
        }
        let mut seen = 0usize;
        font.visit_positioned_rasters(
            pos,
            glyphs,
            self.viewport.scale(),
            font.size,
            |PositionedRaster {
                 surface_id,
                 samples,
                 stride,
                 region,
                 kind,
                 origin,
                 texel,
             }| {
                if seen < skip {
                    seen += 1;
                    return true;
                }
                match kind {
                    Coverage { bits } if texel == Fixed::ONE => {
                        self.blit_coverage_region(
                            samples,
                            stride,
                            region,
                            bits,
                            origin.x.to_int(),
                            origin.y.to_int(),
                            region.width().min(u32::from(u16::MAX)) as u16,
                            region.height().min(u32::from(u16::MAX)) as u16,
                            bounds,
                            color,
                            opa,
                        );
                    }
                    Coverage { bits } => {
                        if let Some(field) = ScalarField::new(samples, stride, region, bits) {
                            self.blit_scaled_coverage(field, origin, texel, bounds, color, opa);
                        }
                    }
                    SignedDistance { bits, spread } => {
                        let Some(sdf_ops) = self.rasterizer.sdf_font else {
                            self.failure
                                .get_or_insert(RenderError::Unsupported(RenderFeature::SdfFont));
                            return false;
                        };
                        (sdf_ops.blit_scaled_sdf)(
                            self, surface_id, samples, stride, region, bits, spread, origin, texel,
                            bounds, color, opa,
                        );
                    }
                    _ => {}
                }
                true
            },
        );
    }

    pub(super) fn draw_glyph_run_transformed_inner(&mut self, run: TransformedRun<'_>) {
        if run.opacity == 0 {
            return;
        }
        let (Some(first), Some(inverse)) = (run.glyphs.first(), RasterInverse::new(run.transform))
        else {
            return;
        };
        let requested_size = run.font.size.max(1);
        let output_ppem =
            crate::render::font::output_ppem(requested_size, run.transform.raster_scale());
        let metrics = run.font.metrics(requested_size);
        for positioned in run.glyphs {
            let Some(dx) = positioned
                .origin
                .x
                .checked_sub(first.origin.x)
                .and_then(|value| value.checked_add(positioned.offset.x))
            else {
                continue;
            };
            let Some(dy) = positioned
                .origin
                .y
                .checked_sub(first.origin.y)
                .and_then(|value| value.checked_add(positioned.offset.y))
            else {
                continue;
            };
            let x = run.pos.x + crate::types::fixed::from_textflow(dx);
            let baseline = run.pos.y + metrics.ascender + crate::types::fixed::from_textflow(dy);
            let mut abort = false;
            run.font.with_glyph_by_id_for_output(
                positioned.glyph_id(),
                requested_size,
                output_ppem,
                |glyph| match glyph.kind {
                    GlyphKind::Raster {
                        samples,
                        stride,
                        region,
                        representation,
                        bearing_x,
                        bearing_y,
                    } => {
                        if region.width() == 0 || region.height() == 0 {
                            return;
                        }
                        let scale = Fixed::from_int(i32::from(requested_size))
                            / Fixed::from_int(i32::from(representation.design_ppem().max(1)));
                        let rect = Rect {
                            x: x + bearing_x,
                            y: baseline - bearing_y,
                            w: Fixed::from_int(region.width() as i32) * scale,
                            h: Fixed::from_int(region.height() as i32) * scale,
                        };
                        match representation.kind() {
                            mirx::font::FontRepresentationKind::Coverage { bits } => {
                                if let Some(field) = ScalarField::new(samples, stride, region, bits)
                                {
                                    self.blit_transformed_coverage(
                                        field,
                                        rect,
                                        run.transform,
                                        &inverse,
                                        run.clip,
                                        run.color,
                                        run.opacity,
                                    );
                                }
                            }
                            mirx::font::FontRepresentationKind::SignedDistance { bits, spread } => {
                                let Some(sdf_ops) = self.rasterizer.sdf_font else {
                                    self.failure.get_or_insert(RenderError::Unsupported(
                                        RenderFeature::SdfFont,
                                    ));
                                    abort = true;
                                    return;
                                };
                                (sdf_ops.blit_transformed_sdf)(
                                    self,
                                    samples,
                                    stride,
                                    region,
                                    bits,
                                    spread,
                                    rect,
                                    run.transform,
                                    &inverse,
                                    run.clip,
                                    run.color,
                                    run.opacity,
                                );
                            }
                            _ => {}
                        }
                    }
                },
            );
            if abort {
                return;
            }
        }
    }

    pub(super) fn draw_posed_glyph_run_inner(&mut self, run: PosedRun<'_>) {
        if run.opacity == 0 {
            return;
        }
        let requested_size = run.font.size.max(1);
        let output_ppem =
            crate::render::font::output_ppem(requested_size, run.transform.raster_scale());
        for (positioned, frame) in run.glyphs.iter().zip(run.frames) {
            let mut abort = false;
            run.font.with_raster_for_output(
                positioned.glyph_id(),
                requested_size,
                output_ppem,
                |raster| {
                    let Some(quad) =
                        raster.posed_quad(*run.pos, *frame, requested_size, *run.transform)
                    else {
                        return;
                    };
                    if quad
                        .transform
                        .apply_rect_bbox(quad.rect)
                        .intersect(&run.clip)
                        .and_then(|area| area.intersect(&self.global_target_rect()))
                        .is_none()
                    {
                        return;
                    }
                    let Some(region) = raster.region else {
                        return;
                    };
                    if run.transform.is_identity()
                        && raster.representation.design_ppem() == requested_size
                        && let mirx::font::FontRepresentationKind::Coverage { bits } =
                            raster.representation.kind()
                        && let Some(field) = ScalarField::new(
                            raster.surface.samples(),
                            raster.surface.stride(),
                            region,
                            bits,
                        )
                    {
                        self.blit_posed_coverage_glyph(
                            field,
                            quad.rect,
                            Point {
                                x: quad.transform.tx,
                                y: quad.transform.ty,
                            },
                            Point {
                                x: quad.transform.m00,
                                y: quad.transform.m10,
                            },
                            run.clip,
                            run.color,
                            run.opacity,
                        );
                        return;
                    }
                    let Some(inverse) = RasterInverse::new(&quad.transform) else {
                        return;
                    };
                    match raster.representation.kind() {
                        mirx::font::FontRepresentationKind::Coverage { bits } => {
                            if let Some(field) = ScalarField::new(
                                raster.surface.samples(),
                                raster.surface.stride(),
                                region,
                                bits,
                            ) {
                                self.blit_transformed_coverage(
                                    field,
                                    quad.rect,
                                    &quad.transform,
                                    &inverse,
                                    run.clip,
                                    run.color,
                                    run.opacity,
                                );
                            }
                        }
                        mirx::font::FontRepresentationKind::SignedDistance { bits, spread } => {
                            let Some(sdf_ops) = self.rasterizer.sdf_font else {
                                self.failure.get_or_insert(RenderError::Unsupported(
                                    RenderFeature::SdfFont,
                                ));
                                abort = true;
                                return;
                            };
                            (sdf_ops.blit_transformed_sdf)(
                                self,
                                raster.surface.samples(),
                                raster.surface.stride(),
                                region,
                                bits,
                                spread,
                                quad.rect,
                                &quad.transform,
                                &inverse,
                                run.clip,
                                run.color,
                                run.opacity,
                            );
                        }
                        _ => {}
                    }
                },
            );
            if abort {
                return;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_posed_coverage_glyph(
        &mut self,
        field: ScalarField<'_>,
        logical_rect: Rect,
        origin: Point,
        tangent: Point,
        clip: Rect,
        color: &Color,
        opacity: u8,
    ) {
        let origin = self.local_point(origin);
        let clip = self.local_rect(clip);
        let transform = Transform {
            m00: tangent.x,
            m01: -tangent.y,
            tx: origin.x,
            m10: tangent.y,
            m11: tangent.x,
            ty: origin.y,
        };
        let Some(draw_area) = transform
            .apply_rect_bbox(logical_rect)
            .intersect(&clip)
            .and_then(|area| {
                area.intersect(&Rect::new(0, 0, self.target.width, self.target.height))
            })
        else {
            return;
        };
        let clip_bounds = draw_area.pixel_bounds();
        let target_width = self.target.width as usize;
        let clip_mask = self.scratch.active_clip_mask();
        let local_x = logical_rect.x + Fixed::HALF;
        let Some(mut target) =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };
        for row in 0..field.height() {
            let local_y = logical_rect.y + Fixed::from_int(row as i32) + Fixed::HALF;
            let mut screen_x = origin.x + tangent.x * local_x - tangent.y * local_y;
            let mut screen_y = origin.y + tangent.y * local_x + tangent.x * local_y;
            for col in 0..field.width() {
                let coverage = field.alpha(col, row);
                if coverage != 0 {
                    splat_coverage_pixel(
                        &mut target,
                        screen_x - Fixed::HALF,
                        screen_y - Fixed::HALF,
                        clip_bounds,
                        target_width,
                        clip_mask,
                        color,
                        scale_opacity(opacity, coverage),
                    );
                }
                screen_x += tangent.x;
                screen_y += tangent.y;
            }
        }
    }

    pub(super) fn draw_glyph_run_projective_inner(&mut self, run: ProjectiveRun<'_>) {
        let (Some(first), Some(inverse)) = (run.glyphs.first(), run.transform.inverse()) else {
            return;
        };
        let requested_size = run.font.size.max(1);
        let output_ppem = crate::render::font::output_ppem(
            requested_size,
            run.transform.raster_scale_at(*run.pos),
        );
        let metrics = run.font.metrics(requested_size);
        for positioned in run.glyphs {
            let Some(dx) = positioned
                .origin
                .x
                .checked_sub(first.origin.x)
                .and_then(|value| value.checked_add(positioned.offset.x))
            else {
                continue;
            };
            let Some(dy) = positioned
                .origin
                .y
                .checked_sub(first.origin.y)
                .and_then(|value| value.checked_add(positioned.offset.y))
            else {
                continue;
            };
            let x = run.pos.x + crate::types::fixed::from_textflow(dx);
            let baseline = run.pos.y + metrics.ascender + crate::types::fixed::from_textflow(dy);
            let mut abort = false;
            run.font.with_glyph_by_id_for_output(
                positioned.glyph_id(),
                requested_size,
                output_ppem,
                |glyph| match glyph.kind {
                    GlyphKind::Raster {
                        samples,
                        stride,
                        region,
                        representation,
                        bearing_x,
                        bearing_y,
                    } => {
                        if region.width() == 0 || region.height() == 0 {
                            return;
                        }
                        let scale = Fixed::from_int(i32::from(requested_size))
                            / Fixed::from_int(i32::from(representation.design_ppem().max(1)));
                        let rect = Rect {
                            x: x + bearing_x,
                            y: baseline - bearing_y,
                            w: Fixed::from_int(region.width() as i32) * scale,
                            h: Fixed::from_int(region.height() as i32) * scale,
                        };
                        match representation.kind() {
                            mirx::font::FontRepresentationKind::Coverage { bits } => {
                                if let Some(field) = ScalarField::new(samples, stride, region, bits)
                                {
                                    self.blit_projective_coverage(
                                        field,
                                        rect,
                                        run.transform,
                                        &inverse,
                                        run.clip,
                                        run.color,
                                        run.opacity,
                                    );
                                }
                            }
                            mirx::font::FontRepresentationKind::SignedDistance { bits, spread } => {
                                if self.rasterizer.sdf_font.is_none() {
                                    self.failure.get_or_insert(RenderError::Unsupported(
                                        RenderFeature::SdfFont,
                                    ));
                                    abort = true;
                                    return;
                                }
                                if let Some(field) =
                                    SignedDistanceField::new(samples, stride, region, bits, spread)
                                {
                                    self.blit_projective_sdf(
                                        field,
                                        rect,
                                        run.transform,
                                        &inverse,
                                        run.clip,
                                        run.color,
                                        run.opacity,
                                    );
                                }
                            }
                            _ => {}
                        }
                    }
                },
            );
            if abort {
                return;
            }
        }
    }

    pub(super) fn draw_posed_glyph_run_projective_inner(&mut self, run: ProjectivePosedRun<'_>) {
        let requested_size = run.font.size.max(1);
        for (positioned, frame) in run.glyphs.iter().zip(run.frames) {
            let output_ppem = crate::render::font::output_ppem(
                requested_size,
                run.projective_transform.raster_scale_at(*run.pos),
            );
            let mut abort = false;
            run.font.with_raster_for_output(
                positioned.glyph_id(),
                requested_size,
                output_ppem,
                |raster| {
                    let Some(quad) =
                        raster.posed_quad(*run.pos, *frame, requested_size, *run.command_transform)
                    else {
                        return;
                    };
                    let combined = run
                        .projective_transform
                        .compose(&Transform3D::from_affine(quad.transform));
                    let Some(inverse) = combined.inverse() else {
                        return;
                    };
                    let Some(region) = raster.region else {
                        return;
                    };
                    match raster.representation.kind() {
                        mirx::font::FontRepresentationKind::Coverage { bits } => {
                            if let Some(field) = ScalarField::new(
                                raster.surface.samples(),
                                raster.surface.stride(),
                                region,
                                bits,
                            ) {
                                self.blit_projective_coverage(
                                    field,
                                    quad.rect,
                                    &combined,
                                    &inverse,
                                    run.clip,
                                    run.color,
                                    run.opacity,
                                );
                            }
                        }
                        mirx::font::FontRepresentationKind::SignedDistance { bits, spread } => {
                            if self.rasterizer.sdf_font.is_none() {
                                self.failure.get_or_insert(RenderError::Unsupported(
                                    RenderFeature::SdfFont,
                                ));
                                abort = true;
                                return;
                            }
                            if let Some(field) = SignedDistanceField::new(
                                raster.surface.samples(),
                                raster.surface.stride(),
                                region,
                                bits,
                                spread,
                            ) {
                                self.blit_projective_sdf(
                                    field,
                                    quad.rect,
                                    &combined,
                                    &inverse,
                                    run.clip,
                                    run.color,
                                    run.opacity,
                                );
                            }
                        }
                        _ => {}
                    }
                },
            );
            if abort {
                return;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_projective_coverage(
        &mut self,
        field: ScalarField<'_>,
        logical_rect: Rect,
        physical_transform: &Transform3D,
        inverse: &Transform3D,
        physical_clip: Rect,
        color: &Color,
        opa: u8,
    ) {
        if logical_rect.w <= Fixed::ZERO || logical_rect.h <= Fixed::ZERO {
            return;
        }
        let Some(draw_area) = physical_transform
            .apply_rect(logical_rect)
            .map(|quad| Rect::bounding_quad(&quad))
            .and_then(|area| area.intersect(&physical_clip))
            .and_then(|area| area.intersect(&self.global_target_rect()))
        else {
            return;
        };
        let (ox, oy) = (
            i32::from(self.target_origin.0),
            i32::from(self.target_origin.1),
        );
        let source_scale_x = Fixed::from_int(field.width() as i32) / logical_rect.w;
        let source_scale_y = Fixed::from_int(field.height() as i32) / logical_rect.h;
        let (x0, y0, x1, y1) = draw_area.pixel_bounds();
        let target_width = self.target.width as usize;
        let clip_mask = self.scratch.active_clip_mask();
        let Some(mut target) =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };
        for py in y0..y1 {
            let local_y = py - oy;
            let mask_row = local_y as usize * target_width;
            for px in x0..x1 {
                let screen = Point {
                    x: Fixed::from_int(px) + Fixed::HALF,
                    y: Fixed::from_int(py) + Fixed::HALF,
                };
                let Some(logical) = inverse.apply_point(screen) else {
                    continue;
                };
                let u = logical.x - logical_rect.x;
                let v = logical.y - logical_rect.y;
                if u < Fixed::ZERO || v < Fixed::ZERO || u >= logical_rect.w || v >= logical_rect.h
                {
                    continue;
                }
                let sx = u * source_scale_x - Fixed::HALF;
                let sy = v * source_scale_y - Fixed::HALF;
                let coverage = field.sample_bilinear(sx, sy);
                if coverage <= Fixed::ZERO {
                    continue;
                }
                let mut alpha = (coverage * Fixed::from_int(i32::from(opa)))
                    .to_int()
                    .clamp(0, 255) as u8;
                let local_x = px - ox;
                if let Some(mask) = clip_mask {
                    alpha = ((u16::from(alpha) * u16::from(mask[mask_row + local_x as usize])
                        + 127)
                        / 255) as u8;
                }
                if alpha != 0 {
                    target.blend_pixel_int(local_x, local_y, color, alpha);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_projective_sdf(
        &mut self,
        field: SignedDistanceField<'_>,
        logical_rect: Rect,
        physical_transform: &Transform3D,
        inverse: &Transform3D,
        physical_clip: Rect,
        color: &Color,
        opa: u8,
    ) {
        if logical_rect.w <= Fixed::ZERO || logical_rect.h <= Fixed::ZERO {
            return;
        }
        let Some(draw_area) = physical_transform
            .apply_rect(logical_rect)
            .map(|quad| Rect::bounding_quad(&quad))
            .and_then(|area| area.intersect(&physical_clip))
            .and_then(|area| area.intersect(&self.global_target_rect()))
        else {
            return;
        };
        let (ox, oy) = (
            i32::from(self.target_origin.0),
            i32::from(self.target_origin.1),
        );
        let source_scale_x = Fixed::from_int(field.width() as i32) / logical_rect.w;
        let source_scale_y = Fixed::from_int(field.height() as i32) / logical_rect.h;
        let (x0, y0, x1, y1) = draw_area.pixel_bounds();
        let target_width = self.target.width as usize;
        let clip_mask = self.scratch.active_clip_mask();
        let Some(mut target) =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };
        for py in y0..y1 {
            let local_y = py - oy;
            let mask_row = local_y as usize * target_width;
            for px in x0..x1 {
                let screen = Point {
                    x: Fixed::from_int(px) + Fixed::HALF,
                    y: Fixed::from_int(py) + Fixed::HALF,
                };
                let Some(logical) = inverse.apply_point(screen) else {
                    continue;
                };
                let u = logical.x - logical_rect.x;
                let v = logical.y - logical_rect.y;
                if u < Fixed::ZERO || v < Fixed::ZERO || u >= logical_rect.w || v >= logical_rect.h
                {
                    continue;
                }
                let sx = u * source_scale_x - Fixed::HALF;
                let sy = v * source_scale_y - Fixed::HALF;
                let (distance, gradient_x, gradient_y) = field.sample_with_gradient(sx, sy);
                let Some(logical_x) = inverse.apply_point(Point {
                    x: screen.x + Fixed::ONE,
                    y: screen.y,
                }) else {
                    continue;
                };
                let Some(logical_y) = inverse.apply_point(Point {
                    x: screen.x,
                    y: screen.y + Fixed::ONE,
                }) else {
                    continue;
                };
                let source_dx_x = (logical_x.x - logical.x) * source_scale_x;
                let source_dx_y = (logical_x.y - logical.y) * source_scale_y;
                let source_dy_x = (logical_y.x - logical.x) * source_scale_x;
                let source_dy_y = (logical_y.y - logical.y) * source_scale_y;
                let screen_x = gradient_x * source_dx_x + gradient_y * source_dx_y;
                let screen_y = gradient_x * source_dy_x + gradient_y * source_dy_y;
                let edge_half = ((screen_x * screen_x + screen_y * screen_y).sqrt() / 2)
                    .max(Fixed::from_ratio(1, 256));
                let coverage = ((distance + edge_half) / (edge_half * 2))
                    .max(Fixed::ZERO)
                    .min(Fixed::ONE);
                if coverage <= Fixed::ZERO {
                    continue;
                }
                let mut alpha = (coverage * Fixed::from_int(i32::from(opa)))
                    .to_int()
                    .clamp(0, 255) as u8;
                let local_x = px - ox;
                if let Some(mask) = clip_mask {
                    alpha = ((u16::from(alpha) * u16::from(mask[mask_row + local_x as usize])
                        + 127)
                        / 255) as u8;
                }
                if alpha != 0 {
                    target.blend_pixel_int(local_x, local_y, color, alpha);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_transformed_coverage(
        &mut self,
        field: ScalarField<'_>,
        logical_rect: Rect,
        physical_transform: &Transform,
        inverse: &RasterInverse,
        physical_clip: Rect,
        color: &Color,
        opa: u8,
    ) {
        if logical_rect.w <= Fixed::ZERO || logical_rect.h <= Fixed::ZERO {
            return;
        }
        let bbox = physical_transform.apply_rect_bbox(logical_rect);
        let (bbox_x0, _, _, _) = bbox.pixel_bounds();
        let Some(draw_area) = bbox
            .intersect(&physical_clip)
            .and_then(|area| area.intersect(&self.global_target_rect()))
        else {
            return;
        };
        let (ox, oy) = (
            i32::from(self.target_origin.0),
            i32::from(self.target_origin.1),
        );
        let (source_width, source_height) = (field.width(), field.height());
        let source_scale_x =
            Fixed64::from_int(i64::from(source_width)) / Fixed64::from(logical_rect.w);
        let source_scale_y =
            Fixed64::from_int(i64::from(source_height)) / Fixed64::from(logical_rect.h);
        let source_dx_x = inverse.m00 * source_scale_x;
        let source_dx_y = inverse.m10 * source_scale_y;
        let logical_x = Fixed64::from(logical_rect.x);
        let logical_y = Fixed64::from(logical_rect.y);
        let source_w = Fixed64::from_int(i64::from(source_width));
        let source_h = Fixed64::from_int(i64::from(source_height));
        let half = Fixed64::from_ratio(1, 2);
        let (x0, y0, x1, y1) = draw_area.pixel_bounds();
        let x_skip = Fixed64::from_int(i64::from(x0) - i64::from(bbox_x0));
        let skip_x = x_skip.mul_wide(source_dx_x);
        let skip_y = x_skip.mul_wide(source_dx_y);
        let target_width = self.target.width as usize;
        let clip_mask = self.scratch.active_clip_mask();
        let Some(mut target) =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };
        for py in y0..y1 {
            let local_y = py - oy;
            let mask_row = local_y as usize * target_width;
            let (sample_x, sample_y) = inverse.apply(
                Fixed64::from_int(i64::from(bbox_x0)) + half,
                Fixed64::from_int(i64::from(py)) + half,
            );
            let mut source_x = (sample_x - logical_x) * source_scale_x + skip_x;
            let mut source_y = (sample_y - logical_y) * source_scale_y + skip_y;
            for px in x0..x1 {
                let u = source_x;
                let v = source_y;
                source_x += source_dx_x;
                source_y += source_dx_y;
                if u < Fixed64::ZERO || v < Fixed64::ZERO || u >= source_w || v >= source_h {
                    continue;
                }
                let sx = (u - half).to_fixed();
                let sy = (v - half).to_fixed();
                let coverage = field.sample_bilinear(sx, sy);
                if coverage <= Fixed::ZERO {
                    continue;
                }
                let mut alpha = (coverage * Fixed::from_int(i32::from(opa)))
                    .to_int()
                    .clamp(0, 255) as u8;
                let local_x = px - ox;
                if let Some(mask) = clip_mask {
                    alpha = ((u16::from(alpha) * u16::from(mask[mask_row + local_x as usize])
                        + 127)
                        / 255) as u8;
                }
                if alpha != 0 {
                    target.blend_pixel_int(local_x, local_y, color, alpha);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn blit_transformed_sdf(
        &mut self,
        samples: &[u8],
        stride: u32,
        region: mirx::image::Region,
        bits: u8,
        spread: u16,
        logical_rect: Rect,
        physical_transform: &Transform,
        inverse: &RasterInverse,
        physical_clip: Rect,
        color: &Color,
        opa: u8,
    ) {
        if let Some(field) = SignedDistanceField::new(samples, stride, region, bits, spread) {
            self.blit_transformed_sdf_field(
                field,
                logical_rect,
                physical_transform,
                inverse,
                physical_clip,
                color,
                opa,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_transformed_sdf_field(
        &mut self,
        field: SignedDistanceField<'_>,
        logical_rect: Rect,
        physical_transform: &Transform,
        inverse: &RasterInverse,
        physical_clip: Rect,
        color: &Color,
        opa: u8,
    ) {
        if logical_rect.w <= Fixed::ZERO || logical_rect.h <= Fixed::ZERO {
            return;
        }
        let bbox = physical_transform.apply_rect_bbox(logical_rect);
        let (bbox_x0, _, _, _) = bbox.pixel_bounds();
        let Some(draw_area) = bbox
            .intersect(&physical_clip)
            .and_then(|area| area.intersect(&self.global_target_rect()))
        else {
            return;
        };
        let (ox, oy) = (
            i32::from(self.target_origin.0),
            i32::from(self.target_origin.1),
        );
        let (source_width, source_height) = (field.width(), field.height());
        let source_scale_x =
            Fixed64::from_int(i64::from(source_width)) / Fixed64::from(logical_rect.w);
        let source_scale_y =
            Fixed64::from_int(i64::from(source_height)) / Fixed64::from(logical_rect.h);
        let source_dx_x = inverse.m00 * source_scale_x;
        let source_dx_y = inverse.m10 * source_scale_y;
        let source_dy_x = inverse.m01 * source_scale_x;
        let source_dy_y = inverse.m11 * source_scale_y;
        let source_dx_x_fixed = source_dx_x.to_fixed();
        let source_dx_y_fixed = source_dx_y.to_fixed();
        let source_dy_x_fixed = source_dy_x.to_fixed();
        let source_dy_y_fixed = source_dy_y.to_fixed();
        let logical_x = Fixed64::from(logical_rect.x);
        let logical_y = Fixed64::from(logical_rect.y);
        let source_w = Fixed64::from_int(i64::from(source_width));
        let source_h = Fixed64::from_int(i64::from(source_height));
        let half = Fixed64::from_ratio(1, 2);
        let (x0, y0, x1, y1) = draw_area.pixel_bounds();
        let x_skip = Fixed64::from_int(i64::from(x0) - i64::from(bbox_x0));
        let skip_x = x_skip.mul_wide(source_dx_x);
        let skip_y = x_skip.mul_wide(source_dx_y);
        let target_width = self.target.width as usize;
        let clip_mask = self.scratch.active_clip_mask();
        let Some(mut target) =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };
        for py in y0..y1 {
            let local_y = py - oy;
            let mask_row = local_y as usize * target_width;
            let (sample_x, sample_y) = inverse.apply(
                Fixed64::from_int(i64::from(bbox_x0)) + half,
                Fixed64::from_int(i64::from(py)) + half,
            );
            let mut source_x = (sample_x - logical_x) * source_scale_x + skip_x;
            let mut source_y = (sample_y - logical_y) * source_scale_y + skip_y;
            for px in x0..x1 {
                let u = source_x;
                let v = source_y;
                source_x += source_dx_x;
                source_y += source_dx_y;
                if u < Fixed64::ZERO || v < Fixed64::ZERO || u >= source_w || v >= source_h {
                    continue;
                }
                let sx = (u - half).to_fixed();
                let sy = (v - half).to_fixed();
                let (distance, gradient_x, gradient_y) = field.sample_with_gradient(sx, sy);
                let screen_x = gradient_x * source_dx_x_fixed + gradient_y * source_dx_y_fixed;
                let screen_y = gradient_x * source_dy_x_fixed + gradient_y * source_dy_y_fixed;
                let edge_half = ((screen_x * screen_x + screen_y * screen_y).sqrt() / 2)
                    .max(Fixed::from_ratio(1, 256));
                let coverage = ((distance + edge_half) / (edge_half * 2))
                    .max(Fixed::ZERO)
                    .min(Fixed::ONE);
                if coverage <= Fixed::ZERO {
                    continue;
                }
                let mut alpha = (coverage * Fixed::from_int(i32::from(opa)))
                    .to_int()
                    .clamp(0, 255) as u8;
                let local_x = px - ox;
                if let Some(mask) = clip_mask {
                    alpha = ((u16::from(alpha) * u16::from(mask[mask_row + local_x as usize])
                        + 127)
                        / 255) as u8;
                }
                if alpha != 0 {
                    target.blend_pixel_int(local_x, local_y, color, alpha);
                }
            }
        }
    }

    /// Paints a scaled bitmap glyph. Each target pixel samples the raster at
    /// its exact position, so a scaled glyph keeps the width and spacing the
    /// layout gave it instead of growing to whole pixels. `origin` is the
    /// raster's top left in physical pixels and `texel` the physical size of
    /// one source sample.
    // Keep the sampling loops out of the run iterator and the native blit path.
    #[inline]
    fn blit_scaled_coverage(
        &mut self,
        field: ScalarField<'_>,
        origin: Point,
        texel: Fixed,
        bounds: (i32, i32, i32, i32),
        color: &Color,
        opa: u8,
    ) {
        if texel <= Fixed::ZERO || opa == 0 {
            return;
        }
        if magnified_bitmap(field.bits(), texel) {
            self.magnify_bitmap(&field, origin, texel, bounds, color, opa);
            return;
        }
        self.blit_scaled_coverage_bilinear(field, origin, texel, bounds, color, opa);
    }

    #[inline(never)]
    fn blit_scaled_coverage_bilinear(
        &mut self,
        field: ScalarField<'_>,
        origin: Point,
        texel: Fixed,
        bounds: (i32, i32, i32, i32),
        color: &Color,
        opa: u8,
    ) {
        let (source_width, source_height) = (field.width(), field.height());
        let (clip_x, clip_y, clip_x2, clip_y2) = bounds;
        let x0 = origin.x.floor().to_int().max(clip_x).max(0);
        let y0 = origin.y.floor().to_int().max(clip_y).max(0);
        // Intersect in wide coordinates before converting back to pixel indices.
        let end = |start: Fixed, length: u32, limit: i32| {
            let last = i64::from(start.to_bits()) + i64::from(length) * i64::from(texel.to_bits());
            ((last + 255) >> 8).min(i64::from(limit)) as i32
        };
        let x1 = end(
            origin.x,
            source_width,
            clip_x2.min(i32::from(self.target.width)),
        );
        let y1 = end(
            origin.y,
            source_height,
            clip_y2.min(i32::from(self.target.height)),
        );
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let step = Fixed::ONE / texel;
        let half = Fixed::HALF;
        let Some(mut target) = self.glyph_target(color) else {
            return;
        };
        let lift_stems = texel < Fixed::ONE;
        for py in y0..y1 {
            let sy = (Fixed::from_int(py) + half - origin.y) * step - half;
            for px in x0..x1 {
                let sx = (Fixed::from_int(px) + half - origin.x) * step - half;
                let value = padded_bilinear(&field, sx, sy);
                // A smaller copy spreads thin stems over more pixels;
                // lift the mid tones so they keep their weight.
                let coverage = if lift_stems {
                    value + value * (Fixed::ONE - value) / 2
                } else {
                    value
                };
                let alpha = (coverage * Fixed::from_int(i32::from(opa)))
                    .to_int()
                    .clamp(0, 255) as u8;
                target.blend(px, py, alpha);
            }
        }
    }

    /// Fast run-level SDF glyph batcher: opens the framebuffer target, packs the
    /// RGB565 color, and resolves clip mask ONCE per glyph run instead of per glyph,
    /// bypassing `SignedDistanceField::new` on `SdfGlyphCache` hits.
    ///
    /// Returns `None` when every positioned raster in the run was painted, or
    /// `Some(drawn)` if a non-`ByteSdf` / uncacheable glyph requires the general
    /// per-glyph fallback starting at raster index `drawn`.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_sdf_glyph_run(
        &mut self,
        pos: Point,
        glyphs: &[textflow::shaping::PositionedGlyph],
        font: &Font,
        bounds: (i32, i32, i32, i32),
        color: &Color,
        opa: u8,
    ) -> Option<usize> {
        use ::mirx::font::FontRepresentationKind::SignedDistance;

        let target_w_i32 = i32::from(self.target.width);
        let target_h_i32 = i32::from(self.target.height);
        let target_w = usize::from(self.target.width);
        let (clip_x, clip_y, clip_x2, clip_y2) = bounds;
        let lim_x = clip_x2.min(target_w_i32);
        let lim_y = clip_y2.min(target_h_i32);
        if clip_x >= lim_x || clip_y >= lim_y {
            return None;
        }
        let quality = self.rasterizer.quality();
        let fast_565 = quality.fast_blend_565;
        let snap_pixels = quality.snap_pixels;
        let scale = self.viewport.scale();
        let scratch = &mut *self.scratch;
        let clip_mask = scratch
            .clip
            .as_deref()
            .and_then(|clip| clip.clip_stack.last())
            .map(|mask| mask.alpha.as_slice());
        let cache = scratch.sdf_cache.as_deref_mut()?;
        let pixels =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)?;
        let mut target = GlyphTarget::new(target_w, pixels, clip_mask, color, fast_565);
        let half = Fixed::HALF;
        let mut drawn = 0usize;
        let mut fallback: Option<usize> = None;
        font.visit_positioned_rasters(pos, glyphs, scale, font.size, |raster| {
            let PositionedRaster {
                surface_id,
                samples,
                stride,
                region,
                kind,
                origin,
                texel,
            } = raster;
            let SignedDistance { bits: 8, spread } = kind else {
                fallback = Some(drawn);
                return false;
            };
            if texel <= Fixed::ZERO {
                drawn += 1;
                return true;
            }
            let origin = if snap_pixels {
                Point::new(origin.x.round(), origin.y.round())
            } else {
                origin
            };
            let source_width = region.width();
            let source_height = region.height();
            let gx0 = origin.x.floor().to_int();
            let gy0 = origin.y.floor().to_int();
            let x0 = gx0.max(clip_x).max(0);
            let y0 = gy0.max(clip_y).max(0);
            let texel_bits = i64::from(texel.to_bits());
            let gx1 = ((i64::from(origin.x.to_bits()) + i64::from(source_width) * texel_bits + 255)
                >> 8)
                .min(i64::from(i32::MAX)) as i32;
            let gy1 = ((i64::from(origin.y.to_bits())
                + i64::from(source_height) * texel_bits
                + 255)
                >> 8)
                .min(i64::from(i32::MAX)) as i32;
            let x1 = gx1.min(lim_x);
            let y1 = gy1.min(lim_y);
            if x0 >= x1 || y0 >= y1 {
                drawn += 1;
                return true;
            }
            let step = cache.step_for(texel);
            let step_bits = step.to_bits();
            if !(1..=8).contains(&spread)
                || !(2..=512).contains(&step_bits)
                || source_width.max(source_height) > u32::from(u16::MAX)
            {
                fallback = Some(drawn);
                return false;
            }
            let Some(key) = sdf::SdfGlyphKey::new(surface_id, region, spread, step, origin) else {
                fallback = Some(drawn);
                return false;
            };
            let (Ok(gw), Ok(gh)) = (usize::try_from(gx1 - gx0), usize::try_from(gy1 - gy0)) else {
                fallback = Some(drawn);
                return false;
            };
            if let Some(cached) = cache.get_cached(key, gw, gh) {
                if cached.ink_w != 0 && cached.ink_h != 0 {
                    sdf::blit_cached_mask(&cached, gx0, gy0, x0..x1, y0..y1, &mut target, opa);
                }
                drawn += 1;
                return true;
            }
            let Some(field) = SignedDistanceField::new(samples, stride, region, 8, spread) else {
                drawn += 1;
                return true;
            };
            let first_unclipped = Point {
                x: (Fixed::from_int(gx0) + half - origin.x) * step - half,
                y: (Fixed::from_int(gy0) + half - origin.y) * step - half,
            };
            if let Some(cached) = cache.get_or_rasterize(key, &field, step, first_unclipped, gw, gh)
            {
                if cached.ink_w != 0 && cached.ink_h != 0 {
                    sdf::blit_cached_mask(&cached, gx0, gy0, x0..x1, y0..y1, &mut target, opa);
                }
                drawn += 1;
                return true;
            }
            fallback = Some(drawn);
            false
        });
        fallback
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn blit_scaled_sdf(
        &mut self,
        surface_id: FontSurfaceId,
        samples: &[u8],
        stride: u32,
        region: mirx::image::Region,
        bits: u8,
        spread: u16,
        origin: Point,
        texel: Fixed,
        bounds: (i32, i32, i32, i32),
        color: &Color,
        opa: u8,
    ) {
        if let Some(field) = SignedDistanceField::new(samples, stride, region, bits, spread) {
            self.blit_scaled_sdf_field(
                Some((surface_id, region, spread)),
                field,
                origin,
                texel,
                bounds,
                color,
                opa,
            );
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn blit_scaled_sdf_field(
        &mut self,
        cache_meta: Option<(FontSurfaceId, mirx::image::Region, u16)>,
        field: SignedDistanceField<'_>,
        origin: Point,
        texel: Fixed,
        bounds: (i32, i32, i32, i32),
        color: &Color,
        opa: u8,
    ) {
        if texel <= Fixed::ZERO || opa == 0 {
            return;
        }
        let origin = if self.rasterizer.quality().snap_pixels {
            Point::new(origin.x.round(), origin.y.round())
        } else {
            origin
        };
        let (source_width, source_height) = (field.width(), field.height());
        let (clip_x, clip_y, clip_x2, clip_y2) = bounds;
        let gx0 = origin.x.floor().to_int();
        let gy0 = origin.y.floor().to_int();
        let x0 = gx0.max(clip_x).max(0);
        let y0 = gy0.max(clip_y).max(0);
        let end = |start: Fixed, length: u32, limit: i32| {
            let last = i64::from(start.to_bits()) + i64::from(length) * i64::from(texel.to_bits());
            ((last + 255) >> 8).min(i64::from(limit)) as i32
        };
        let x1 = end(
            origin.x,
            source_width,
            clip_x2.min(i32::from(self.target.width)),
        );
        let y1 = end(
            origin.y,
            source_height,
            clip_y2.min(i32::from(self.target.height)),
        );
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let step = if let Some(cache) = self.scratch.sdf_cache.as_deref_mut() {
            cache.step_for(texel)
        } else {
            Fixed::ONE / texel
        };
        let half = Fixed::HALF;
        if sdf::ByteSdf::supports(&field, step) {
            if let Some((surface_id, region, spread)) = cache_meta
                && self.scratch.sdf_cache.is_some()
                && let Some(key) = sdf::SdfGlyphKey::new(surface_id, region, spread, step, origin)
            {
                let gx1 = end(origin.x, source_width, i32::MAX);
                let gy1 = end(origin.y, source_height, i32::MAX);
                if let (Ok(gw), Ok(gh)) = (usize::try_from(gx1 - gx0), usize::try_from(gy1 - gy0)) {
                    let first_unclipped = Point {
                        x: (Fixed::from_int(gx0) + half - origin.x) * step - half,
                        y: (Fixed::from_int(gy0) + half - origin.y) * step - half,
                    };
                    let target_w = usize::from(self.target.width);
                    let fast_565 = self.rasterizer.quality().fast_blend_565;
                    let scratch = &mut *self.scratch;
                    let clip_mask = scratch
                        .clip
                        .as_deref()
                        .and_then(|clip| clip.clip_stack.last())
                        .map(|mask| mask.alpha.as_slice());
                    if let Some(cache) = scratch.sdf_cache.as_deref_mut()
                        && let Some(cached) =
                            cache.get_or_rasterize(key, &field, step, first_unclipped, gw, gh)
                    {
                        if cached.ink_w == 0 || cached.ink_h == 0 {
                            return;
                        }
                        let Some(pixels) = super::write_pixels(
                            &mut self.target,
                            &mut self.failure,
                            &mut self.blitter_state,
                        ) else {
                            return;
                        };
                        let mut target =
                            GlyphTarget::new(target_w, pixels, clip_mask, color, fast_565);
                        sdf::blit_cached_mask(&cached, gx0, gy0, x0..x1, y0..y1, &mut target, opa);
                        return;
                    }
                }
            }
            if let Some(sampler) = sdf::ByteSdf::new(&field, step) {
                let Some(mut target) = self.glyph_target(color) else {
                    return;
                };
                let first = Point {
                    x: (Fixed::from_int(x0) + half - origin.x) * step - half,
                    y: (Fixed::from_int(y0) + half - origin.y) * step - half,
                };
                sampler.draw(&mut target, first, x0..x1, y0..y1, opa);
                return;
            }
        }
        let Some(mut target) = self.glyph_target(color) else {
            return;
        };
        for py in y0..y1 {
            let sy = (Fixed::from_int(py) + half - origin.y) * step - half;
            for px in x0..x1 {
                let sx = (Fixed::from_int(px) + half - origin.x) * step - half;
                let (distance, gradient_x, gradient_y) = field.sample_with_gradient(sx, sy);
                let screen_dx = gradient_x * step;
                let screen_dy = gradient_y * step;
                let edge = ((screen_dx * screen_dx + screen_dy * screen_dy).sqrt() / 2)
                    .max(Fixed::from_ratio(1, 256));
                let coverage = if distance <= -edge {
                    Fixed::ZERO
                } else if distance >= edge {
                    Fixed::ONE
                } else {
                    (distance + edge) / (edge * 2)
                };
                let alpha = (coverage * Fixed::from_int(i32::from(opa)))
                    .to_int()
                    .clamp(0, 255) as u8;
                target.blend(px, py, alpha);
            }
        }
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    fn blit_coverage_glyph(
        &mut self,
        coverage: &[u8],
        bpp: u8,
        w: u8,
        h: u8,
        x0: i32,
        y0: i32,
        phys_bounds: (i32, i32, i32, i32),
        color: &Color,
        base_opa: u8,
    ) {
        let layout = match bpp {
            1 => mirx::image::SampleLayout::A1,
            2 => mirx::image::SampleLayout::A2,
            4 => mirx::image::SampleLayout::A4,
            8 => mirx::image::SampleLayout::A8,
            _ => return,
        };
        let surface = mirx::image::SurfaceDescriptor::new(
            w.into(),
            h.into(),
            layout,
            mirx::image::ColorDescription::NONE,
        )
        .unwrap();
        let region = surface.region(0, 0, w.into(), h.into()).unwrap();
        let stride = (u32::from(w) * u32::from(bpp)).div_ceil(8);
        self.blit_coverage_region(
            coverage,
            stride,
            region,
            bpp,
            x0,
            y0,
            u16::from(w),
            u16::from(h),
            phys_bounds,
            color,
            base_opa,
        );
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn blit_coverage_region(
        &mut self,
        coverage: &[u8],
        stride: u32,
        region: mirx::image::Region,
        bpp: u8,
        x0: i32,
        y0: i32,
        target_width: u16,
        target_height: u16,
        phys_bounds: (i32, i32, i32, i32),
        color: &Color,
        base_opa: u8,
    ) {
        let (raw_clip_x, raw_clip_y, raw_clip_x2, raw_clip_y2) = phys_bounds;
        let clip_x = raw_clip_x.max(0);
        let clip_y = raw_clip_y.max(0);
        let clip_x2 = raw_clip_x2.min(i32::from(self.target.width));
        let clip_y2 = raw_clip_y2.min(i32::from(self.target.height));
        if clip_x >= clip_x2 || clip_y >= clip_y2 {
            return;
        }
        let source_width = region.width();
        let source_height = region.height();
        if source_width == 0 || source_height == 0 {
            return;
        }
        let target_width = u32::from(target_width.max(1));
        let target_height = u32::from(target_height.max(1));
        let Some(field) = ScalarField::new(coverage, stride, region, bpp) else {
            return;
        };
        let exact_1to1 = source_width == target_width && source_height == target_height;
        let row_start = (i64::from(clip_y) - i64::from(y0)).max(0);
        let row_end = (i64::from(clip_y2) - i64::from(y0)).clamp(0, i64::from(target_height));
        let col_start = (i64::from(clip_x) - i64::from(x0)).max(0);
        let col_end = (i64::from(clip_x2) - i64::from(x0)).clamp(0, i64::from(target_width));
        if row_start >= row_end || col_start >= col_end {
            return;
        }
        let row_start = row_start as u32;
        let row_end = row_end as u32;
        let col_start = col_start as u32;
        let col_end = col_end as u32;
        let target_w = self.target.width as usize;
        let fast_565 = self.rasterizer.quality().fast_blend_565;
        let clip_mask = self.scratch.active_clip_mask();
        let Some(mut target) =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };
        if exact_1to1 {
            let format = target.format();
            if clip_mask.is_none()
                && target.alpha_mode() == crate::render::texture::AlphaMode::Opaque
                && matches!(
                    format,
                    crate::render::texture::ColorFormat::RGB565
                        | crate::render::texture::ColorFormat::RGB565Swapped
                )
            {
                let swapped = format == crate::render::texture::ColorFormat::RGB565Swapped;
                let src_le = crate::render::math::rgb565_pack(color.r, color.g, color.b);
                let packed = if swapped {
                    src_le.to_be_bytes()
                } else {
                    src_le.to_le_bytes()
                };
                let (p0, p1) = (packed[0], packed[1]);
                let dst_stride = target.stride();
                let dst_buf = target.bytes_mut();
                let src_stride = stride as usize;
                let reg_x = region.x();
                let reg_y = region.y();

                if bpp == 1 {
                    for row in row_start..row_end {
                        let py = (y0 + row as i32) as usize;
                        let dst_row_base = py * dst_stride;
                        let src_row_base = (reg_y + row) as usize * src_stride;
                        for col in col_start..col_end {
                            let sx = reg_x + col;
                            let byte = coverage[src_row_base + (sx >> 3) as usize];
                            if (byte >> (7 - (sx & 7))) & 1 == 0 {
                                continue;
                            }
                            let off = dst_row_base + (x0 + col as i32) as usize * 2;
                            if base_opa == 255 {
                                dst_buf[off] = p0;
                                dst_buf[off + 1] = p1;
                            } else if fast_565 {
                                crate::render::texture::pixels::blend_565_pixel_fast_packed(
                                    &mut dst_buf[off..off + 2],
                                    src_le,
                                    base_opa,
                                    swapped,
                                );
                            } else {
                                crate::render::texture::pixels::blend_565_pixel(
                                    &mut dst_buf[off..off + 2],
                                    color,
                                    base_opa,
                                    swapped,
                                );
                            }
                        }
                    }
                    return;
                }

                if bpp == 4 {
                    for row in row_start..row_end {
                        let py = (y0 + row as i32) as usize;
                        let dst_row_base = py * dst_stride;
                        let src_row_base = (reg_y + row) as usize * src_stride;
                        for col in col_start..col_end {
                            let sx = reg_x + col;
                            let byte = coverage[src_row_base + (sx >> 1) as usize];
                            let nibble = if (sx & 1) == 0 {
                                byte >> 4
                            } else {
                                byte & 0x0F
                            };
                            if nibble == 0 {
                                continue;
                            }
                            let off = dst_row_base + (x0 + col as i32) as usize * 2;
                            if nibble == 15 && base_opa == 255 {
                                dst_buf[off] = p0;
                                dst_buf[off + 1] = p1;
                            } else if fast_565 && base_opa == 255 {
                                crate::render::texture::pixels::blend_565_pixel_fast_a5(
                                    &mut dst_buf[off..off + 2],
                                    src_le,
                                    crate::render::texture::pixels::COV4_A5[nibble as usize],
                                    swapped,
                                );
                            } else {
                                let cov = nibble * 17;
                                let alpha = if base_opa == 255 {
                                    cov
                                } else {
                                    ((u16::from(cov) * u16::from(base_opa) + 127) / 255) as u8
                                };
                                if alpha != 0 {
                                    if fast_565 {
                                        crate::render::texture::pixels::blend_565_pixel_fast_packed(
                                            &mut dst_buf[off..off + 2],
                                            src_le,
                                            alpha,
                                            swapped,
                                        );
                                    } else {
                                        crate::render::texture::pixels::blend_565_pixel(
                                            &mut dst_buf[off..off + 2],
                                            color,
                                            alpha,
                                            swapped,
                                        );
                                    }
                                }
                            }
                        }
                    }
                    return;
                }
            }

            for row in row_start..row_end {
                let py = y0 + row as i32;
                let mask_row = py as usize * target_w;
                for col in col_start..col_end {
                    let cov = field.alpha(col, row);
                    if cov == 0 {
                        continue;
                    }
                    let mut alpha = if base_opa == 255 {
                        cov
                    } else {
                        ((u16::from(cov) * u16::from(base_opa) + 127) / 255) as u8
                    };
                    if alpha == 0 {
                        continue;
                    }
                    let px = x0 + col as i32;
                    if let Some(mask) = clip_mask {
                        let ca = mask[mask_row + px as usize];
                        if ca == 0 {
                            continue;
                        }
                        if ca < 255 {
                            alpha = ((alpha as u16 * ca as u16 + 127) / 255) as u8;
                            if alpha == 0 {
                                continue;
                            }
                        }
                    }
                    target.blend_pixel_int(px, py, color, alpha);
                }
            }
            return;
        }
        let scale_x = Fixed::from_int(source_width as i32) / Fixed::from_int(target_width as i32);
        let scale_y = Fixed::from_int(source_height as i32) / Fixed::from_int(target_height as i32);
        let half_texel = Fixed::HALF;
        for row in row_start..row_end {
            let source_y = (Fixed::from_int(row as i32) + half_texel) * scale_y - half_texel;
            let py = y0 + row as i32;
            let mask_row = py as usize * target_w;
            for col in col_start..col_end {
                let source_x = (Fixed::from_int(col as i32) + half_texel) * scale_x - half_texel;
                let coverage = field.sample_bilinear(source_x, source_y);
                let mut alpha = (coverage * Fixed::from_int(i32::from(base_opa)))
                    .to_int()
                    .clamp(0, 255) as u8;
                if alpha == 0 {
                    continue;
                }
                let px = x0 + col as i32;
                if let Some(mask) = clip_mask {
                    let ca = mask[mask_row + px as usize];
                    if ca == 0 {
                        continue;
                    }
                    if ca < 255 {
                        alpha = ((alpha as u16 * ca as u16 + 127) / 255) as u8;
                        if alpha == 0 {
                            continue;
                        }
                    }
                }
                target.blend_pixel_int(px, py, color, alpha);
            }
        }
    }
}

/// Bilinear coverage that treats samples outside the raster as empty, so a
/// scaled glyph fades out at its edges instead of repeating its border.
fn padded_bilinear(field: &ScalarField<'_>, x: Fixed, y: Fixed) -> Fixed {
    let (width, height) = (field.width() as i32, field.height() as i32);
    let (left, top) = (x.floor(), y.floor());
    let (fx, fy) = (x - left, y - top);
    let (x0, y0) = (left.to_int(), top.to_int());
    let at = |sx: i32, sy: i32| {
        if sx < 0 || sy < 0 || sx >= width || sy >= height {
            Fixed::ZERO
        } else {
            field.sample(sx, sy)
        }
    };
    let upper = at(x0, y0) * (Fixed::ONE - fx) + at(x0 + 1, y0) * fx;
    let lower = at(x0, y0 + 1) * (Fixed::ONE - fx) + at(x0 + 1, y0 + 1) * fx;
    upper * (Fixed::ONE - fy) + lower * fy
}

fn scale_opacity(opacity: u8, coverage: u8) -> u8 {
    ((u16::from(opacity) * u16::from(coverage) + 127) / 255) as u8
}

#[allow(clippy::too_many_arguments)]
fn splat_coverage_pixel(
    target: &mut crate::render::texture::TexturePixelsMut<'_>,
    x: Fixed,
    y: Fixed,
    clip: (i32, i32, i32, i32),
    target_width: usize,
    clip_mask: Option<&[u8]>,
    color: &Color,
    opacity: u8,
) {
    let x0 = x.floor().to_int();
    let y0 = y.floor().to_int();
    let fx = storage::to_i32(x - Fixed::from_int(x0)) as u32;
    let fy = storage::to_i32(y - Fixed::from_int(y0)) as u32;
    let weights = [
        ((x0, y0), (256 - fx) * (256 - fy)),
        ((x0 + 1, y0), fx * (256 - fy)),
        ((x0, y0 + 1), (256 - fx) * fy),
        ((x0 + 1, y0 + 1), fx * fy),
    ];
    for ((px, py), weight) in weights {
        if weight == 0 || px < clip.0 || py < clip.1 || px >= clip.2 || py >= clip.3 {
            continue;
        }
        let mut alpha = ((u32::from(opacity) * weight + 32_768) >> 16) as u8;
        if let Some(mask) = clip_mask {
            alpha = ((u16::from(alpha) * u16::from(mask[py as usize * target_width + px as usize])
                + 127)
                / 255) as u8;
        }
        if alpha != 0 {
            target.blend_pixel_int(px, py, color, alpha);
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sw/label.rs"]
mod tests;
