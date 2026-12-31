use crate::types::{Color, Fixed, Point, Rect, Transform, Transform3D, Viewport};

use crate::render::canvas::{Canvas, Paint};
use crate::render::command::{CompositeMode, DrawCommand};
use crate::render::path::{Path, PathCmd};
use crate::render::renderer::{
    DrawRequest, FallbackRegion, ProjectiveDrawError, RenderError, RenderFeature, RenderRoute,
    Renderer,
};
use crate::render::texture::{Texture, TexturePixels, TexturePixelsMut};

#[cfg(feature = "perf")]
pub mod perf;
#[cfg(feature = "perf")]
pub use perf::{PerfCtx, quad_perf};

mod arc;
mod band;
mod blit_dispatch;
mod blit_fast;
mod blit_fractional;
mod blit_rgba;
mod blitter;
pub mod blur;
mod label;
mod line;
pub mod mix;
mod path;
mod prepared;
mod quad;
mod quad_aa;
mod rect_fill;
mod rect_stroke;
mod transformed;
#[cfg(test)]
use quad::{blit_quad, fill_rect_quad, stroke_rect_quad};
#[cfg(test)]
use transformed::fill_rect_transformed;

pub use crate::render::texture::AlphaMode;
pub use band::SwBandRenderer;
pub use blitter::{NoopBlitter, PixelBlitter};

#[inline(always)]
fn offset_point(point: &Point, tx: Fixed, ty: Fixed) -> Point {
    Point {
        x: point.x + tx,
        y: point.y + ty,
    }
}

#[inline(always)]
fn offset_rect(rect: &Rect, tx: Fixed, ty: Fixed) -> Rect {
    Rect {
        x: rect.x + tx,
        y: rect.y + ty,
        w: rect.w,
        h: rect.h,
    }
}

#[inline]
pub(super) fn solid_alpha(opacity: u8, alpha: u8) -> Fixed {
    let opacity =
        Fixed::from_int(i32::from(opacity)).map_range((0, 255), (Fixed::ZERO, Fixed::ONE));
    let alpha = Fixed::from_int(i32::from(alpha)).map_range((0, 255), (Fixed::ZERO, Fixed::ONE));
    opacity * alpha
}

/// Per-primitive software rasterization quality controls for [`SwRasterizer`] and
/// [`crate::render::SwRendererFactory`].
///
/// Defaults to [`Self::STANDARD`] (full anti-aliasing and sub-pixel sampling).
/// Embedded targets can opt into [`Self::CRISP`] (pixel-snapped sprites/fills and 1×
/// centered path scanlines while keeping smooth circular arcs) or [`Self::FAST`]
/// (1× hard-edged path and arc spans) without changing UI widget code.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SwQuality {
    /// Snap axis-aligned blits, fills, and borders to integer physical pixels instead of
    /// falling back to fractional sub-pixel resampling.
    pub snap_pixels: bool,
    /// Multi-subscanline (4×) anti-aliasing for vector paths and diagonal/polygonal strokes.
    /// When `false`, AET rasterizes 1 centered scanline per pixel row (crisp 1-bit edge).
    pub path_aa: bool,
    /// Analytic edge anti-aliasing for circular arcs and rings.
    /// When `false`, arcs rasterize crisp hard-edged spans without border coverage blending.
    pub arc_aa: bool,
    /// Use Kani-verified 5-bit SWAR RGB565 blending (`<= 1 LSB` in RGB565 domain) on opaque
    /// `RGB565` / `RGB565Swapped` targets instead of 8-bit unpacked channel blending.
    pub fast_blend_565: bool,
    /// Route circular `Border` draws (`w == h == 2*r`, unmasked) through the analytic ring
    /// rasterizer instead of 4×4 corner supersampling.
    pub analytic_circle_border: bool,
}

impl SwQuality {
    /// Full anti-aliasing and sub-pixel precision (default golden reference quality).
    pub const STANDARD: Self = Self {
        snap_pixels: false,
        path_aa: true,
        arc_aa: true,
        fast_blend_565: false,
        analytic_circle_border: false,
    };

    /// Embedded Crisp preset (empirically validated minimal-visual-loss fast mode):
    /// snaps fractional blits/fills to exact physical pixels, uses 1× centered path
    /// scanlines, 5-bit SWAR RGB565 blending, and analytic circular borders while
    /// preserving smooth circular arc anti-aliasing and smooth rounded cards.
    pub const CRISP: Self = Self {
        snap_pixels: true,
        path_aa: false,
        arc_aa: true,
        fast_blend_565: true,
        analytic_circle_border: true,
    };

    /// Maximum-throughput embedded preset: integer pixel snapping + 1× hard-edged paths +
    /// hard-edged circular arcs + 5-bit SWAR RGB565 blending + analytic circular borders.
    pub const FAST: Self = Self {
        snap_pixels: true,
        path_aa: false,
        arc_aa: false,
        fast_blend_565: true,
        analytic_circle_border: true,
    };

    pub const fn with_snap_pixels(mut self, snap_pixels: bool) -> Self {
        self.snap_pixels = snap_pixels;
        self
    }

    pub const fn with_path_aa(mut self, path_aa: bool) -> Self {
        self.path_aa = path_aa;
        self
    }

    pub const fn with_arc_aa(mut self, arc_aa: bool) -> Self {
        self.arc_aa = arc_aa;
        self
    }

    pub const fn with_fast_blend_565(mut self, fast_blend_565: bool) -> Self {
        self.fast_blend_565 = fast_blend_565;
        self
    }

    pub const fn with_analytic_circle_border(mut self, analytic_circle_border: bool) -> Self {
        self.analytic_circle_border = analytic_circle_border;
        self
    }
}

impl Default for SwQuality {
    fn default() -> Self {
        Self::STANDARD
    }
}

/// Software drawing operations inherited by nested targets and fallback regions.
///
/// Each optional capability borrows a static per-draw-command dispatch table.
/// Unselected capabilities fail closed with [`RenderError::Unsupported`] and can
/// be dead-code eliminated by link-time optimization even when drawing through a
/// [`Renderer`] trait object.
#[derive(Clone, Copy)]
pub struct SwRasterizer {
    projection: Option<&'static ProjectionOps>,
    path: Option<&'static PathOps>,
    arc: Option<&'static ArcOps>,
    gradient: Option<&'static GradientOps>,
    transformed: Option<&'static TransformedOps>,
    blur: Option<&'static BlurOps>,
    sdf_font: Option<&'static SdfFontOps>,
    quality: SwQuality,
}

impl core::fmt::Debug for SwRasterizer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SwRasterizer")
            .field("projective", &self.projection.is_some())
            .field("path", &self.path.is_some())
            .field("arc", &self.arc.is_some())
            .field("gradient", &self.gradient.is_some())
            .field("transformed", &self.transformed.is_some())
            .field("blur", &self.blur.is_some())
            .field("sdf_font", &self.sdf_font.is_some())
            .field("quality", &self.quality)
            .finish()
    }
}

type BlitPreparedProjectiveFn = fn(
    &mut SwRenderer<'_>,
    &DrawRequest<'_, '_>,
    &TexturePixels<'_>,
    AlphaMode,
    Rect,
    Rect,
    Point,
    Transform,
    Fixed,
    u8,
    CompositeMode,
) -> Result<(), RenderError>;

type StrokeCommandsTransformedFn = fn(
    &mut SwRenderer<'_>,
    &[PathCmd],
    Rect,
    &Transform,
    Fixed,
    &Paint,
    u8,
    crate::render::raster::LineCap,
    crate::render::raster::LineJoin,
    Fixed,
    &[Fixed],
);

