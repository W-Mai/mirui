use super::SwRenderer;
use crate::render::{DrawCommand, PreparedDraw, RenderError, RenderFeature, texture::Region};
use crate::types::{Rect, TransformClass};

impl SwRenderer<'_> {
    pub(super) fn submit_routed_primitive(
        &mut self,
        request: &crate::render::DrawRequest<'_, '_>,
    ) -> Result<(), RenderError> {
        self.check_failure()?;
        let saved = self.physical_clip;
        self.physical_clip = request.physical_clip;
        self.draw(request.command, &request.clip);
        let result = self.check_failure();
        self.physical_clip = saved;
        result
    }

    pub(super) fn submit_prepared(&mut self, draw: &PreparedDraw<'_>) -> Result<(), RenderError> {
        if draw.output_scale() != self.viewport.scale() {
            return Err(RenderError::InvalidScope);
        }
        let request = draw.request();
        if !matches!(request.command, DrawCommand::Blit { .. }) {
            return self.submit_raw(&request);
        }
        self.check_failure()?;
        request.validate_projection()?;
        request.validate_write_boundary(self.viewport)?;
        let saved = self.physical_clip;
        self.physical_clip = request.physical_clip;
        let result = self.blit_prepared(draw);
        self.physical_clip = saved;
        result
    }

    // Keep texture sampling and projection branches out of primitive submission frames.
    #[inline(never)]
    fn blit_prepared(&mut self, draw: &PreparedDraw<'_>) -> Result<(), RenderError> {
        crate::trace_span!("sw.blit");
        let DrawCommand::Blit {
            texture,
            src_rect,
            pos,
            size,
            transform,
            quad,
            radius,
            opa,
            composite,
        } = *draw.command()
        else {
            return Err(RenderError::InvalidGeometry);
        };
        let resolved_src = texture.resolve_src_rect(src_rect);
        let region = draw.texture_region().ok_or(RenderError::InvalidTexture)?;
        if region.region().is_empty() {
            return Ok(());
        }
        let pixels = region
            .borrowed_pixels()
            .ok_or(RenderError::InvalidTexture)?;
        if draw.projective().is_identity()
            && quad.is_none()
            && matches!(
                transform.classify(),
                TransformClass::Identity | TransformClass::Translate
            )
        {
            let source = Rect::new(
                resolved_src.x - crate::types::Fixed::from_int(region.region().x() as i32),
                resolved_src.y - crate::types::Fixed::from_int(region.region().y() as i32),
                resolved_src.w,
                resolved_src.h,
            );
            self.blit_pixels_inner(
                pixels,
                texture.alpha_mode,
                &source,
                transform.apply_point(pos),
                size,
                draw.clip(),
                opa,
                radius,
                composite,
            );
        } else {
            let request = draw.request();
            // Transformed sampling uses the complete source coordinate domain.
            if region.region()
                != Region::new(0, 0, u32::from(texture.width), u32::from(texture.height))
                    .map_err(|_| RenderError::InvalidTexture)?
            {
                return Err(RenderError::InvalidTexture);
            }
            let area = Rect::new(pos.x, pos.y, size.x, size.y);
            if !request.projective.is_identity() {
                let projection = self
                    .rasterizer
                    .projection
                    .ok_or(RenderError::Unsupported(RenderFeature::ProjectiveGeometry))?;
                (projection.blit_prepared)(
                    self,
                    &request,
                    pixels,
                    texture.alpha_mode,
                    resolved_src,
                    area,
                    size,
                    transform,
                    radius,
                    opa,
                    composite,
                )?;
            } else if let Some(quad) = quad {
                let transformed = self
                    .rasterizer
                    .transformed
                    .ok_or(RenderError::Unsupported(RenderFeature::AffineGeometry))?;
                (transformed.dispatch_blit_quad_pixels)(
                    self,
                    &quad,
                    pixels,
                    texture.alpha_mode,
                    resolved_src,
                    size,
                    &request.clip,
                    radius,
                    opa,
                    composite,
                );
            } else {
                self.route(&request)?;
                let transformed = self
                    .rasterizer
                    .transformed
                    .ok_or(RenderError::Unsupported(RenderFeature::AffineGeometry))?;
                let physical = self.viewport.as_transform().compose(&transform);
                let clip = self.global_target_clip(request.clip);
                (transformed.blit_transformed)(
                    self,
                    pixels,
                    &resolved_src,
                    area,
                    clip,
                    &physical,
                    opa,
                );
            }
        }
        self.check_failure()
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sw/prepared.rs"]
mod tests;