type DrawArcTransformedFn =
    fn(&mut SwRenderer<'_>, Point, Fixed, Fixed, Fixed, Rect, &Transform, Fixed, &Color, u8);

type DispatchBlitQuadFn = fn(
    &mut SwRenderer<'_>,
    &[Point; 4],
    &Texture<'_>,
    Option<Rect>,
    Point,
    &Rect,
    Fixed,
    u8,
    CompositeMode,
);

type DispatchBlitQuadPixelsFn = fn(
    &mut SwRenderer<'_>,
    &[Point; 4],
    &TexturePixels<'_>,
    AlphaMode,
    Rect,
    Point,
    &Rect,
    Fixed,
    u8,
    CompositeMode,
);

type DrawSdfRunFn = fn(
    &mut SwRenderer<'_>,
    Point,
    &[textflow::shaping::PositionedGlyph],
    &crate::render::font::Font,
    (i32, i32, i32, i32),
    &Color,
    u8,
) -> Option<usize>;

type BlitScaledSdfFn = fn(
    &mut SwRenderer<'_>,
    crate::render::font::FontSurfaceId,
    &[u8],
    u32,
    mirx::image::Region,
    u8,
    u16,
    Point,
    Fixed,
    (i32, i32, i32, i32),
    &Color,
    u8,
);

type BlitTransformedSdfFn = fn(
    &mut SwRenderer<'_>,
    &[u8],
    u32,
    mirx::image::Region,
    u8,
    u16,
    Rect,
    &Transform,
    &label::RasterInverse,
    Rect,
    &Color,
    u8,
);

struct ProjectionOps {
    validate: fn(
        &SwRenderer<'_>,
        &DrawCommand<'_>,
        &Rect,
        &Transform3D,
    ) -> Result<(), ProjectiveDrawError>,
    draw: fn(&mut SwRenderer<'_>, &DrawCommand<'_>, &Rect, &Transform3D) -> Result<(), RenderError>,
    blit_prepared: BlitPreparedProjectiveFn,
}

struct PathOps {
    push_clip: fn(&mut SwRenderer<'_>, &Path, &Transform, crate::render::raster::FillRule),
    fill_path_transformed: fn(
        &mut SwRenderer<'_>,
        &Path,
        Rect,
        &Transform,
        &Paint,
        u8,
        crate::render::raster::FillRule,
    ),
    stroke_commands_transformed: StrokeCommandsTransformedFn,
    stroke_border_transformed:
        fn(&mut SwRenderer<'_>, &Rect, &Color, Fixed, Fixed, u8, Rect, &Transform),
    stroke_arc_fallback: DrawArcTransformedFn,
}

struct ArcOps {
    draw_arc_transformed: DrawArcTransformedFn,
    draw_analytic_circle_ring: fn(&mut SwRenderer<'_>, Point, Fixed, Fixed, Rect, &Color, u8),
    needs_path_fallback:
        fn(&SwRenderer<'_>, Fixed, Fixed, Fixed, Fixed, &Transform, u8, u8) -> bool,
}

struct GradientOps {
    validate: fn(&Paint, Transform, Rect) -> bool,
    fill_flattened:
        fn(&mut SwRenderer<'_>, &Paint, Transform, Rect, Rect, u8, crate::render::raster::FillRule),
}

struct TransformedOps {
    draw_transformed: fn(&mut SwRenderer<'_>, &DrawCommand<'_>, &Rect, &Transform),
    dispatch_fill_quad: fn(&mut SwRenderer<'_>, &[Point; 4], &Rect, &Color, Fixed, u8, &Rect),
    dispatch_border_quad:
        fn(&mut SwRenderer<'_>, &[Point; 4], &Rect, &Color, Fixed, Fixed, u8, &Rect),
    dispatch_blit_quad: DispatchBlitQuadFn,
    dispatch_blit_quad_pixels: DispatchBlitQuadPixelsFn,
    blit_transformed:
        fn(&mut SwRenderer<'_>, &TexturePixels<'_>, &Rect, Rect, Rect, &Transform, u8),
    draw_glyph_run_transformed: fn(&mut SwRenderer<'_>, label::TransformedRun<'_>),
    draw_posed_glyph_run: fn(&mut SwRenderer<'_>, label::PosedRun<'_>),
}

struct BlurOps {
    blur_inplace: fn(&mut TexturePixelsMut<'_>, Fixed, Rect),
    alpha_for_radius: fn(Fixed) -> Fixed,
}

struct SdfFontOps {
    draw_sdf_run: DrawSdfRunFn,
    blit_scaled_sdf: BlitScaledSdfFn,
    blit_transformed_sdf: BlitTransformedSdfFn,
}

const PROJECTION_OPS: ProjectionOps = ProjectionOps {
    validate: |renderer, cmd, clip, transform| renderer.validate_projection(cmd, clip, transform),
    draw: |renderer, cmd, clip, transform| renderer.paint_projection(cmd, clip, transform),
    blit_prepared: |renderer,
                    request,
                    pixels,
                    alpha_mode,
                    resolved_src,
                    area,
                    size,
                    transform,
                    radius,
                    opa,
                    composite| {
        renderer.blit_prepared_projective(
            request,
            pixels,
            alpha_mode,
            resolved_src,
            area,
            size,
            transform,
            radius,
            opa,
            composite,
        )
    },
};

const PATH_OPS: PathOps = PathOps {
    push_clip: |renderer, path, phys_tf, fill_rule| {
        renderer.push_clip_inner(path, phys_tf, fill_rule)
    },
    fill_path_transformed: |renderer, path, phys_clip, phys_tf, paint, opa, fill_rule| {
        renderer.fill_path_transformed(path, phys_clip, phys_tf, paint, opa, fill_rule)
    },
    stroke_commands_transformed: |renderer,
                                  commands,
                                  phys_clip,
                                  phys_tf,
                                  width,
                                  paint,
                                  opa,
                                  cap,
                                  join,
                                  miter_limit,
                                  dash| {
        renderer.stroke_commands_transformed(
            commands,
            phys_clip,
            phys_tf,
            width,
            paint,
            opa,
            cap,
            join,
            miter_limit,
            dash,
        )
    },
    stroke_border_transformed: |renderer, area, color, width, radius, opa, phys_clip, phys_tf| {
        renderer.stroke_border_transformed(area, color, width, radius, opa, phys_clip, phys_tf)
    },
    stroke_arc_fallback: |renderer,
                          center,
                          radius,
                          start_angle,
                          end_angle,
                          phys_clip,
                          phys_tf,
                          width,
                          color,
                          opa| {
        renderer.stroke_arc_fallback(
            center,
            radius,
            start_angle,
            end_angle,
            phys_clip,
            phys_tf,
            width,
            color,
            opa,
        )
    },
};

const ARC_OPS: ArcOps = ArcOps {
    draw_arc_transformed: |renderer,
                           center,
                           radius,
                           start_angle,
                           end_angle,
                           phys_clip,
                           phys_tf,
                           width,
                           color,
                           opa| {
        renderer.draw_arc_transformed(
            center,
            radius,
            start_angle,
            end_angle,
            phys_clip,
            phys_tf,
            width,
            color,
            opa,
        )
    },
    draw_analytic_circle_ring: |renderer, center_phys, r_out, r_in, phys_clip, color, opa| {
        renderer.draw_analytic_circle_ring(center_phys, r_out, r_in, phys_clip, color, opa)
    },
    needs_path_fallback: |renderer,
                          radius,
                          start_angle,
                          end_angle,
                          width,
                          phys_tf,
                          color_a,
                          opa| {
        renderer.arc_needs_path_fallback(
            radius,
            start_angle,
            end_angle,
            width,
            phys_tf,
            color_a,
            opa,
        )
    },
};

const GRADIENT_OPS: GradientOps = GradientOps {
    validate: path::validate_gradient,
    fill_flattened: |renderer, paint, paint_tf, paint_bbox, draw_area, opa, fill_rule| {
        renderer.fill_flattened_gradient(paint, paint_tf, paint_bbox, draw_area, opa, fill_rule)
    },
};

const TRANSFORMED_OPS: TransformedOps = TransformedOps {
    draw_transformed: |renderer, cmd, clip, tf| renderer.draw_transformed(cmd, clip, tf),
    dispatch_fill_quad: |renderer, q, area, color, radius, opa, clip| {
        renderer.dispatch_fill_quad_impl(q, area, color, radius, opa, clip)
    },
    dispatch_border_quad: |renderer, q, area, color, width, radius, opa, clip| {
        renderer.dispatch_border_quad_impl(q, area, color, width, radius, opa, clip)
    },
    dispatch_blit_quad: |renderer, q, texture, src_rect, size, clip, radius, opa, composite| {
        renderer.dispatch_blit_quad_impl(q, texture, src_rect, size, clip, radius, opa, composite)
    },
    dispatch_blit_quad_pixels: |renderer,
                                q,
                                pixels,
                                alpha_mode,
                                src_rect,
                                size,
                                clip,
                                radius,
                                opa,
                                composite| {
        renderer.dispatch_blit_quad_pixels_impl(
            q, pixels, alpha_mode, src_rect, size, clip, radius, opa, composite,
        )
    },
    blit_transformed: |renderer, pixels, src_rect, area, clip, physical, opa| {
        renderer.blit_transformed_impl(pixels, src_rect, area, clip, physical, opa)
    },
    draw_glyph_run_transformed: |renderer, run| renderer.draw_glyph_run_transformed_inner(run),
    draw_posed_glyph_run: |renderer, run| renderer.draw_posed_glyph_run_inner(run),
};

const BLUR_OPS: BlurOps = BlurOps {
    blur_inplace: blur::iir_blur_inplace,
    alpha_for_radius: blur::alpha_for_radius,
};

const SDF_FONT_OPS: SdfFontOps = SdfFontOps {
    draw_sdf_run: |renderer, pos, glyphs, font, bounds, color, opa| {
        renderer.draw_sdf_glyph_run(pos, glyphs, font, bounds, color, opa)
    },
    blit_scaled_sdf: |renderer,
                      surface_id,
                      samples,
                      stride,
                      region,
                      bits,
                      spread,
                      origin,
                      texel,
                      bounds,
                      color,
                      opa| {
        renderer.blit_scaled_sdf(
            surface_id, samples, stride, region, bits, spread, origin, texel, bounds, color, opa,
        )
    },
    blit_transformed_sdf: |renderer,
                           samples,
                           stride,
                           region,
                           bits,
                           spread,
                           logical_rect,
                           physical_transform,
                           inverse,
                           physical_clip,
                           color,
                           opa| {
        renderer.blit_transformed_sdf(
            samples,
            stride,
            region,
            bits,
            spread,
            logical_rect,
            physical_transform,
            inverse,
            physical_clip,
            color,
            opa,
        )
    },
};

impl SwRasterizer {
    /// All software drawing operations, including 3D perspective transforms.
    pub const PROJECTIVE: Self = Self {
        projection: Some(&PROJECTION_OPS),
        path: Some(&PATH_OPS),
        arc: Some(&ARC_OPS),
        gradient: Some(&GRADIENT_OPS),
        transformed: Some(&TRANSFORMED_OPS),
        blur: Some(&BLUR_OPS),
        sdf_font: Some(&SDF_FONT_OPS),
        quality: SwQuality::STANDARD,
    };

    /// Full 2D software drawing (paths, arcs, gradients, affine transforms,
    /// blur, and SDF fonts), omitting 3D perspective transforms.
    pub const AFFINE: Self = Self {
        projection: None,
        path: Some(&PATH_OPS),
        arc: Some(&ARC_OPS),
        gradient: Some(&GRADIENT_OPS),
        transformed: Some(&TRANSFORMED_OPS),
        blur: Some(&BLUR_OPS),
        sdf_font: Some(&SDF_FONT_OPS),
        quality: SwQuality::STANDARD,
    };

    /// Minimal axis-aligned software core: solid and rounded rectangles,
    /// borders, pixel-aligned lines, axis-aligned blits, and bitmap coverage
    /// glyphs across all target pixel formats (`RGBA8888`, `BGRA8888`,
    /// `RGB888`, `RGB565`, `RGB565Swapped`).
    ///
    /// Optional capabilities can be opted back in individually with `with_*()`.
    pub const BASIC: Self = Self {
        projection: None,
        path: None,
        arc: None,
        gradient: None,
        transformed: None,
        blur: None,
        sdf_font: None,
        quality: SwQuality::STANDARD,
    };

    /// Platform default rasterizer: [`Self::PROJECTIVE`] when `std` is enabled,
    /// [`Self::AFFINE`] on `no_std` targets to keep 3D projection DCE-able.
    pub const fn platform_default() -> Self {
        #[cfg(feature = "std")]
        {
            Self::PROJECTIVE
        }
        #[cfg(not(feature = "std"))]
        {
            Self::AFFINE
        }
    }

    /// Enable 3D perspective projection operations.
    pub const fn with_projective(mut self) -> Self {
        self.projection = Some(&PROJECTION_OPS);
        self
    }

    /// Disable 3D perspective projection operations.
    pub const fn without_projective(mut self) -> Self {
        self.projection = None;
        self
    }

    /// Enable vector path fills, path strokes, diagonal line strokes, and path clipping.
    pub const fn with_path(mut self) -> Self {
        self.path = Some(&PATH_OPS);
        self
    }

    /// Disable vector path fills, path strokes, diagonal line strokes, and path clipping.
    pub const fn without_path(mut self) -> Self {
        self.path = None;
        self
    }

    /// Enable analytic circular arc strokes and analytic circular borders.
    pub const fn with_arc(mut self) -> Self {
        self.arc = Some(&ARC_OPS);
        self
    }

    /// Disable analytic circular arc strokes and analytic circular borders.
    pub const fn without_arc(mut self) -> Self {
        self.arc = None;
        self
    }

    /// Enable linear and radial gradient fills and strokes.
    pub const fn with_gradient(mut self) -> Self {
        self.gradient = Some(&GRADIENT_OPS);
        self
    }

    /// Disable linear and radial gradient fills and strokes.
    pub const fn without_gradient(mut self) -> Self {
        self.gradient = None;
        self
    }

    /// Enable non-axis-aligned affine transforms, explicit quads, and posed glyph runs.
    pub const fn with_transformed(mut self) -> Self {
        self.transformed = Some(&TRANSFORMED_OPS);
        self
    }

    /// Disable non-axis-aligned affine transforms, explicit quads, and posed glyph runs.
    pub const fn without_transformed(mut self) -> Self {
        self.transformed = None;
        self
    }

    /// Enable in-place IIR blur operations.
    pub const fn with_blur(mut self) -> Self {
        self.blur = Some(&BLUR_OPS);
        self
    }

    /// Disable in-place IIR blur operations.
    pub const fn without_blur(mut self) -> Self {
        self.blur = None;
        self
    }

    /// Enable signed-distance-field glyph rasterization.
    pub const fn with_sdf_font(mut self) -> Self {
        self.sdf_font = Some(&SDF_FONT_OPS);
        self
    }

    /// Disable signed-distance-field glyph rasterization.
    pub const fn without_sdf_font(mut self) -> Self {
        self.sdf_font = None;
        self
    }

    /// Return a copy of this rasterizer configured with `quality`.
    pub const fn with_quality(mut self, quality: SwQuality) -> Self {
        self.quality = quality;
        self
    }

    /// Active per-primitive software quality settings.
    pub const fn quality(self) -> SwQuality {
        self.quality
    }

    /// Whether the software path includes 3D projective drawing.
    pub const fn supports_projective(self) -> bool {
        self.projection.is_some()
    }

    /// Whether the software path includes vector path fills, strokes, and clipping.
    pub const fn supports_path(self) -> bool {
        self.path.is_some()
    }

    /// Whether the software path includes analytic circular arcs.
    pub const fn supports_arc(self) -> bool {
        self.arc.is_some()
    }

    /// Whether the software path includes linear and radial gradient paints.
    pub const fn supports_gradient(self) -> bool {
        self.gradient.is_some()
    }

    /// Whether the software path includes non-axis-aligned transforms, quads, and posed glyph runs.
    pub const fn supports_transformed(self) -> bool {
        self.transformed.is_some()
    }

    /// Whether the software path includes in-place blur.
    pub const fn supports_blur(self) -> bool {
        self.blur.is_some()
    }

    /// Whether the software path includes signed-distance-field glyph rasterization.
    pub const fn supports_sdf_font(self) -> bool {
        self.sdf_font.is_some()
    }

    pub(crate) fn blur_inplace(
        self,
        target: &mut TexturePixelsMut<'_>,
        alpha: Fixed,
        region: Rect,
    ) -> Result<(), RenderError> {
        let blur = self
            .blur
            .ok_or(RenderError::Unsupported(RenderFeature::Blur))?;
        (blur.blur_inplace)(target, alpha, region);
        Ok(())
    }

    pub(crate) fn blur_alpha_for_radius(self, radius: Fixed) -> Result<Fixed, RenderError> {
        let blur = self
            .blur
            .ok_or(RenderError::Unsupported(RenderFeature::Blur))?;
        Ok((blur.alpha_for_radius)(radius))
    }

    /// Create a renderer with its own reusable scratch storage.
    pub fn renderer(self, target: Texture<'_>) -> SwRenderer<'_> {
        SwRenderer::with_storage(target, ScratchStorage::Owned(SwScratch::new()), self)
    }

    pub(crate) fn with_scratch<'a>(
        self,
        target: Texture<'a>,
        scratch: &'a mut SwScratch,
    ) -> SwRenderer<'a> {
        scratch.reset_frame();
        SwRenderer::with_storage(target, ScratchStorage::Borrowed(scratch), self)
    }
}

pub struct SwRenderer<'a> {
    rasterizer: SwRasterizer,
    pub target: Texture<'a>,
    pub viewport: Viewport,
    pub(super) scratch: ScratchStorage<'a>,
    failure: Option<RenderError>,
    blitter_state: blitter::SwBlitterState<'a>,
    physical_clip: Option<crate::types::PhysicalRect>,
    /// Global physical pixel position `(x, y)` represented by local target pixel
    /// `(0, 0)`. Commands and `viewport` stay in global screen coordinates while
    /// raster writes and clip masks map into target-local storage.
    target_origin: (u16, u16),
    #[cfg(feature = "perf")]
    pub perf: Option<PerfCtx>,
}

fn write_pixels_raw<'a>(
    target: &'a mut Texture<'_>,
    failure: &mut Option<RenderError>,
) -> Option<TexturePixelsMut<'a>> {
    if failure.is_some() {
        return None;
    }
    match target.pixels_mut() {
        Ok(pixels) => Some(pixels),
        Err(error) => {
            *failure = Some(error);
            None
        }
    }
}

fn write_pixels<'a>(
    target: &'a mut Texture<'_>,
    failure: &mut Option<RenderError>,
    blitter_state: &mut blitter::SwBlitterState<'_>,
) -> Option<TexturePixelsMut<'a>> {
    blitter_state.prepare_cpu_write();
    write_pixels_raw(target, failure)
}

pub(super) struct SwPathScratch {
    pub(super) flatten_buf: alloc::vec::Vec<crate::render::raster::LineSeg>,
    pub(super) primitive_path: crate::render::path::Path,
    pub(super) stroke_outline: crate::render::path::Path,
    pub(super) subpath_scratch: alloc::vec::Vec<crate::render::raster::SubPath>,
    pub(super) semantic_joins: alloc::vec::Vec<usize>,
    pub(super) dash_segments: alloc::vec::Vec<crate::render::raster::LineSeg>,
    pub(super) dash_scratch: alloc::vec::Vec<crate::render::raster::SubPath>,
    pub(super) dashed_semantic_joins: alloc::vec::Vec<usize>,
    pub(super) scanline_acc: alloc::vec::Vec<Fixed>,
    pub(super) scanline_crossings: alloc::vec::Vec<(Fixed, i8)>,
    pub(super) scanline_edges: crate::render::raster::ScanlineScratch,
    pub(super) stroke_normals: alloc::vec::Vec<crate::types::Point>,
    pub(super) stroke_rail: alloc::vec::Vec<crate::types::Point>,
    pub(super) stroke_left_rail: alloc::vec::Vec<crate::types::Point>,
    pub(super) stroke_arc: alloc::vec::Vec<crate::types::Point>,
}

impl SwPathScratch {
    fn new() -> Self {
        Self {
            flatten_buf: alloc::vec::Vec::new(),
            primitive_path: crate::render::path::Path::new(),
            stroke_outline: crate::render::path::Path::new(),
            subpath_scratch: alloc::vec::Vec::new(),
            semantic_joins: alloc::vec::Vec::new(),
            dash_segments: alloc::vec::Vec::new(),
            dash_scratch: alloc::vec::Vec::new(),
            dashed_semantic_joins: alloc::vec::Vec::new(),
            scanline_acc: alloc::vec::Vec::new(),
            scanline_crossings: alloc::vec::Vec::new(),
            scanline_edges: crate::render::raster::ScanlineScratch::new(),
            stroke_normals: alloc::vec::Vec::new(),
            stroke_rail: alloc::vec::Vec::new(),
            stroke_left_rail: alloc::vec::Vec::new(),
            stroke_arc: alloc::vec::Vec::new(),
        }
    }
}

pub(super) struct SwClipScratch {
    pub(super) clip_stack: alloc::vec::Vec<ClipMask>,
    pub(super) clip_recycled: alloc::vec::Vec<ClipMask>,
    pub(super) clip_mask_buf: alloc::vec::Vec<u8>,
    pub(super) clip_mask_reserve_hint: usize,
}

impl SwClipScratch {
    const fn new() -> Self {
        Self {
            clip_stack: alloc::vec::Vec::new(),
            clip_recycled: alloc::vec::Vec::new(),
            clip_mask_buf: alloc::vec::Vec::new(),
            clip_mask_reserve_hint: 0,
        }
    }
}

pub(crate) struct SwScratch {
    pub(super) path: Option<alloc::boxed::Box<SwPathScratch>>,
    pub(super) clip: Option<alloc::boxed::Box<SwClipScratch>>,
    pub(in crate::render::backends::sw) sdf_cache:
        Option<alloc::boxed::Box<label::sdf::SdfGlyphCache>>,
    pub(super) readback_buf: core::cell::Cell<alloc::vec::Vec<u8>>,
}

pub(super) enum ScratchStorage<'a> {
    Owned(SwScratch),
    Borrowed(&'a mut SwScratch),
}

impl core::ops::Deref for ScratchStorage<'_> {
    type Target = SwScratch;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Owned(scratch) => scratch,
            Self::Borrowed(scratch) => scratch,
        }
    }
}

impl core::ops::DerefMut for ScratchStorage<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::Owned(scratch) => scratch,
            Self::Borrowed(scratch) => scratch,
        }
    }
}

pub(super) struct ClipMask {
    pub alpha: alloc::vec::Vec<u8>,
}

impl SwScratch {
    pub(crate) const fn new() -> Self {
        Self {
            path: None,
            clip: None,
            sdf_cache: None,
            readback_buf: core::cell::Cell::new(alloc::vec::Vec::new()),
        }
    }

    pub(crate) fn configure_sdf_cache(&mut self, budget_bytes: usize) {
        if budget_bytes == 0 {
            self.sdf_cache = None;
        } else {
            self.sdf_cache = Some(alloc::boxed::Box::new(label::sdf::SdfGlyphCache::new(
                budget_bytes,
            )));
        }
    }

    pub(crate) fn trim_memory(&mut self) {
        self.path = None;
        self.clip = None;
        if let Some(cache) = self.sdf_cache.as_deref_mut() {
            cache.clear();
        }
        self.readback_buf.set(alloc::vec::Vec::new());
    }

    #[inline]
    pub(super) fn active_clip_mask(&self) -> Option<&[u8]> {
        self.clip
            .as_deref()
            .and_then(|clip| clip.clip_stack.last())
            .map(|mask| mask.alpha.as_slice())
    }

    #[inline]
    pub(super) fn has_clip_mask(&self) -> bool {
        self.clip
            .as_deref()
            .is_some_and(|clip| !clip.clip_stack.is_empty())
    }

    #[inline]
    pub(super) fn pop_clip(&mut self) {
        if let Some(clip) = self.clip.as_deref_mut()
            && let Some(mut mask) = clip.clip_stack.pop()
        {
            mask.alpha.clear();
            clip.clip_recycled.push(mask);
        }
    }

    pub(super) fn path_mut(&mut self) -> &mut SwPathScratch {
        self.path
            .get_or_insert_with(|| alloc::boxed::Box::new(SwPathScratch::new()))
    }

    pub(super) fn clip_mut(&mut self) -> &mut SwClipScratch {
        self.clip
            .get_or_insert_with(|| alloc::boxed::Box::new(SwClipScratch::new()))
    }

    pub(super) fn path_and_clip_mut(&mut self) -> (&mut SwPathScratch, &mut SwClipScratch) {
        let path = self
            .path
            .get_or_insert_with(|| alloc::boxed::Box::new(SwPathScratch::new()));
        let clip = self
            .clip
            .get_or_insert_with(|| alloc::boxed::Box::new(SwClipScratch::new()));
        (path, clip)
    }

    pub(super) fn path_mut_and_clip_mask(&mut self) -> (&mut SwPathScratch, Option<&[u8]>) {
        let path = self
            .path
            .get_or_insert_with(|| alloc::boxed::Box::new(SwPathScratch::new()));
        let mask = self
            .clip
            .as_deref()
            .and_then(|clip| clip.clip_stack.last())
            .map(|mask| mask.alpha.as_slice());
        (path, mask)
    }

    pub(crate) fn prepare_scanline(&mut self, width: usize) {
        if width == 0 {
            return;
        }
        let path = self.path_mut();
        if path.scanline_acc.capacity() < width {
            path.scanline_acc
                .reserve(width.saturating_sub(path.scanline_acc.len()));
        }
    }

    pub(crate) fn set_clip_mask_reserve_hint(&mut self, pixels: usize) {
        if pixels == 0 {
            if let Some(clip) = self.clip.as_deref_mut() {
                clip.clip_mask_reserve_hint = 0;
            }
            return;
        }
        self.clip_mut().clip_mask_reserve_hint = pixels;
    }

    fn reset_frame(&mut self) {
        if let Some(clip) = self.clip.as_deref_mut() {
            while let Some(mut mask) = clip.clip_stack.pop() {
                mask.alpha.clear();
                clip.clip_recycled.push(mask);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn retained_buffer_state(&self) -> (usize, usize, usize, usize) {
        let path = self.path.as_deref().expect("path scratch allocated");
        let clip = self.clip.as_deref().expect("clip scratch allocated");
        assert!(path.flatten_buf.capacity() > 0);
        assert!(path.scanline_acc.capacity() > 0);
        assert!(path.stroke_rail.capacity() > 0);
        let mask = &clip.clip_recycled[0].alpha;
        assert!(mask.capacity() >= 64 * 64);
        (
            path.flatten_buf.as_ptr() as usize,
            path.scanline_acc.as_ptr() as usize,
            path.stroke_rail.as_ptr() as usize,
            mask.as_ptr() as usize,
        )
    }

    #[cfg(test)]
    pub(crate) fn has_no_retained_buffers(&self) -> bool {
        let path_empty = self.path.as_deref().is_none_or(|path| {
            path.flatten_buf.capacity() == 0
                && path.scanline_acc.capacity() == 0
                && path.scanline_edges.is_empty_capacity()
                && path.stroke_rail.capacity() == 0
        });
        let clip_empty = self.clip.as_deref().is_none_or(|clip| {
            clip.clip_recycled.capacity() == 0 && clip.clip_mask_buf.capacity() == 0
        });
        path_empty && clip_empty
    }
}

impl<'a> SwRenderer<'a> {
    pub fn new(target: Texture<'a>) -> Self {
        SwRasterizer::platform_default().renderer(target)
    }

    pub fn affine(target: Texture<'a>) -> Self {
        SwRasterizer::AFFINE.renderer(target)
    }

    pub fn projective(target: Texture<'a>) -> Self {
        SwRasterizer::PROJECTIVE.renderer(target)
    }

    /// Effective draw clip in global physical screen coordinates.
    pub(super) fn global_target_clip(&self, clip: Rect) -> Rect {
        crate::render::renderer::constrain_physical_clip(
            self.viewport.rect_to_physical(clip),
            self.physical_clip,
        )
    }

    /// Backing target rectangle in global physical screen coordinates.
    #[inline]
    pub(super) fn global_target_rect(&self) -> Rect {
        Rect::new(
            i32::from(self.target_origin.0),
            i32::from(self.target_origin.1),
            i32::from(self.target.width),
            i32::from(self.target.height),
        )
    }

    /// Translate a global physical rectangle into target-local pixel coordinates.
    #[inline]
    pub(super) fn local_rect(&self, rect: Rect) -> Rect {
        if self.target_origin == (0, 0) {
            return rect;
        }
        Rect {
            x: rect.x - Fixed::from_int(i32::from(self.target_origin.0)),
            y: rect.y - Fixed::from_int(i32::from(self.target_origin.1)),
            w: rect.w,
            h: rect.h,
        }
    }

    /// Translate a global physical point into target-local pixel coordinates.
    #[inline]
    pub(super) fn local_point(&self, point: Point) -> Point {
        if self.target_origin == (0, 0) {
            return point;
        }
        Point {
            x: point.x - Fixed::from_int(i32::from(self.target_origin.0)),
            y: point.y - Fixed::from_int(i32::from(self.target_origin.1)),
        }
    }

    /// Effective draw clip in target-local physical pixel coordinates.
    fn physical_draw_clip(&self, clip: Rect) -> Rect {
        self.local_rect(self.global_target_clip(clip))
    }

    fn with_storage(
        target: Texture<'a>,
        scratch: ScratchStorage<'a>,
        rasterizer: SwRasterizer,
    ) -> Self {
        let viewport = Viewport::new(target.width, target.height, Fixed::ONE);
        Self {
            target,
            viewport,
            scratch,
            rasterizer,
            failure: None,
            blitter_state: blitter::SwBlitterState::empty(),
            physical_clip: None,
            target_origin: (0, 0),
            #[cfg(feature = "perf")]
            perf: None,
        }
    }

    /// Attach an optional 2D hardware/SIMD [`PixelBlitter`] to accelerate
    /// post-clip pixel fills and blits on this renderer.
    #[inline]
    pub fn with_blitter(mut self, blitter: &'a mut dyn PixelBlitter) -> Self {
        self.blitter_state.set_blitter(blitter);
        self
    }

    #[inline]
    pub(super) fn check_failure(&self) -> Result<(), RenderError> {
        self.failure.map_or(Ok(()), Err)
    }

    /// Returns the global physical pixel origin `(x, y)` represented by local
    /// target pixel `(0, 0)`.
    #[inline]
    pub const fn target_origin(&self) -> (u16, u16) {
        self.target_origin
    }

    /// Sets the global physical pixel origin `(x, y)` represented by local
    /// target pixel `(0, 0)`.
    #[inline]
    pub const fn with_target_origin(mut self, origin: (u16, u16)) -> Self {
        self.target_origin = origin;
        self
    }

    /// Sets the destination buffer's alpha mode. `Opaque` (the
    /// default) writes `dst.a = 255` on every pixel — correct for
    /// framebuffer output. `Blend` accumulates `dst.a` via
    /// non-premultiplied source-over so a sampler reading the
    /// buffer's alpha channel sees a correct silhouette; intended
    /// for offscreen buffers feeding effect widgets that read the
    /// alpha channel.
    pub fn with_alpha_mode(mut self, mode: AlphaMode) -> Self {
        self.target.alpha_mode = mode;
        self
    }

    /// Returns `true` when at least one path clip mask is active on the software renderer.
    #[inline]
    pub fn has_clip_mask(&self) -> bool {
        self.scratch.has_clip_mask()
    }

    /// Returns the active physical draw clip bound, if any.
    #[inline]
    pub fn physical_clip(&self) -> Option<crate::types::PhysicalRect> {
        self.physical_clip
    }

    /// Returns the active per-primitive software rasterization quality configuration.
    #[inline]
    pub const fn quality(&self) -> SwQuality {
        self.rasterizer.quality
    }

    fn source_pixels<'s>(&mut self, source: &'s Texture<'_>) -> Option<TexturePixels<'s>> {
        if self.failure.is_some() {
            return None;
        }
        match source.read_pixels() {
            Ok(pixels) => Some(pixels),
            Err(error) => {
                self.failure = Some(error);
                None
            }
        }
    }
}

/// Horizontal oblique shear around the glyph run's baseline for `GlyphStyle::ITALIC`.
///
/// Maps `(x, y) -> (x - 0.2 * (y - baseline_y), y)`, keeping baseline positions
/// anchored while slanting ascenders rightward by ~11.3 degrees.
#[inline]
fn italic_shear_transform(pos: &Point, font: &crate::render::font::Font) -> Transform {
    let baseline_y = pos.y + font.metrics(font.size.max(1)).ascender;
    let slant = Fixed::from_f32(-0.2);
    Transform {
        m00: Fixed::ONE,
        m01: slant,
        tx: -slant * baseline_y,
        m10: Fixed::ZERO,
        m11: Fixed::ONE,
        ty: Fixed::ZERO,
    }
}

impl<'a> SwRenderer<'a> {
    fn apply_blur_inner(&mut self, alpha: Fixed, region: Rect) {
        let Some(blur) = self.rasterizer.blur else {
            self.failure
                .get_or_insert(RenderError::Unsupported(RenderFeature::Blur));
            return;
        };
        let phys_region = self.physical_draw_clip(region);
        let Some(mut target) =
            write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };
        (blur.blur_inplace)(&mut target, alpha, phys_region);
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_transformed_impl(
        &mut self,
        pixels: &TexturePixels<'_>,
        src_rect: &Rect,
        area: Rect,
        clip: Rect,
        physical: &Transform,
        opa: u8,
    ) {
        let fast_blend_565 = self.rasterizer.quality().fast_blend_565;
        let origin = self.target_origin;
        if let Some(mut target) =
            write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        {
            transformed::blit_transformed_with_origin(
                &mut target,
                pixels,
                src_rect,
                area,
                clip,
                physical,
                opa,
                fast_blend_565,
                origin,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_prepared_projective(
        &mut self,
        request: &DrawRequest<'_, '_>,
        pixels: &TexturePixels<'_>,
        alpha_mode: AlphaMode,
        resolved_src: Rect,
        area: Rect,
        size: Point,
        transform: Transform,
        radius: Fixed,
        opa: u8,
        composite: CompositeMode,
    ) -> Result<(), RenderError> {
        self.preflight_projective(request.command, &request.clip, &request.projective)?;
        let logical = request
            .projective
            .compose(&Transform3D::from_affine(transform));
        let quad = logical
            .apply_rect(area)
            .ok_or(RenderError::InvalidGeometry)?;
        self.dispatch_blit_quad_pixels_impl(
            &quad,
            pixels,
            alpha_mode,
            resolved_src,
            size,
            &request.clip,
            radius,
            opa,
            composite,
        );
        Ok(())
    }

    /// Each `DrawCommand` arm is `#[inline(never)]` so native submission
    /// stays small enough to fit ESP32-C3's 16 KiB ICache. Letting LLVM
    /// inline the full dispatch chain produced a 20 KiB monolith that
    /// guaranteed cache miss every frame.
    #[inline(never)]
    fn draw_transformed(&mut self, cmd: &DrawCommand, clip: &Rect, tf: &Transform) {
        let vp = self.viewport.as_transform();
        let phys_tf = vp.compose(tf);
        let phys_clip = self.global_target_clip(*clip);
        match cmd {
            DrawCommand::PushClip {
                path, fill_rule, ..
            } => {
                let Some(path_ops) = self.rasterizer.path else {
                    self.failure
                        .get_or_insert(RenderError::Unsupported(RenderFeature::PathClip));
                    return;
                };
                self.blitter_state.invalidate_solid_fill();
                (path_ops.push_clip)(self, path, &phys_tf, *fill_rule);
            }
            DrawCommand::PopClip => {
                self.pop_clip();
            }
            DrawCommand::ApplyBlur { alpha, region } => {
                self.apply_blur_inner(*alpha, *region);
            }
            DrawCommand::Fill {
                area,
                color,
                radius,
                opa,
                ..
            } => {
                if *radius != Fixed::ZERO {
                    self.dispatch_fill_quad_impl(
                        &tf.apply_rect(*area),
                        area,
                        color,
                        *radius,
                        *opa,
                        clip,
                    );
                    return;
                }
                let fast_blend_565 = self.rasterizer.quality().fast_blend_565;
                let origin = self.target_origin;
                let Some(mut target) =
                    write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
                else {
                    return;
                };
                transformed::fill_rect_transformed_with_origin(
                    &mut target,
                    *area,
                    phys_clip,
                    &phys_tf,
                    color,
                    *opa,
                    fast_blend_565,
                    origin,
                );
            }
            DrawCommand::Blit {
                pos,
                size,
                texture,
                src_rect,
                opa,
                radius,
                composite,
                ..
            } => {
                if *radius != Fixed::ZERO {
                    self.failure
                        .get_or_insert(RenderError::Unsupported(RenderFeature::RoundedBlit));
                    return;
                }
                if !matches!(composite, CompositeMode::SourceOver) {
                    self.failure
                        .get_or_insert(RenderError::Unsupported(RenderFeature::Composite(
                            *composite,
                        )));
                    return;
                }
                let Some(pixels) = self.source_pixels(texture) else {
                    return;
                };
                let src_rect = texture.resolve_src_rect(*src_rect);
                let dst = Rect {
                    x: pos.x,
                    y: pos.y,
                    w: size.x,
                    h: size.y,
                };
                self.blit_transformed_impl(&pixels, &src_rect, dst, phys_clip, &phys_tf, *opa);
            }
            DrawCommand::FillPath {
                path,
                paint,
                opa,
                fill_rule,
                ..
            } => {
                let Some(path_ops) = self.rasterizer.path else {
                    self.failure
                        .get_or_insert(RenderError::Unsupported(RenderFeature::PathFill));
                    return;
                };
                (path_ops.fill_path_transformed)(
                    self, path, phys_clip, &phys_tf, paint, *opa, *fill_rule,
                );
            }
            DrawCommand::StrokePath {
                path,
                paint,
                width,
                opa,
                line_cap,
                line_join,
                miter_limit,
                dash,
                ..
            } => {
                let Some(path_ops) = self.rasterizer.path else {
                    self.failure
                        .get_or_insert(RenderError::Unsupported(RenderFeature::PathStroke));
                    return;
                };
                (path_ops.stroke_commands_transformed)(
                    self,
                    path.commands(),
                    phys_clip,
                    &phys_tf,
                    *width,
                    paint,
                    *opa,
                    *line_cap,
                    *line_join,
                    *miter_limit,
                    dash,
                );
            }
            DrawCommand::Border {
                area,
                color,
                width,
                radius,
                opa,
                ..
            } => {
                let Some(path_ops) = self.rasterizer.path else {
                    self.failure
                        .get_or_insert(RenderError::Unsupported(RenderFeature::PathFill));
                    return;
                };
                (path_ops.stroke_border_transformed)(
                    self, area, color, *width, *radius, *opa, phys_clip, &phys_tf,
                );
            }
            DrawCommand::Line {
                p1,
                p2,
                color,
                width,
                opa,
                ..
            } => {
                if *width <= Fixed::ZERO || *p1 == *p2 || *opa == 0 {
                    return;
                }
                let Some(path_ops) = self.rasterizer.path else {
                    self.failure
                        .get_or_insert(RenderError::Unsupported(RenderFeature::PathStroke));
                    return;
                };
                let commands = [PathCmd::MoveTo(*p1), PathCmd::LineTo(*p2)];
                let paint = Paint::Color(*color);
                (path_ops.stroke_commands_transformed)(
                    self,
                    &commands,
                    phys_clip,
                    &phys_tf,
                    *width,
                    &paint,
                    *opa,
                    crate::render::raster::LineCap::Butt,
                    crate::render::raster::LineJoin::Miter,
                    Fixed::from_int(4),
                    &[],
                );
            }
            DrawCommand::Arc {
                center,
                radius,
                start_angle,
                end_angle,
                color,
                width,
                opa,
                ..
            } => {
                let Some(arc_ops) = self.rasterizer.arc else {
                    self.failure
                        .get_or_insert(RenderError::Unsupported(RenderFeature::Arc));
                    return;
                };
                (arc_ops.draw_arc_transformed)(
                    self,
                    *center,
                    *radius,
                    *start_angle,
                    *end_angle,
                    phys_clip,
                    &phys_tf,
                    *width,
                    color,
                    *opa,
                );
            }
            DrawCommand::GlyphRun {
                pos,
                glyphs,
                font,
                color,
                style,
                opa,
                ..
            } => {
                if self.needs_unsupported_curly_path(glyphs, *style, *opa) {
                    self.failure
                        .get_or_insert(RenderError::Unsupported(RenderFeature::PathStroke));
                    return;
                }
                let eff_opa = style.effective_opa(*opa);
                let run_tf = if style.is_italic() {
                    phys_tf.compose(&italic_shear_transform(pos, font))
                } else {
                    phys_tf
                };
                self.draw_glyph_run_transformed_inner(label::TransformedRun {
                    pos,
                    glyphs,
                    font,
                    transform: &run_tf,
                    clip: phys_clip,
                    color,
                    opacity: eff_opa,
                });
                if style.is_bold() {
                    let bold_pos = Point::new(pos.x + Fixed::ONE, pos.y);
                    self.draw_glyph_run_transformed_inner(label::TransformedRun {
                        pos: &bold_pos,
                        glyphs,
                        font,
                        transform: &run_tf,
                        clip: phys_clip,
                        color,
                        opacity: eff_opa,
                    });
                }
                if style.is_strikethrough() || style.underline_spec().is_some() {
                    let fast_blend_565 = self.rasterizer.quality().fast_blend_565;
                    let origin = self.target_origin;
                    crate::render::text_style::for_each_glyph_decoration(
                        *pos,
                        glyphs,
                        font,
                        *color,
                        *opa,
                        *style,
                        |dec| match dec {
                            crate::render::text_style::GlyphDecoration::Rect {
                                rect,
                                color,
                                opa,
                            } => {
                                if let Some(mut target) = write_pixels(
                                    &mut self.target,
                                    &mut self.failure,
                                    &mut self.blitter_state,
                                ) {
                                    transformed::fill_rect_transformed_with_origin(
                                        &mut target,
                                        rect,
                                        phys_clip,
                                        &phys_tf,
                                        &color,
                                        opa,
                                        fast_blend_565,
                                        origin,
                                    );
                                }
                            }
                            crate::render::text_style::GlyphDecoration::Line {
                                p1,
                                p2,
                                width,
                                color,
                                opa,
                            } => {
                                let Some(path_ops) = self.rasterizer.path else {
                                    self.failure.get_or_insert(RenderError::Unsupported(
                                        RenderFeature::PathStroke,
                                    ));
                                    return;
                                };
                                let commands = [PathCmd::MoveTo(p1), PathCmd::LineTo(p2)];
                                let paint = Paint::Color(color);
                                (path_ops.stroke_commands_transformed)(
                                    self,
                                    &commands,
                                    phys_clip,
                                    &phys_tf,
                                    width,
                                    &paint,
                                    opa,
                                    crate::render::raster::LineCap::Butt,
                                    crate::render::raster::LineJoin::Miter,
                                    Fixed::from_int(4),
                                    &[],
                                );
                            }
                        },
                    );
                }
            }
            DrawCommand::PosedGlyphRun {
                pos,
                glyphs,
                font,
                color,
                style,
                opa,
                ..
            } => self.draw_posed_glyph_run_inner(label::PosedRun {
                pos,
                glyphs: glyphs.glyphs(),
                frames: glyphs.frames(),
                font,
                transform: &phys_tf,
                clip: phys_clip,
                color,
                opacity: style.effective_opa(*opa),
            }),
        }
    }
}

impl<'a> Canvas for SwRenderer<'a> {
    fn fill_path(
        &mut self,
        path: &Path,
        clip: &Rect,
        paint: &Paint,
        opa: u8,
        fill_rule: crate::render::raster::FillRule,
    ) {
        if self.failure.is_some() {
            return;
        }
        let Some(path_ops) = self.rasterizer.path else {
            self.failure
                .get_or_insert(RenderError::Unsupported(RenderFeature::PathFill));
            return;
        };
        if matches!(paint, Paint::LinearGradient(_) | Paint::RadialGradient(_))
            && self.rasterizer.gradient.is_none()
        {
            self.failure
                .get_or_insert(RenderError::Unsupported(RenderFeature::GradientPaint));
            return;
        }
        let phys_clip = self.global_target_clip(*clip);
        let phys_tf = self.viewport.as_transform();
        (path_ops.fill_path_transformed)(self, path, phys_clip, &phys_tf, paint, opa, fill_rule);
    }

    fn stroke_path(
        &mut self,
        path: &Path,
        clip: &Rect,
        width: Fixed,
        paint: &Paint,
        opa: u8,
        cap: crate::render::raster::LineCap,
        join: crate::render::raster::LineJoin,
        miter_limit: Fixed,
        dash: &[Fixed],
    ) {
        if self.failure.is_some() {
            return;
        }
        let Some(path_ops) = self.rasterizer.path else {
            self.failure
                .get_or_insert(RenderError::Unsupported(RenderFeature::PathStroke));
            return;
        };
        if matches!(paint, Paint::LinearGradient(_) | Paint::RadialGradient(_))
            && self.rasterizer.gradient.is_none()
        {
            self.failure
                .get_or_insert(RenderError::Unsupported(RenderFeature::GradientPaint));
            return;
        }
        let phys_clip = self.global_target_clip(*clip);
        let phys_tf = self.viewport.as_transform();
        (path_ops.stroke_commands_transformed)(
            self,
            path.commands(),
            phys_clip,
            &phys_tf,
            width,
            paint,
            opa,
            cap,
            join,
            miter_limit,
            dash,
        );
    }

    fn draw_line(
        &mut self,
        p1: Point,
        p2: Point,
        clip: &Rect,
        width: Fixed,
        color: &Color,
        opa: u8,
    ) {
        if self.failure.is_some() || width <= Fixed::ZERO || p1 == p2 || opa == 0 {
            return;
        }
        if self.try_aligned_line(p1, p2, clip, width, color, opa) {
            return;
        }
        if self.try_crisp_line(p1, p2, clip, width, color, opa) {
            return;
        }
        let Some(path_ops) = self.rasterizer.path else {
            self.failure
                .get_or_insert(RenderError::Unsupported(RenderFeature::PathStroke));
            return;
        };
        let commands = [PathCmd::MoveTo(p1), PathCmd::LineTo(p2)];
        let paint = Paint::Color(*color);
        let phys_clip = self.global_target_clip(*clip);
        let phys_tf = self.viewport.as_transform();
        (path_ops.stroke_commands_transformed)(
            self,
            &commands,
            phys_clip,
            &phys_tf,
            width,
            &paint,
            opa,
            crate::render::raster::LineCap::Butt,
            crate::render::raster::LineJoin::Miter,
            Fixed::from_int(4),
            &[],
        );
    }

    fn draw_arc(
        &mut self,
        center: Point,
        radius: Fixed,
        start_angle: Fixed,
        end_angle: Fixed,
        clip: &Rect,
        width: Fixed,
        color: &Color,
        opa: u8,
    ) {
        if self.failure.is_some() {
            return;
        }
        let Some(arc_ops) = self.rasterizer.arc else {
            self.failure
                .get_or_insert(RenderError::Unsupported(RenderFeature::Arc));
            return;
        };
        let phys_clip = self.global_target_clip(*clip);
        let phys_tf = self.viewport.as_transform();
        (arc_ops.draw_arc_transformed)(
            self,
            center,
            radius,
            start_angle,
            end_angle,
            phys_clip,
            &phys_tf,
            width,
            color,
            opa,
        );
    }

    fn fill_rect(&mut self, area: &Rect, clip: &Rect, color: &Color, radius: Fixed, opa: u8) {
        self.fill_rect_inner(area, clip, color, radius, opa);
    }

    fn push_clip(
        &mut self,
        path: &Path,
        transform: &Transform,
        fill_rule: crate::render::raster::FillRule,
    ) {
        if self.failure.is_some() {
            return;
        }
        let Some(path_ops) = self.rasterizer.path else {
            self.failure
                .get_or_insert(RenderError::Unsupported(RenderFeature::PathClip));
            return;
        };
        let phys_tf = self.viewport.as_transform().compose(transform);
        self.blitter_state.invalidate_solid_fill();
        (path_ops.push_clip)(self, path, &phys_tf, fill_rule);
    }

    fn pop_clip(&mut self) {
        self.blitter_state.invalidate_solid_fill();
        self.scratch.pop_clip();
    }

    fn stroke_rect(
        &mut self,
        area: &Rect,
        clip: &Rect,
        width: Fixed,
        color: &Color,
        radius: Fixed,
        opa: u8,
    ) {
        self.stroke_rect_inner(area, clip, width, color, radius, opa);
    }

    fn blit(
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
        self.blit_inner(src, src_rect, dst, dst_size, clip, opa, radius, composite);
    }

    fn clear(&mut self, area: &crate::types::PhysicalRect, color: &Color) {
        let ox = i32::from(self.target_origin.0);
        let oy = i32::from(self.target_origin.1);
        let x0 = i32::from(area.x()).max(ox);
        let y0 = i32::from(area.y()).max(oy);
        let x1 = i32::from(area.right()).min(ox + i32::from(self.target.width));
        let y1 = i32::from(area.bottom()).min(oy + i32::from(self.target.height));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        if self.scratch.has_clip_mask() {
            self.failure
                .get_or_insert(crate::render::RenderError::InvalidScope);
            return;
        }
        let local_x0 = x0 - ox;
        let local_y0 = y0 - oy;
        let local_x1 = x1 - ox;
        let local_y1 = y1 - oy;
        let Some(local_rect) = crate::types::PhysicalRect::new(
            local_x0 as u16,
            local_y0 as u16,
            (local_x1 - local_x0) as u16,
            (local_y1 - local_y0) as u16,
        ) else {
            return;
        };
        if color.a == 255 {
            if self
                .blitter_state
                .is_redundant_solid_fill(local_rect, *color)
            {
                return;
            }
            let Some(mut target) = write_pixels_raw(&mut self.target, &mut self.failure) else {
                return;
            };
            if self
                .blitter_state
                .try_fill_rect(&mut target, local_rect, *color)
            {
                self.blitter_state.record_solid_fill(local_rect, *color);
                return;
            }
            self.blitter_state.sync();
            rect_fill::overwrite_rect(&mut target, local_x0, local_y0, local_x1, local_y1, color);
            self.blitter_state.record_solid_fill(local_rect, *color);
            return;
        }
        let Some(mut target) =
            write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };
        rect_fill::overwrite_rect(&mut target, local_x0, local_y0, local_x1, local_y1, color);
    }

    fn draw_glyph_run(
        &mut self,
        pos: &Point,
        glyphs: &[textflow::shaping::PositionedGlyph],
        font: &crate::render::font::Font,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        if self.failure.is_some() {
            return;
        }
        self.draw_glyph_run_inner(pos, glyphs, font, clip, color, opa);
    }

    fn draw_posed_glyph_run(
        &mut self,
        pos: &Point,
        glyphs: crate::render::PosedGlyphs<'_>,
        font: &crate::render::font::Font,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        if self.failure.is_some() {
            return;
        }
        let Some(transformed) = self.rasterizer.transformed else {
            self.failure
                .get_or_insert(RenderError::Unsupported(RenderFeature::AffineGeometry));
            return;
        };
        let phys_tf = self.viewport.as_transform();
        let phys_clip = self.global_target_clip(*clip);
        (transformed.draw_posed_glyph_run)(
            self,
            label::PosedRun {
                pos,
                glyphs: glyphs.glyphs(),
                frames: glyphs.frames(),
                font,
                transform: &phys_tf,
                clip: phys_clip,
                color,
                opacity: opa,
            },
        );
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        self.blitter_state.sync();
        self.check_failure()
    }
}

impl SwRenderer<'_> {
    /// If logical quad `q` is an axis-aligned rectangle uniformly scaled from
    /// `area` (or unrounded axis-aligned scaled when `require_uniform == false`),
    /// return `(scaled_logical_rect, uniform_scale_factor)`.
    #[inline]
    fn axis_aligned_quad_rect(
        q: &[Point; 4],
        area: &Rect,
        require_uniform: bool,
    ) -> Option<(Rect, crate::types::Fixed64)> {
        if q[0].y != q[1].y
            || q[1].x != q[2].x
            || q[2].y != q[3].y
            || q[3].x != q[0].x
            || area.w <= Fixed::ZERO
            || area.h <= Fixed::ZERO
        {
            return None;
        }
        let qw = q[1].x - q[0].x;
        let qh = q[2].y - q[0].y;
        if qw <= Fixed::ZERO || qh <= Fixed::ZERO {
            return None;
        }
        let sx = crate::types::Fixed64::from_fixed(qw) / crate::types::Fixed64::from_fixed(area.w);
        let sy = crate::types::Fixed64::from_fixed(qh) / crate::types::Fixed64::from_fixed(area.h);
        if require_uniform && (sx - sy).abs() > crate::types::Fixed64::from_ratio(1, 256) {
            return None;
        }
        Some((
            Rect {
                x: q[0].x,
                y: q[0].y,
                w: qw,
                h: qh,
            },
            sx,
        ))
    }

    // Keep complex admission checks out of the plain submission body.
    #[inline(never)]
    fn dispatch_fill_quad_impl(
        &mut self,
        q: &[Point; 4],
        area: &Rect,
        color: &Color,
        radius: Fixed,
        opa: u8,
        clip: &Rect,
    ) {
        #[cfg(feature = "perf")]
        let t0 = quad_perf::now();
        // Axis-aligned uniformly scaled rectangle (e.g. button press `scale = 0.88`):
        // route to `fill_rect_inner` in logical coordinates so rounded pills and
        // circles use the exact same 4×4 supersampled circular AA + SIMD interior
        // fast path as unscaled `scale = 1.0` rectangles at any HiDPI scale.
        if let Some((scaled_area, scale_factor)) =
            Self::axis_aligned_quad_rect(q, area, radius != Fixed::ZERO)
        {
            let clamped_local_r = radius.max(Fixed::ZERO).min(area.w / 2).min(area.h / 2);
            let scaled_r = (crate::types::Fixed64::from_fixed(clamped_local_r) * scale_factor)
                .to_fixed()
                .min(scaled_area.w / 2)
                .min(scaled_area.h / 2);
            self.fill_rect_inner(&scaled_area, clip, color, scaled_r, opa);
            #[cfg(feature = "perf")]
            quad_perf::add_fill(quad_perf::now().wrapping_sub(t0));
            return;
        }
        let phys_clip = self.global_target_clip(*clip);
        let phys_q = [
            self.viewport.point_to_physical(q[0]),
            self.viewport.point_to_physical(q[1]),
            self.viewport.point_to_physical(q[2]),
            self.viewport.point_to_physical(q[3]),
        ];
        let s = self.viewport.scale();
        let origin = self.target_origin;
        let clip_mask = self.scratch.active_clip_mask();
        let Some(mut target) =
            write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };
        quad::fill_rect_quad_with_origin(
            &mut target,
            &phys_q,
            phys_clip,
            color,
            radius * s,
            area.w * s,
            area.h * s,
            opa,
            clip_mask,
            origin,
        );
        #[cfg(feature = "perf")]
        quad_perf::add_fill(quad_perf::now().wrapping_sub(t0));
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn dispatch_blit_quad_impl(
        &mut self,
        q: &[Point; 4],
        texture: &Texture,
        src_rect: Option<Rect>,
        size: Point,
        clip: &Rect,
        radius: Fixed,
        opa: u8,
        composite: CompositeMode,
    ) {
        let Some(pixels) = self.source_pixels(texture) else {
            return;
        };
        let resolved = texture.resolve_src_rect(src_rect);
        self.dispatch_blit_quad_pixels_impl(
            q,
            &pixels,
            texture.alpha_mode,
            resolved,
            size,
            clip,
            radius,
            opa,
            composite,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_blit_quad_pixels_impl(
        &mut self,
        q: &[Point; 4],
        pixels: &TexturePixels<'_>,
        src_alpha_mode: AlphaMode,
        src_rect: Rect,
        size: Point,
        clip: &Rect,
        radius: Fixed,
        opa: u8,
        composite: CompositeMode,
    ) {
        #[cfg(feature = "perf")]
        let t0 = quad_perf::now();
        // Axis-aligned scaled/slid blit (e.g. `OffscreenRender` enter/exit spring
        // slide + scale + fade, or scaled `Image`): route directly to
        // `blit_pixels_inner` so `snap_pixels` hits hardware `PixelBlitter` /
        // 32-bit Q16.16 DDA and non-snapped `STANDARD` hits `blit_fractional` /
        // `blit_rgba::try_fractional` without projective `Transform3D::inverse()`
        // or per-pixel `i128` multiplies.
        let local_area = Rect::new(Fixed::ZERO, Fixed::ZERO, size.x, size.y);
        let require_uniform = radius != Fixed::ZERO
            || (!self.rasterizer.quality().snap_pixels && !self.blitter_state.has_blitter());
        if let Some((scaled_area, scale_factor)) =
            Self::axis_aligned_quad_rect(q, &local_area, require_uniform)
        {
            let clamped_local_r = radius
                .max(Fixed::ZERO)
                .min(local_area.w / 2)
                .min(local_area.h / 2);
            let scaled_r = (crate::types::Fixed64::from_fixed(clamped_local_r) * scale_factor)
                .to_fixed()
                .min(scaled_area.w / 2)
                .min(scaled_area.h / 2);
            self.blit_pixels_inner(
                pixels,
                src_alpha_mode,
                &src_rect,
                Point::new(scaled_area.x, scaled_area.y),
                Point::new(scaled_area.w, scaled_area.h),
                clip,
                opa,
                scaled_r,
                composite,
            );
            #[cfg(feature = "perf")]
            quad_perf::add_blit(quad_perf::now().wrapping_sub(t0));
            return;
        }
        let phys_clip = self.global_target_clip(*clip);
        let phys_q = [
            self.viewport.point_to_physical(q[0]),
            self.viewport.point_to_physical(q[1]),
            self.viewport.point_to_physical(q[2]),
            self.viewport.point_to_physical(q[3]),
        ];
        let scale = self.viewport.scale();
        let origin = self.target_origin;
        let clip_mask = self.scratch.active_clip_mask();
        let fast_blend_565 = self.rasterizer.quality().fast_blend_565;
        let Some(mut target) =
            write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };
        quad::blit_quad_with_origin(
            &mut target,
            pixels,
            src_rect,
            &phys_q,
            phys_clip,
            Point {
                x: size.x * scale,
                y: size.y * scale,
            },
            radius * scale,
            opa,
            composite,
            clip_mask,
            fast_blend_565,
            origin,
        );
        #[cfg(feature = "perf")]
        quad_perf::add_blit(quad_perf::now().wrapping_sub(t0));
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn dispatch_border_quad_impl(
        &mut self,
        q: &[Point; 4],
        area: &Rect,
        color: &Color,
        width: Fixed,
        radius: Fixed,
        opa: u8,
        clip: &Rect,
    ) {
        if let Some((scaled_area, scale_factor)) = Self::axis_aligned_quad_rect(q, area, true) {
            let scaled_w = (crate::types::Fixed64::from_fixed(width) * scale_factor).to_fixed();
            let clamped_local_r = radius.max(Fixed::ZERO).min(area.w / 2).min(area.h / 2);
            let scaled_r = (crate::types::Fixed64::from_fixed(clamped_local_r) * scale_factor)
                .to_fixed()
                .min(scaled_area.w / 2)
                .min(scaled_area.h / 2);
            self.stroke_rect_inner(&scaled_area, clip, scaled_w, color, scaled_r, opa);
            return;
        }
        let phys_clip = self.global_target_clip(*clip);
        let phys_q = [
            self.viewport.point_to_physical(q[0]),
            self.viewport.point_to_physical(q[1]),
            self.viewport.point_to_physical(q[2]),
            self.viewport.point_to_physical(q[3]),
        ];
        let s = self.viewport.scale();
        let origin = self.target_origin;
        let clip_mask = self.scratch.active_clip_mask();
        let Some(mut target) =
            write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };
        quad::stroke_rect_quad_with_origin(
            &mut target,
            &phys_q,
            phys_clip,
            color,
            width * s,
            radius * s,
            opa,
            clip_mask,
            origin,
        );
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn dispatch_fill(
        &mut self,
        area: &Rect,
        color: &Color,
        radius: Fixed,
        opa: u8,
        tx: Fixed,
        ty: Fixed,
        clip: &Rect,
    ) {
        #[cfg(feature = "perf")]
        let t0 = self.perf.as_ref().map(|p| (p.clock)());
        let area = offset_rect(area, tx, ty);
        self.fill_rect(&area, clip, color, radius, opa);
        #[cfg(feature = "perf")]
        if let (Some(t0), Some(p)) = (t0, self.perf.as_mut()) {
            p.fill += (p.clock)() - t0;
            p.count_fill += 1;
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn dispatch_border(
        &mut self,
        area: &Rect,
        color: &Color,
        width: Fixed,
        radius: Fixed,
        opa: u8,
        tx: Fixed,
        ty: Fixed,
        clip: &Rect,
    ) {
        #[cfg(feature = "perf")]
        let t0 = self.perf.as_ref().map(|p| (p.clock)());
        let area = offset_rect(area, tx, ty);
        self.stroke_rect(&area, clip, width, color, radius, opa);
        #[cfg(feature = "perf")]
        if let (Some(t0), Some(p)) = (t0, self.perf.as_mut()) {
            p.stroke += (p.clock)() - t0;
            p.count_stroke += 1;
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn dispatch_blit(
        &mut self,
        pos: &Point,
        size: Point,
        texture: &Texture,
        src_rect: Option<Rect>,
        tx: Fixed,
        ty: Fixed,
        clip: &Rect,
        opa: u8,
        radius: Fixed,
        composite: CompositeMode,
    ) {
        #[cfg(feature = "perf")]
        let t0 = self.perf.as_ref().map(|p| (p.clock)());
        let src_rect = texture.resolve_src_rect(src_rect);
        let pos = offset_point(pos, tx, ty);
        self.blit(texture, &src_rect, pos, size, clip, opa, radius, composite);
        #[cfg(feature = "perf")]
        if let (Some(t0), Some(p)) = (t0, self.perf.as_mut()) {
            p.blit += (p.clock)() - t0;
            p.count_blit += 1;
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn dispatch_glyph_run(
        &mut self,
        pos: &Point,
        glyphs: &[textflow::shaping::PositionedGlyph],
        font: &crate::render::font::Font,
        color: &Color,
        opa: u8,
        tx: Fixed,
        ty: Fixed,
        clip: &Rect,
    ) {
        #[cfg(feature = "perf")]
        let t0 = self.perf.as_ref().map(|p| (p.clock)());
        let pos = offset_point(pos, tx, ty);
        self.draw_glyph_run(&pos, glyphs, font, clip, color, opa);
        #[cfg(feature = "perf")]
        if let (Some(t0), Some(p)) = (t0, self.perf.as_mut()) {
            p.label += (p.clock)() - t0;
            p.count_label += 1;
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn dispatch_line(
        &mut self,
        p1: &Point,
        p2: &Point,
        color: &Color,
        width: Fixed,
        opa: u8,
        tx: Fixed,
        ty: Fixed,
        clip: &Rect,
    ) {
        #[cfg(feature = "perf")]
        let t0 = self.perf.as_ref().map(|p| (p.clock)());
        let p1 = offset_point(p1, tx, ty);
        let p2 = offset_point(p2, tx, ty);
        self.draw_line(p1, p2, clip, width, color, opa);
        #[cfg(feature = "perf")]
        if let (Some(t0), Some(p)) = (t0, self.perf.as_mut()) {
            p.stroke += (p.clock)() - t0;
            p.count_stroke += 1;
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn dispatch_arc(
        &mut self,
        center: &Point,
        radius: Fixed,
        start_angle: Fixed,
        end_angle: Fixed,
        color: &Color,
        width: Fixed,
        opa: u8,
        tx: Fixed,
        ty: Fixed,
        clip: &Rect,
    ) {
        #[cfg(feature = "perf")]
        let t0 = self.perf.as_ref().map(|p| (p.clock)());
        let center = offset_point(center, tx, ty);
        self.draw_arc(
            center,
            radius,
            start_angle,
            end_angle,
            clip,
            width,
            color,
            opa,
        );
        #[cfg(feature = "perf")]
        if let (Some(t0), Some(p)) = (t0, self.perf.as_mut()) {
            p.stroke += (p.clock)() - t0;
            p.count_stroke += 1;
        }
    }
}

impl SwRenderer<'_> {
    #[inline(never)]
    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        request.validate_projection()?;
        request.validate_texture()?;
        request.validate_write_boundary(self.viewport)?;
        if !request.projective.is_identity() {
            self.preflight_projective(request.command, &request.clip, &request.projective)
                .map_err(RenderError::from)?;
            return Ok(RenderRoute::Native);
        }
        self.validate_affine_draw(request.command)?;
        Ok(RenderRoute::Native)
    }

    fn validate_gradient_paint(
        &self,
        paint: &Paint,
        draw: Transform,
        bbox: Option<Rect>,
    ) -> Result<(), RenderError> {
        if !matches!(paint, Paint::LinearGradient(_) | Paint::RadialGradient(_)) {
            return Ok(());
        }
        let gradient = self
            .rasterizer
            .gradient
            .ok_or(RenderError::Unsupported(RenderFeature::GradientPaint))?;
        let Some(bbox) = bbox else {
            return Err(RenderError::InvalidGeometry);
        };
        if !(gradient.validate)(paint, draw, bbox) {
            return Err(RenderError::InvalidGeometry);
        }
        Ok(())
    }

    #[inline]
    fn needs_unsupported_curly_path(
        &self,
        glyphs: &[textflow::shaping::PositionedGlyph],
        style: crate::render::GlyphStyle,
        opa: u8,
    ) -> bool {
        self.rasterizer.path.is_none()
            && opa != 0
            && !glyphs.is_empty()
            && style
                .underline_spec()
                .is_some_and(|ul| ul.style == crate::render::text_style::UnderlineStyle::Curly)
    }

    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn draw_glyph_decorations(
        &mut self,
        pos: Point,
        glyphs: &[textflow::shaping::PositionedGlyph],
        font: &crate::render::font::Font,
        color: Color,
        opa: u8,
        style: crate::render::GlyphStyle,
        clip: &Rect,
    ) {
        crate::render::text_style::for_each_glyph_decoration(
            pos,
            glyphs,
            font,
            color,
            opa,
            style,
            |dec| match dec {
                crate::render::text_style::GlyphDecoration::Rect { rect, color, opa } => {
                    self.fill_rect_inner(&rect, clip, &color, Fixed::ZERO, opa);
                }
                crate::render::text_style::GlyphDecoration::Line {
                    p1,
                    p2,
                    width,
                    color,
                    opa,
                } => {
                    if self.failure.is_some() || width <= Fixed::ZERO || p1 == p2 || opa == 0 {
                        return;
                    }
                    let Some(path_ops) = self.rasterizer.path else {
                        self.failure
                            .get_or_insert(RenderError::Unsupported(RenderFeature::PathStroke));
                        return;
                    };
                    let commands = [PathCmd::MoveTo(p1), PathCmd::LineTo(p2)];
                    let paint = Paint::Color(color);
                    let phys_clip = self.global_target_clip(*clip);
                    let phys_tf = self.viewport.as_transform();
                    (path_ops.stroke_commands_transformed)(
                        self,
                        &commands,
                        phys_clip,
                        &phys_tf,
                        width,
                        &paint,
                        opa,
                        crate::render::raster::LineCap::Butt,
                        crate::render::raster::LineJoin::Miter,
                        Fixed::from_int(4),
                        &[],
                    );
                }
            },
        );
    }

    fn validate_glyph_run_sdf(
        &self,
        glyphs: &[textflow::shaping::PositionedGlyph],
        font: &crate::render::font::Font,
        scale: Fixed,
        opa: u8,
    ) -> Result<(), RenderError> {
        if self.rasterizer.sdf_font.is_some() || opa == 0 || glyphs.is_empty() {
            return Ok(());
        }
        let requested_size = font.size.max(1);
        let output_ppem = crate::render::font::output_ppem(requested_size, scale);
        for glyph in glyphs {
            let is_sdf = font
                .with_raster_for_output(glyph.glyph_id(), requested_size, output_ppem, |raster| {
                    raster
                        .region
                        .is_some_and(|region| region.width() != 0 && region.height() != 0)
                        && matches!(
                            raster.representation.kind(),
                            ::mirx::font::FontRepresentationKind::SignedDistance { .. }
                        )
                })
                .unwrap_or(false);
            if is_sdf {
                return Err(RenderError::Unsupported(RenderFeature::SdfFont));
            }
        }
        Ok(())
    }

    fn validate_affine_draw(&self, command: &DrawCommand<'_>) -> Result<(), RenderError> {
        use crate::types::TransformClass;

        if matches!(
            command,
            DrawCommand::Fill { quad: Some(_), .. }
                | DrawCommand::Border { quad: Some(_), .. }
                | DrawCommand::Blit { quad: Some(_), .. }
        ) {
            if self.rasterizer.transformed.is_none() {
                return Err(RenderError::Unsupported(RenderFeature::AffineGeometry));
            }
            return Ok(());
        }

        let tf = command.transform();
        let class = tf.classify();
        let axis_aligned = matches!(class, TransformClass::Identity | TransformClass::Translate);
        if !axis_aligned && self.rasterizer.transformed.is_none() {
            return Err(RenderError::Unsupported(RenderFeature::AffineGeometry));
        }

        match command {
            DrawCommand::PushClip { .. } => {
                if self.rasterizer.path.is_none() {
                    return Err(RenderError::Unsupported(RenderFeature::PathClip));
                }
            }
            DrawCommand::PopClip => {}
            DrawCommand::ApplyBlur { .. } => {
                if self.rasterizer.blur.is_none() {
                    return Err(RenderError::Unsupported(RenderFeature::Blur));
                }
            }
            DrawCommand::Fill { .. } => {}
            DrawCommand::Border { .. } => {
                if !axis_aligned && self.rasterizer.path.is_none() {
                    return Err(RenderError::Unsupported(RenderFeature::PathFill));
                }
            }
            DrawCommand::Blit {
                radius,
                composite,
                opa,
                ..
            } => {
                if !axis_aligned {
                    if *radius != Fixed::ZERO {
                        return Err(RenderError::Unsupported(RenderFeature::RoundedBlit));
                    }
                    if *composite != CompositeMode::SourceOver {
                        return Err(RenderError::Unsupported(RenderFeature::Composite(
                            *composite,
                        )));
                    }
                    if *opa != 255 {
                        return Err(RenderError::Unsupported(RenderFeature::BlitOpacity));
                    }
                }
            }
            DrawCommand::GlyphRun {
                glyphs,
                font,
                style,
                transform,
                opa,
                ..
            } => {
                if self.needs_unsupported_curly_path(glyphs, *style, *opa) {
                    return Err(RenderError::Unsupported(RenderFeature::PathStroke));
                }
                let scale = if axis_aligned {
                    self.viewport.scale()
                } else {
                    self.viewport
                        .as_transform()
                        .compose(transform)
                        .raster_scale()
                };
                self.validate_glyph_run_sdf(glyphs, font, scale, *opa)?;
            }
            DrawCommand::PosedGlyphRun {
                glyphs,
                font,
                transform,
                opa,
                ..
            } => {
                if self.rasterizer.transformed.is_none() {
                    return Err(RenderError::Unsupported(RenderFeature::AffineGeometry));
                }
                let scale = self
                    .viewport
                    .as_transform()
                    .compose(transform)
                    .raster_scale();
                self.validate_glyph_run_sdf(glyphs.glyphs(), font, scale, *opa)?;
            }
            DrawCommand::Line {
                p1, p2, width, opa, ..
            } => {
                if *width > Fixed::ZERO && *p1 != *p2 && *opa != 0 && self.rasterizer.path.is_none()
                {
                    if !axis_aligned {
                        return Err(RenderError::Unsupported(RenderFeature::PathStroke));
                    }
                    let (tx, ty) = match class {
                        TransformClass::Identity => (Fixed::ZERO, Fixed::ZERO),
                        TransformClass::Translate => (tf.tx, tf.ty),
                        _ => unreachable!(),
                    };
                    let p1 = offset_point(p1, tx, ty);
                    let p2 = offset_point(p2, tx, ty);
                    if self.aligned_line_rect(p1, p2, *width).is_none() {
                        return Err(RenderError::Unsupported(RenderFeature::PathStroke));
                    }
                }
            }
            DrawCommand::Arc {
                radius,
                start_angle,
                end_angle,
                color,
                width,
                opa,
                transform,
                ..
            } => {
                let arc = self
                    .rasterizer
                    .arc
                    .ok_or(RenderError::Unsupported(RenderFeature::Arc))?;
                if self.rasterizer.path.is_none() {
                    let phys_tf = self.viewport.as_transform().compose(transform);
                    if (arc.needs_path_fallback)(
                        self,
                        *radius,
                        *start_angle,
                        *end_angle,
                        *width,
                        &phys_tf,
                        color.a,
                        *opa,
                    ) {
                        return Err(RenderError::Unsupported(RenderFeature::PathStroke));
                    }
                }
            }
            DrawCommand::FillPath {
                path,
                paint,
                transform,
                ..
            } => {
                if self.rasterizer.path.is_none() {
                    return Err(RenderError::Unsupported(RenderFeature::PathFill));
                }
                let draw = self.viewport.as_transform().compose(transform);
                self.validate_gradient_paint(paint, draw, path.bbox())?;
            }
            DrawCommand::StrokePath {
                path,
                paint,
                transform,
                width,
                ..
            } => {
                if self.rasterizer.path.is_none() {
                    return Err(RenderError::Unsupported(RenderFeature::PathStroke));
                }
                let bbox = path.bbox().map(|bbox| {
                    let half = *width / 2;
                    Rect::new(
                        bbox.x - half,
                        bbox.y - half,
                        bbox.w + *width,
                        bbox.h + *width,
                    )
                });
                let draw = self.viewport.as_transform().compose(transform);
                self.validate_gradient_paint(paint, draw, bbox)?;
            }
        }
        Ok(())
    }

    fn submit_raw(&mut self, request: &DrawRequest<'_, '_>) -> Result<(), RenderError> {
        let saved = self.physical_clip;
        request.validate_write_boundary(self.viewport)?;
        self.physical_clip = request.physical_clip;
        let result = self.submit_clipped(request);
        self.physical_clip = saved;
        result
    }

    fn submit_clipped(&mut self, request: &DrawRequest<'_, '_>) -> Result<(), RenderError> {
        self.check_failure()?;
        request.validate_projection()?;
        request.validate_texture()?;
        if !request.projective.is_identity() {
            return self.draw_projective(request.command, &request.clip, &request.projective);
        }
        self.validate_affine_draw(request.command)?;
        self.draw(request.command, &request.clip);
        self.check_failure()
    }

    fn output_scale(&self) -> Fixed {
        self.viewport.scale()
    }

    fn plan_scope(&self, bounds: &Rect) -> Result<FallbackRegion, RenderError> {
        FallbackRegion::from_logical_bounds(*bounds, self.viewport, Some(usize::MAX))
    }

    pub(crate) fn draw(&mut self, cmd: &DrawCommand, clip: &Rect) {
        use crate::types::TransformClass;

        if self.failure.is_some() {
            return;
        }
        // Quad fast paths short-circuit before the translate/transform branch.
        if let DrawCommand::Fill {
            area,
            quad: Some(q),
            color,
            opa,
            radius,
            ..
        } = cmd
        {
            #[cfg(feature = "perf")]
            crate::trace_span!("sw.fill_quad");
            let Some(transformed) = self.rasterizer.transformed else {
                self.failure
                    .get_or_insert(RenderError::Unsupported(RenderFeature::AffineGeometry));
                return;
            };
            (transformed.dispatch_fill_quad)(self, q, area, color, *radius, *opa, clip);
            return;
        }
        if let DrawCommand::Blit {
            quad: Some(q),
            texture,
            src_rect,
            size,
            radius,
            opa,
            composite,
            ..
        } = cmd
        {
            #[cfg(feature = "perf")]
            crate::trace_span!("sw.blit_quad");
            let Some(transformed) = self.rasterizer.transformed else {
                self.failure
                    .get_or_insert(RenderError::Unsupported(RenderFeature::AffineGeometry));
                return;
            };
            (transformed.dispatch_blit_quad)(
                self, q, texture, *src_rect, *size, clip, *radius, *opa, *composite,
            );
            return;
        }
        if let DrawCommand::Border {
            area,
            quad: Some(q),
            color,
            width,
            radius,
            opa,
            ..
        } = cmd
        {
            #[cfg(feature = "perf")]
            crate::trace_span!("sw.border_quad");
            let Some(transformed) = self.rasterizer.transformed else {
                self.failure
                    .get_or_insert(RenderError::Unsupported(RenderFeature::AffineGeometry));
                return;
            };
            (transformed.dispatch_border_quad)(self, q, area, color, *width, *radius, *opa, clip);
            return;
        }

        let tf = cmd.transform();
        let class = tf.classify();
        if !matches!(class, TransformClass::Identity | TransformClass::Translate) {
            #[cfg(feature = "perf")]
            crate::trace_span!("sw.transformed");
            let Some(transformed) = self.rasterizer.transformed else {
                self.failure
                    .get_or_insert(RenderError::Unsupported(RenderFeature::AffineGeometry));
                return;
            };
            (transformed.draw_transformed)(self, cmd, clip, &tf);
            return;
        }
        let (tx, ty) = match class {
            TransformClass::Identity => (Fixed::ZERO, Fixed::ZERO),
            TransformClass::Translate => (tf.tx, tf.ty),
            _ => unreachable!(),
        };
        match cmd {
            DrawCommand::PushClip {
                path,
                transform,
                fill_rule,
            } => {
                #[cfg(feature = "perf")]
                crate::trace_span!("sw.push_clip");
                let Some(path_ops) = self.rasterizer.path else {
                    self.failure
                        .get_or_insert(RenderError::Unsupported(RenderFeature::PathClip));
                    return;
                };
                let phys_tf = self.viewport.as_transform().compose(transform);
                self.blitter_state.invalidate_solid_fill();
                (path_ops.push_clip)(self, path, &phys_tf, *fill_rule);
            }
            DrawCommand::PopClip => {
                #[cfg(feature = "perf")]
                crate::trace_span!("sw.pop_clip");
                self.pop_clip();
            }
            DrawCommand::ApplyBlur { alpha, region } => {
                #[cfg(feature = "perf")]
                crate::trace_span!("sw.apply_blur");
                self.apply_blur_inner(*alpha, *region);
            }
            DrawCommand::Fill {
                area,
                color,
                radius,
                opa,
                ..
            } => {
                #[cfg(feature = "perf")]
                crate::trace_span!("sw.fill");
                self.dispatch_fill(area, color, *radius, *opa, tx, ty, clip);
            }
            DrawCommand::Border {
                area,
                color,
                width,
                radius,
                opa,
                ..
            } => {
                #[cfg(feature = "perf")]
                crate::trace_span!("sw.border");
                self.dispatch_border(area, color, *width, *radius, *opa, tx, ty, clip);
            }
            DrawCommand::Blit {
                pos,
                size,
                texture,
                src_rect,
                opa,
                radius,
                composite,
                ..
            } => {
                crate::trace_span!("sw.blit");
                self.dispatch_blit(
                    pos, *size, texture, *src_rect, tx, ty, clip, *opa, *radius, *composite,
                );
            }
            DrawCommand::GlyphRun {
                pos,
                glyphs,
                font,
                color,
                style,
                opa,
                ..
            } => {
                #[cfg(feature = "perf")]
                crate::trace_span!("sw.glyph_run");
                if self.needs_unsupported_curly_path(glyphs, *style, *opa) {
                    self.failure
                        .get_or_insert(RenderError::Unsupported(RenderFeature::PathStroke));
                    return;
                }
                let eff_opa = style.effective_opa(*opa);
                if style.is_italic()
                    && let Some(transformed) = self.rasterizer.transformed
                {
                    let run_pos = offset_point(pos, tx, ty);
                    let phys_tf = self
                        .viewport
                        .as_transform()
                        .compose(&italic_shear_transform(&run_pos, font));
                    let phys_clip = self.global_target_clip(*clip);
                    (transformed.draw_glyph_run_transformed)(
                        self,
                        label::TransformedRun {
                            pos: &run_pos,
                            glyphs,
                            font,
                            transform: &phys_tf,
                            clip: phys_clip,
                            color,
                            opacity: eff_opa,
                        },
                    );
                    if style.is_bold() {
                        let bold_pos = Point::new(run_pos.x + Fixed::ONE, run_pos.y);
                        (transformed.draw_glyph_run_transformed)(
                            self,
                            label::TransformedRun {
                                pos: &bold_pos,
                                glyphs,
                                font,
                                transform: &phys_tf,
                                clip: phys_clip,
                                color,
                                opacity: eff_opa,
                            },
                        );
                    }
                } else {
                    self.dispatch_glyph_run(pos, glyphs, font, color, eff_opa, tx, ty, clip);
                    if style.is_bold() {
                        self.dispatch_glyph_run(
                            pos,
                            glyphs,
                            font,
                            color,
                            eff_opa,
                            tx + Fixed::ONE,
                            ty,
                            clip,
                        );
                    }
                }
                if style.is_strikethrough() || style.underline_spec().is_some() {
                    let run_pos = offset_point(pos, tx, ty);
                    self.draw_glyph_decorations(run_pos, glyphs, font, *color, *opa, *style, clip);
                }
            }
            DrawCommand::PosedGlyphRun {
                pos,
                glyphs,
                font,
                color,
                style,
                opa,
                transform,
            } => {
                #[cfg(feature = "perf")]
                crate::trace_span!("sw.posed_glyph_run");
                let Some(transformed) = self.rasterizer.transformed else {
                    self.failure
                        .get_or_insert(RenderError::Unsupported(RenderFeature::AffineGeometry));
                    return;
                };
                let phys_tf = self.viewport.as_transform().compose(transform);
                (transformed.draw_posed_glyph_run)(
                    self,
                    label::PosedRun {
                        pos,
                        glyphs: glyphs.glyphs(),
                        frames: glyphs.frames(),
                        font,
                        transform: &phys_tf,
                        clip: self.global_target_clip(*clip),
                        color,
                        opacity: style.effective_opa(*opa),
                    },
                );
            }
            DrawCommand::Line {
                p1,
                p2,
                color,
                width,
                opa,
                ..
            } => {
                #[cfg(feature = "perf")]
                crate::trace_span!("sw.line");
                self.dispatch_line(p1, p2, color, *width, *opa, tx, ty, clip);
            }
            DrawCommand::Arc {
                center,
                radius,
                start_angle,
                end_angle,
                color,
                width,
                opa,
                ..
            } => {
                #[cfg(feature = "perf")]
                crate::trace_span!("sw.arc");
                self.dispatch_arc(
                    center,
                    *radius,
                    *start_angle,
                    *end_angle,
                    color,
                    *width,
                    *opa,
                    tx,
                    ty,
                    clip,
                );
            }
            DrawCommand::FillPath {
                path,
                paint,
                opa,
                fill_rule,
                ..
            } => {
                #[cfg(feature = "perf")]
                crate::trace_span!("sw.fill_path");
                let Some(path_ops) = self.rasterizer.path else {
                    self.failure
                        .get_or_insert(RenderError::Unsupported(RenderFeature::PathFill));
                    return;
                };
                let phys_tf = if tx == Fixed::ZERO && ty == Fixed::ZERO {
                    self.viewport.as_transform()
                } else {
                    self.viewport
                        .as_transform()
                        .compose(&Transform::translate(tx, ty))
                };
                let phys_clip = self.global_target_clip(*clip);
                (path_ops.fill_path_transformed)(
                    self, path, phys_clip, &phys_tf, paint, *opa, *fill_rule,
                );
            }
            DrawCommand::StrokePath {
                path,
                paint,
                width,
                opa,
                line_cap,
                line_join,
                miter_limit,
                dash,
                ..
            } => {
                #[cfg(feature = "perf")]
                crate::trace_span!("sw.stroke_path");
                let Some(path_ops) = self.rasterizer.path else {
                    self.failure
                        .get_or_insert(RenderError::Unsupported(RenderFeature::PathStroke));
                    return;
                };
                let phys_tf = if tx == Fixed::ZERO && ty == Fixed::ZERO {
                    self.viewport.as_transform()
                } else {
                    self.viewport
                        .as_transform()
                        .compose(&Transform::translate(tx, ty))
                };
                let phys_clip = self.global_target_clip(*clip);
                (path_ops.stroke_commands_transformed)(
                    self,
                    path.commands(),
                    phys_clip,
                    &phys_tf,
                    *width,
                    paint,
                    *opa,
                    *line_cap,
                    *line_join,
                    *miter_limit,
                    dash,
                );
            }
        }
    }

    pub(crate) fn preflight_projective(
        &self,
        cmd: &DrawCommand,
        clip: &Rect,
        projective: &Transform3D,
    ) -> Result<(), ProjectiveDrawError> {
        let projection = self
            .rasterizer
            .projection
            .ok_or(ProjectiveDrawError::Unsupported)?;
        (projection.validate)(self, cmd, clip, projective)
    }

    pub(crate) fn draw_projective(
        &mut self,
        cmd: &DrawCommand,
        clip: &Rect,
        projective: &Transform3D,
    ) -> Result<(), RenderError> {
        let projection = self
            .rasterizer
            .projection
            .ok_or(ProjectiveDrawError::Unsupported)?;
        (projection.draw)(self, cmd, clip, projective)
    }

    // Projective drawing has its own stack workspace and dispatch table.
    #[inline(never)]
    fn paint_projection(
        &mut self,
        cmd: &DrawCommand,
        clip: &Rect,
        projective: &Transform3D,
    ) -> Result<(), RenderError> {
        self.check_failure()?;
        self.validate_projection(cmd, clip, projective)?;
        if projective.is_identity() && self.target_origin == (0, 0) {
            self.draw(cmd, clip);
            return self.check_failure();
        }
        let logical = projective.compose(&Transform3D::from_affine(cmd.transform()));
        match cmd {
            DrawCommand::Fill {
                area,
                color,
                radius,
                opa,
                ..
            } => {
                let quad = logical
                    .apply_rect(*area)
                    .ok_or(ProjectiveDrawError::InvalidProjection)?;
                self.dispatch_fill_quad_impl(&quad, area, color, *radius, *opa, clip);
            }
            DrawCommand::Border {
                area,
                color,
                width,
                radius,
                opa,
                ..
            } => {
                let quad = logical
                    .apply_rect(*area)
                    .ok_or(ProjectiveDrawError::InvalidProjection)?;
                self.dispatch_border_quad_impl(&quad, area, color, *width, *radius, *opa, clip);
            }
            DrawCommand::Blit {
                pos,
                size,
                texture,
                src_rect,
                opa,
                radius,
                composite,
                ..
            } => {
                let quad = logical
                    .apply_rect(Rect {
                        x: pos.x,
                        y: pos.y,
                        w: size.x,
                        h: size.y,
                    })
                    .ok_or(ProjectiveDrawError::InvalidProjection)?;
                self.dispatch_blit_quad_impl(
                    &quad, texture, *src_rect, *size, clip, *radius, *opa, *composite,
                );
            }
            DrawCommand::GlyphRun {
                pos,
                transform,
                glyphs,
                font,
                color,
                style,
                opa,
            } => {
                let eff_opa = style.effective_opa(*opa);
                let run_logical = if style.is_italic() {
                    logical.compose(&Transform3D::from_affine(italic_shear_transform(pos, font)))
                } else {
                    logical
                };
                let physical =
                    Transform3D::from_affine(self.viewport.as_transform()).compose(&run_logical);
                let phys_clip = self.global_target_clip(*clip);
                self.draw_glyph_run_projective_inner(label::ProjectiveRun {
                    pos,
                    glyphs,
                    font,
                    transform: &physical,
                    clip: phys_clip,
                    color,
                    opacity: eff_opa,
                });
                if style.is_bold() {
                    let bold_pos = Point::new(pos.x + Fixed::ONE, pos.y);
                    self.draw_glyph_run_projective_inner(label::ProjectiveRun {
                        pos: &bold_pos,
                        glyphs,
                        font,
                        transform: &physical,
                        clip: phys_clip,
                        color,
                        opacity: eff_opa,
                    });
                }
                if !style.is_plain() {
                    crate::render::text_style::for_each_glyph_decoration(
                        *pos,
                        glyphs,
                        font,
                        *color,
                        *opa,
                        *style,
                        |dec| {
                            let cmd = match dec {
                                crate::render::text_style::GlyphDecoration::Rect {
                                    rect,
                                    color,
                                    opa,
                                } => DrawCommand::Fill {
                                    area: rect,
                                    transform: *transform,
                                    quad: None,
                                    color,
                                    radius: Fixed::ZERO,
                                    opa,
                                },
                                crate::render::text_style::GlyphDecoration::Line {
                                    p1,
                                    p2,
                                    width,
                                    color,
                                    opa,
                                } => DrawCommand::Line {
                                    p1,
                                    p2,
                                    transform: *transform,
                                    color,
                                    width,
                                    opa,
                                },
                            };
                            let _ = self.draw_projective(&cmd, clip, projective);
                        },
                    );
                }
            }
            DrawCommand::PosedGlyphRun {
                pos,
                transform,
                glyphs,
                font,
                color,
                style,
                opa,
            } => {
                let physical_projective =
                    Transform3D::from_affine(self.viewport.as_transform()).compose(projective);
                self.draw_posed_glyph_run_projective_inner(label::ProjectivePosedRun {
                    pos,
                    glyphs: glyphs.glyphs(),
                    frames: glyphs.frames(),
                    font,
                    command_transform: transform,
                    projective_transform: &physical_projective,
                    clip: self.global_target_clip(*clip),
                    color,
                    opacity: style.effective_opa(*opa),
                });
            }
            DrawCommand::FillPath {
                path,
                paint,
                opa,
                fill_rule,
                ..
            } => {
                let physical =
                    Transform3D::from_affine(self.viewport.as_transform()).compose(&logical);
                self.fill_path_projective(
                    path,
                    &physical,
                    self.global_target_clip(*clip),
                    paint,
                    *opa,
                    *fill_rule,
                )?;
            }
            DrawCommand::StrokePath {
                path,
                transform,
                paint,
                width,
                opa,
                line_cap,
                line_join,
                miter_limit,
                dash,
            } => {
                let physical_projective =
                    Transform3D::from_affine(self.viewport.as_transform()).compose(projective);
                self.stroke_commands_projective(
                    path.commands(),
                    transform,
                    &physical_projective,
                    self.global_target_clip(*clip),
                    *width,
                    paint,
                    *opa,
                    *line_cap,
                    *line_join,
                    *miter_limit,
                    dash,
                )?;
            }
            DrawCommand::Line {
                p1,
                p2,
                transform,
                color,
                width,
                opa,
            } => {
                let commands = [PathCmd::MoveTo(*p1), PathCmd::LineTo(*p2)];
                let paint = Paint::Color(*color);
                let physical_projective =
                    Transform3D::from_affine(self.viewport.as_transform()).compose(projective);
                self.stroke_commands_projective(
                    &commands,
                    transform,
                    &physical_projective,
                    self.global_target_clip(*clip),
                    *width,
                    &paint,
                    *opa,
                    crate::render::raster::LineCap::Butt,
                    crate::render::raster::LineJoin::Miter,
                    Fixed::from_int(4),
                    &[],
                )?;
            }
            DrawCommand::Arc {
                center,
                transform,
                radius,
                start_angle,
                end_angle,
                color,
                width,
                opa,
            } => {
                let mut path = core::mem::take(&mut self.scratch.path_mut().primitive_path);
                path.set_arc(*center, *radius, *start_angle, *end_angle);
                let paint = Paint::Color(*color);
                let physical_projective =
                    Transform3D::from_affine(self.viewport.as_transform()).compose(projective);
                let result = self.stroke_commands_projective(
                    path.commands(),
                    transform,
                    &physical_projective,
                    self.global_target_clip(*clip),
                    *width,
                    &paint,
                    *opa,
                    crate::render::raster::LineCap::Butt,
                    crate::render::raster::LineJoin::Miter,
                    Fixed::from_int(4),
                    &[],
                );
                self.scratch.path_mut().primitive_path = path;
                result?;
            }
            DrawCommand::PushClip {
                path, fill_rule, ..
            } => {
                let physical =
                    Transform3D::from_affine(self.viewport.as_transform()).compose(&logical);
                self.blitter_state.invalidate_solid_fill();
                self.push_clip_projective(path, &physical, *fill_rule)?;
            }
            DrawCommand::PopClip => self.pop_clip(),
            DrawCommand::ApplyBlur { .. } => return Err(ProjectiveDrawError::Unsupported.into()),
        }
        self.check_failure()
    }

    /// Draws a projected path command into a plane whose pixel (0, 0) sits at
    /// `origin` in the physical space of `projective`.
    #[cfg(any(
        feature = "sdl-gpu",
        feature = "wgpu",
        all(feature = "web-canvas", target_arch = "wasm32"),
        test
    ))]
    pub(crate) fn draw_projective_path_region(
        &mut self,
        cmd: &DrawCommand,
        origin: (u16, u16),
        projective: &Transform3D,
    ) -> Result<(), RenderError> {
        debug_assert!(matches!(
            cmd,
            DrawCommand::Line { .. }
                | DrawCommand::Arc { .. }
                | DrawCommand::FillPath { .. }
                | DrawCommand::StrokePath { .. }
        ));
        let clip = Rect::new(
            i32::from(origin.0),
            i32::from(origin.1),
            i32::from(self.target.width),
            i32::from(self.target.height),
        );
        self.viewport = Viewport::new(self.target.width, self.target.height, Fixed::ONE);
        let saved_origin = self.target_origin;
        self.target_origin = origin;
        let result = self.draw_projective(cmd, &clip, projective);
        self.target_origin = saved_origin;
        result
    }

    fn validate_projection(
        &self,
        command: &DrawCommand,
        _clip: &Rect,
        projective: &Transform3D,
    ) -> Result<(), ProjectiveDrawError> {
        if projective.is_identity() {
            return Ok(());
        }
        let logical = projective.compose(&Transform3D::from_affine(command.transform()));
        if logical.inverse().is_none() {
            return Err(ProjectiveDrawError::InvalidProjection);
        }
        match command {
            DrawCommand::FillPath {
                path,
                paint: paint @ (Paint::LinearGradient(_) | Paint::RadialGradient(_)),
                ..
            } => {
                let Some(bbox) = path.bbox() else {
                    return Err(ProjectiveDrawError::InvalidProjection);
                };
                if crate::render::paint::ProjectiveGradientPaint::new(paint, logical, bbox)
                    .is_none()
                {
                    return Err(ProjectiveDrawError::InvalidProjection);
                }
            }
            DrawCommand::StrokePath {
                path,
                paint: paint @ (Paint::LinearGradient(_) | Paint::RadialGradient(_)),
                width,
                ..
            } => {
                let Some(bbox) = path.bbox() else {
                    return Err(ProjectiveDrawError::InvalidProjection);
                };
                let half = *width / 2;
                let bbox = Rect::new(
                    bbox.x - half,
                    bbox.y - half,
                    bbox.w + *width,
                    bbox.h + *width,
                );
                if crate::render::paint::ProjectiveGradientPaint::new(paint, logical, bbox)
                    .is_none()
                {
                    return Err(ProjectiveDrawError::InvalidProjection);
                }
            }
            _ => {}
        }
        let supported = match command {
            DrawCommand::Fill { .. }
            | DrawCommand::Border { .. }
            | DrawCommand::GlyphRun { .. }
            | DrawCommand::PosedGlyphRun { .. }
            | DrawCommand::PushClip { .. }
            | DrawCommand::PopClip => true,
            DrawCommand::Blit { .. } => true,
            DrawCommand::FillPath { .. } => true,
            DrawCommand::Line { .. } => true,
            DrawCommand::Arc { .. } => true,
            DrawCommand::StrokePath { .. } => true,
            DrawCommand::ApplyBlur { .. } => false,
        };
        if !supported {
            return Err(ProjectiveDrawError::Unsupported);
        }
        let valid_geometry = match command {
            DrawCommand::Fill { area, .. } | DrawCommand::Border { area, .. } => {
                logical.apply_rect(*area).is_some()
            }
            DrawCommand::Blit { pos, size, .. } => logical
                .apply_rect(Rect::new(pos.x, pos.y, size.x, size.y))
                .is_some(),
            DrawCommand::PosedGlyphRun {
                pos,
                glyphs,
                font,
                transform,
                ..
            } => glyphs
                .ink_bounds(font, *pos, *transform, self.viewport.scale())
                .is_none_or(|bounds| projective.apply_rect(bounds).is_some()),
            DrawCommand::GlyphRun {
                pos,
                transform,
                glyphs,
                font,
                ..
            } => {
                let physical =
                    Transform3D::from_affine(self.viewport.as_transform()).compose(&logical);
                let output_ppem = crate::render::font::output_ppem(
                    font.size.max(1),
                    physical.raster_scale_at(*pos),
                );
                font.glyph_run_ink_bounds(glyphs, *pos, *transform, output_ppem)
                    .is_none_or(|bounds| projective.apply_rect(bounds).is_some())
            }
            DrawCommand::FillPath { path, .. }
            | DrawCommand::StrokePath { path, .. }
            | DrawCommand::PushClip { path, .. } => path
                .bbox()
                .is_none_or(|bounds| logical.apply_rect(bounds).is_some()),
            DrawCommand::Line { p1, p2, .. } => {
                logical.apply_point(*p1).is_some() && logical.apply_point(*p2).is_some()
            }
            DrawCommand::Arc { center, radius, .. } => logical
                .apply_rect(Rect::new(
                    center.x - *radius,
                    center.y - *radius,
                    *radius * 2,
                    *radius * 2,
                ))
                .is_some(),
            DrawCommand::PopClip => true,
            DrawCommand::ApplyBlur { .. } => true,
        };
        if !valid_geometry {
            return Err(ProjectiveDrawError::InvalidProjection);
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        Canvas::flush(self)
    }

    fn supports_offscreen(&self) -> bool {
        true
    }

    fn offscreen_format(&self) -> Option<crate::render::texture::ColorFormat> {
        Some(self.target.format)
    }

    fn preferred_target_format(&self) -> Option<crate::render::texture::ColorFormat> {
        Some(self.target.format)
    }

    fn sample_target_region(
        &self,
        src: &Rect,
    ) -> Result<Option<crate::render::texture::Texture<'static>>, RenderError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        let (sx0, sy0, sx1, sy1) = self.viewport.rect_to_physical_pixel_bounds(*src);
        let sx0 = sx0 - i32::from(self.target_origin.0);
        let sy0 = sy0 - i32::from(self.target_origin.1);
        let sx1 = sx1 - i32::from(self.target_origin.0);
        let sy1 = sy1 - i32::from(self.target_origin.1);
        let target_w = i32::from(self.target.width);
        let target_h = i32::from(self.target.height);
        if sx0 >= target_w || sy0 >= target_h || sx1 <= 0 || sy1 <= 0 {
            return Ok(None);
        }
        let w = u16::try_from((sx1 - sx0).max(1)).map_err(|_| RenderError::InvalidGeometry)?;
        let h = u16::try_from((sy1 - sy0).max(1)).map_err(|_| RenderError::InvalidGeometry)?;
        let needed = usize::from(w)
            .checked_mul(usize::from(h))
            .and_then(|px| px.checked_mul(self.target.format.bytes_per_pixel()))
            .ok_or(RenderError::InvalidTexture)?;
        let mut buf = self.scratch.readback_buf.take();
        let in_bounds = sx0 >= 0 && sy0 >= 0 && sx1 <= target_w && sy1 <= target_h;
        if buf.capacity() < needed {
            buf.try_reserve(needed.saturating_sub(buf.len()))
                .map_err(|_| {
                    RenderError::ResourceLimit(crate::render::renderer::RenderResource::Texture)
                })?;
        }
        if !in_bounds {
            buf.clear();
            buf.resize(needed, 0);
        } else if buf.len() >= needed {
            buf.truncate(needed);
        } else {
            buf.resize(needed, 0);
        }
        let mut tex = crate::render::texture::Texture::from_vec(buf, w, h, self.target.format)?;
        self.read_target_region(src, &mut tex)?;
        Ok(Some(tex))
    }

    fn recycle_sampled_target(&mut self, texture: crate::render::texture::Texture<'static>) {
        let Some(vec) = texture.into_owned_vec() else {
            return;
        };
        let existing = self.scratch.readback_buf.take();
        if vec.capacity() >= existing.capacity() {
            self.scratch.readback_buf.set(vec);
        } else {
            self.scratch.readback_buf.set(existing);
        }
    }

    fn modify_target_region(
        &mut self,
        src: &Rect,
        f: &mut dyn FnMut(&mut crate::render::texture::Texture) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        use crate::render::scratch::{PlaneLayout, PlaneRequirements};
        if let Some(error) = self.failure {
            return Err(error);
        }
        let (sx0, sy0, sx1, sy1) = self.viewport.rect_to_physical_pixel_bounds(*src);
        let sx0 = sx0 - i32::from(self.target_origin.0);
        let sy0 = sy0 - i32::from(self.target_origin.1);
        let sx1 = sx1 - i32::from(self.target_origin.0);
        let sy1 = sy1 - i32::from(self.target_origin.1);
        let target_w = self.target.width as i32;
        let target_h = self.target.height as i32;
        let cx0 = sx0.max(0);
        let cy0 = sy0.max(0);
        let cx1 = sx1.min(target_w);
        let cy1 = sy1.min(target_h);
        if cx1 <= cx0 || cy1 <= cy0 {
            return Ok(false);
        }
        let alpha_mode = self.target.alpha_mode;
        self.blitter_state.prepare_cpu_write();
        let mut target = self.target.pixels_mut()?;
        let format = target.format();
        let bpp = format.bytes_per_pixel();
        let target_stride = target.stride();
        let off_start = cy0 as usize * target_stride + cx0 as usize * bpp;
        let row_w = (cx1 - cx0) as u16;
        let row_h = (cy1 - cy0) as u16;
        let layout = PlaneLayout::new(row_w, row_h, format, target_stride, PlaneRequirements::CPU)
            .map_err(|_| RenderError::InvalidTexture)?;
        let buf = &mut target.bytes_mut()[off_start..off_start + layout.minimum_bytes()];
        let mut view = Texture::new(buf, row_w, row_h, format)?.with_stride(target_stride)?;
        view.alpha_mode = alpha_mode;
        f(&mut view)?;
        Ok(true)
    }

    fn supports_scroll_blit(&self) -> bool {
        true
    }

    fn scroll_target_region(
        &mut self,
        area: &Rect,
        dx: Fixed,
        dy: Fixed,
    ) -> Result<(), RenderError> {
        self.blitter_state.invalidate_solid_fill();
        self.flush()?;
        if self.target_origin != (0, 0) {
            return Err(RenderError::Unsupported(RenderFeature::ScrollBlit));
        }
        // Truncate (not floor) so sub-pixel residue keeps the original sign.
        let Some(area) = self.viewport.physical_rect(*area) else {
            return Ok(());
        };
        let scale = self.viewport.scale();
        let dx_phys = (dx * scale).trunc_to_int();
        let dy_phys = (dy * scale).trunc_to_int();
        crate::surface::mirror::texture_scroll_in_place(&mut self.target, area, dx_phys, dy_phys)
    }

    fn read_target_region(
        &self,
        src: &Rect,
        dst: &mut crate::render::texture::Texture,
    ) -> Result<(), RenderError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        // Caller may pass a logical-sized dst; clipping to the
        // overlap avoids stretched top-left samples on HiDPI.
        let (sx0, sy0, sx1, sy1) = self.viewport.rect_to_physical_pixel_bounds(*src);
        let sx0 = sx0 - i32::from(self.target_origin.0);
        let sy0 = sy0 - i32::from(self.target_origin.1);
        let sx1 = sx1 - i32::from(self.target_origin.0);
        let sy1 = sy1 - i32::from(self.target_origin.1);
        let target = self.target.read_pixels()?;
        let mut dst = dst.pixels_mut()?;
        let target_w = target.width() as i32;
        let target_h = target.height() as i32;
        let copy_w = ((sx1 - sx0).min(dst.width() as i32)).max(0);
        let copy_h = ((sy1 - sy0).min(dst.height() as i32)).max(0);
        if copy_w == 0 || copy_h == 0 {
            return Ok(());
        }

        // Same-format reads can copy complete pixel rows.
        if target.direct_format() == Some(dst.format()) {
            let bpp = dst.format().bytes_per_pixel();
            let target_buf = target.bytes();
            let target_stride = target.stride();
            let dst_stride = dst.stride();
            let dst_buf = dst.bytes_mut();
            for dy in 0..copy_h as usize {
                let phys_y = sy0 + dy as i32;
                if phys_y < 0 || phys_y >= target_h {
                    continue;
                }
                let src_x_start = sx0.max(0);
                let src_x_end = (sx0 + copy_w).min(target_w);
                if src_x_end <= src_x_start {
                    continue;
                }
                let dst_x_start = (src_x_start - sx0) as usize;
                let row_bytes = (src_x_end - src_x_start) as usize * bpp;
                let src_row_off = phys_y as usize * target_stride + src_x_start as usize * bpp;
                let dst_row_off = dy * dst_stride + dst_x_start * bpp;
                dst_buf[dst_row_off..dst_row_off + row_bytes]
                    .copy_from_slice(&target_buf[src_row_off..src_row_off + row_bytes]);
            }
            return Ok(());
        }

        for dy in 0..copy_h {
            for dx in 0..copy_w {
                let phys_x = sx0 + dx;
                let phys_y = sy0 + dy;
                if phys_x < 0 || phys_y < 0 || phys_x >= target_w || phys_y >= target_h {
                    continue;
                }
                let px = target.get_pixel(phys_x, phys_y);
                dst.set_pixel(dx, dy, &px);
            }
        }
        Ok(())
    }
    #[inline(never)]
    fn poll_blit_request(
        &mut self,
        request: &DrawRequest<'_, '_>,
        route: RenderRoute,
        text_run: Option<crate::render::TextRunIdentity>,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<Result<(), RenderError>> {
        let draw = core::task::ready!(self.prepare(*request, route, cx))?;
        let result = if let Some(identity) = text_run {
            self.submit_text_run(&draw, identity)
        } else {
            self.submit(&draw)
        };
        core::task::Poll::Ready(result)
    }
}

impl Renderer for SwRenderer<'_> {
    type TargetState = ();

    fn software_rasterizer(&self) -> SwRasterizer {
        self.rasterizer
    }

    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        SwRenderer::route(self, request)
    }

    fn prepare<'data>(
        &mut self,
        request: DrawRequest<'_, 'data>,
        route: RenderRoute,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<Result<crate::render::PreparedDraw<'data>, RenderError>> {
        let result = crate::render::PreparedDraw::poll_cpu(request, route, self.output_scale(), cx);
        if let core::task::Poll::Ready(Err(error)) = result {
            self.failure.get_or_insert(error);
        }
        result
    }

    fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
        self.submit_prepared(draw)
    }

    fn poll_draw_request(
        &mut self,
        request: DrawRequest<'_, '_>,
        text_run: Option<crate::render::TextRunIdentity>,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<Result<(), RenderError>> {
        let route = self.route(&request)?;
        if matches!(request.command, DrawCommand::Blit { .. }) {
            return self.poll_blit_request(&request, route, text_run, cx);
        }
        if self.output_scale() <= Fixed::ZERO {
            let error = RenderError::InvalidGeometry;
            self.failure.get_or_insert(error);
            return core::task::Poll::Ready(Err(error));
        }
        let result = if request.projective.is_identity() {
            // Route checked this immutable request against the unchanged viewport.
            self.submit_routed_primitive(&request)
        } else {
            self.submit_raw(&request)
        };
        core::task::Poll::Ready(result)
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        SwRenderer::flush(self)
    }

    fn output_scale(&self) -> Fixed {
        SwRenderer::output_scale(self)
    }

    fn plan_scope(&self, bounds: &Rect) -> Result<FallbackRegion, RenderError> {
        SwRenderer::plan_scope(self, bounds)
    }

    fn supports_offscreen(&self) -> bool {
        SwRenderer::supports_offscreen(self)
    }

    fn offscreen_format(&self) -> Option<crate::render::texture::ColorFormat> {
        SwRenderer::offscreen_format(self)
    }

    fn preferred_target_format(&self) -> Option<crate::render::texture::ColorFormat> {
        SwRenderer::preferred_target_format(self)
    }

    fn sample_target_region(&self, src: &Rect) -> Result<Option<Texture<'static>>, RenderError> {
        SwRenderer::sample_target_region(self, src)
    }

    fn recycle_sampled_target(&mut self, texture: Texture<'static>) {
        SwRenderer::recycle_sampled_target(self, texture);
    }

    fn modify_target_region(
        &mut self,
        src: &Rect,
        f: &mut dyn FnMut(&mut Texture) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        SwRenderer::modify_target_region(self, src, f)
    }

    fn supports_scroll_blit(&self) -> bool {
        SwRenderer::supports_scroll_blit(self)
    }

    fn scroll_target_region(
        &mut self,
        area: &Rect,
        dx: Fixed,
        dy: Fixed,
    ) -> Result<(), RenderError> {
        SwRenderer::scroll_target_region(self, area, dx, dy)
    }

    fn read_target_region(&self, src: &Rect, dst: &mut Texture) -> Result<(), RenderError> {
        SwRenderer::read_target_region(self, src, dst)
    }

    fn prepare_readback(&mut self, _src: &Rect) -> Result<(), RenderError> {
        self.blitter_state.sync();
        self.check_failure()
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sw/mod_tests/mod.rs"]
mod tests;
