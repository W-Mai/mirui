//! `web-canvas` Renderer — paints into a 2D `<canvas>` context.

#![cfg(target_arch = "wasm32")]

mod texture_pool;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use web_sys::{CanvasGradient, CanvasRenderingContext2d, CanvasWindingRule};

use self::texture_pool::{
    BoundedGlyphRunKey, BoundedGlyphScratch, GlyphPool, SCRATCH_RESIZE_RUST_REQUEST_BUDGET,
    TexturePool, new_glyph_pool, new_pool, scratch_plan,
};
use crate::render::PlaneRequirements;
use crate::render::PosedGlyphs;
use crate::render::backends::sw::SwRenderer;
use crate::render::backends::web_raster_budget::{
    ScratchPrepareRequest, ScratchPrepareRetry, physical_raster_scratch_extent,
};
use crate::render::canvas::{Canvas, Paint};
use crate::render::command::{CompositeMode, DrawCommand};
use crate::render::factory::{
    ActiveFlush, FramePaintContext, FullFrameFactory, PresentError, PresentTimings,
    RendererFactory, present_full_frame, snapshot_full_frame,
};
use crate::render::path::{Path, PathCmd};
use crate::render::projective_fallback::{ProjectiveFallback, ProjectiveFallbackPlan};
use crate::render::raster::{LineCap, LineJoin};
use crate::render::renderer::RenderResource;
use crate::render::renderer::{
    DrawRequest, FallbackRegion, ProjectiveDrawError, RenderError, RenderFeature, RenderRoute,
    Renderer, TextRunIdentity,
};
use crate::render::texture::{AlphaMode, ColorFormat, Texture};
use crate::surface::web_canvas::WebCanvasSurface;
use crate::types::{Color, Fixed, PhysicalRect, Point, Rect, Transform, Transform3D, Viewport};

fn paint_color(paint: &Paint) -> Color {
    match paint {
        Paint::Color(color) => *color,
        Paint::LinearGradient(gradient) => gradient
            .stops
            .first()
            .map(|stop| stop.color)
            .unwrap_or(Color::rgba(0, 0, 0, 0)),
        Paint::RadialGradient(gradient) => gradient
            .stops
            .first()
            .map(|stop| stop.color)
            .unwrap_or(Color::rgba(0, 0, 0, 0)),
    }
}

type DrawObserver = Box<dyn FnMut(&DrawRequest<'_, '_>)>;

pub struct WebCanvasRendererFactory<S = Box<[u8]>> {
    draw_observer: Option<DrawObserver>,
    texture_pool: TexturePool,
    glyph_pool: GlyphPool,
    bounded_glyph_scratch: Option<BoundedGlyphScratch>,
    bounded_scratch_retry: ScratchPrepareRetry,
    projective_fallback: Option<ProjectiveFallback<S>>,
    bounded_text_runs: u64,
    bounded_text_uploads: u64,
    bounded_text_upload_bytes: u64,
    bounded_scratch_creations: u64,
    bounded_scratch_prepare_attempts: u64,
    bounded_scratch_prepare_failures: u64,
    bounded_scratch_peak_usage: WebScratchResourceUsage,
    bounded_scratch_draws: u64,
    bounded_scratch_hits: u64,
    bounded_scratch_upload_bytes: u64,
    bounded_scratch_evictions: u64,
    bounded_scratch_unprepared_fallbacks: u64,
    bounded_scratch_size_fallbacks: u64,
    bounded_scratch_upload_fallbacks: u64,
    bounded_scratch_other_fallbacks: u64,
}

/// Resource counters for the retained bounded-glyph scratch pool.
///
/// Pixel counts exclude browser object overhead and internal Canvas allocations.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WebScratchResourceUsage {
    /// Actual retained Rust RGBA slot and slot-table capacities, excluding software raster scratch.
    pub rust_slot_capacity_bytes: usize,
    /// Number of retained OffscreenCanvas objects.
    pub offscreen_canvases: usize,
    /// Number of retained ImageData objects.
    pub image_data_objects: usize,
    /// Requested RGBA byte lengths of the retained ImageData arrays.
    pub image_data_pixel_bytes: usize,
    /// RGBA-equivalent canvas area, not measured backing allocation.
    pub canvas_nominal_pixel_bytes: usize,
}

impl WebScratchResourceUsage {
    fn combined(self, other: Self) -> Self {
        Self {
            rust_slot_capacity_bytes: self
                .rust_slot_capacity_bytes
                .saturating_add(other.rust_slot_capacity_bytes),
            offscreen_canvases: self
                .offscreen_canvases
                .saturating_add(other.offscreen_canvases),
            image_data_objects: self
                .image_data_objects
                .saturating_add(other.image_data_objects),
            image_data_pixel_bytes: self
                .image_data_pixel_bytes
                .saturating_add(other.image_data_pixel_bytes),
            canvas_nominal_pixel_bytes: self
                .canvas_nominal_pixel_bytes
                .saturating_add(other.canvas_nominal_pixel_bytes),
        }
    }

    fn observe_peak(&mut self, usage: Self) {
        self.rust_slot_capacity_bytes = self
            .rust_slot_capacity_bytes
            .max(usage.rust_slot_capacity_bytes);
        self.offscreen_canvases = self.offscreen_canvases.max(usage.offscreen_canvases);
        self.image_data_objects = self.image_data_objects.max(usage.image_data_objects);
        self.image_data_pixel_bytes = self
            .image_data_pixel_bytes
            .max(usage.image_data_pixel_bytes);
        self.canvas_nominal_pixel_bytes = self
            .canvas_nominal_pixel_bytes
            .max(usage.canvas_nominal_pixel_bytes);
    }
}

/// Observable native linear Web text resources since this factory was created.
///
/// Path-laid-out and projective glyph runs use separate drawing routes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WebTextResourceStats {
    pub bounded_runs: u64,
    /// Retained slot pools prepared initially or after a larger request.
    pub bounded_scratch_creations: u64,
    /// Actual new-pool attempts, excluding cache hits and skipped failed requests.
    pub bounded_scratch_prepare_attempts: u64,
    /// Rejected or failed new-pool preparation attempts.
    pub bounded_scratch_prepare_failures: u64,
    /// Retained Rust RGBA slot and slot-table capacity bytes.
    pub bounded_scratch_capacity_bytes: usize,
    /// Number of retained raster images and browser surfaces.
    pub bounded_scratch_slots: usize,
    /// Current retained scratch resources.
    pub bounded_scratch_current: WebScratchResourceUsage,
    /// Highest concurrent old-plus-new scratch resources, including partial failed attempts.
    pub bounded_scratch_peak: WebScratchResourceUsage,
    /// Draws served by the prepared reusable raster surface.
    pub bounded_scratch_draws: u64,
    /// Prepared-slot matches by identity and raster content, including failed final blits.
    pub bounded_scratch_hits: u64,
    /// Physical RGBA bytes uploaded after slot cache misses.
    pub bounded_scratch_upload_bytes: u64,
    /// Owned scratch slots displaced by another run, including failed uploads.
    pub bounded_scratch_evictions: u64,
    /// Linear bounded draws routed to the glyph cache without prepared slots.
    pub bounded_scratch_unprepared_fallbacks: u64,
    /// Linear bounded draws routed to the glyph cache because the run exceeded the hint.
    pub bounded_scratch_size_fallbacks: u64,
    /// Linear bounded draws routed to the glyph cache after `putImageData` failed.
    pub bounded_scratch_upload_fallbacks: u64,
    /// Linear bounded draws routed to the glyph cache after another scratch error.
    pub bounded_scratch_other_fallbacks: u64,
    /// Bounded draws that created a new glyph cache surface.
    pub bounded_cache_creations: u64,
    /// Existing name for `bounded_cache_creations`.
    pub bounded_uploads: u64,
    pub bounded_upload_bytes: u64,
    pub glyph_cache_surfaces: usize,
    pub glyph_cache_bytes: usize,
}

impl WebCanvasRendererFactory<Box<[u8]>> {
    pub fn new() -> Self {
        Self {
            draw_observer: None,
            texture_pool: new_pool(),
            glyph_pool: new_glyph_pool(),
            bounded_glyph_scratch: None,
            bounded_scratch_retry: ScratchPrepareRetry::default(),
            projective_fallback: None,
            bounded_text_runs: 0,
            bounded_text_uploads: 0,
            bounded_text_upload_bytes: 0,
            bounded_scratch_creations: 0,
            bounded_scratch_prepare_attempts: 0,
            bounded_scratch_prepare_failures: 0,
            bounded_scratch_peak_usage: WebScratchResourceUsage::default(),
            bounded_scratch_draws: 0,
            bounded_scratch_hits: 0,
            bounded_scratch_upload_bytes: 0,
            bounded_scratch_evictions: 0,
            bounded_scratch_unprepared_fallbacks: 0,
            bounded_scratch_size_fallbacks: 0,
            bounded_scratch_upload_fallbacks: 0,
            bounded_scratch_other_fallbacks: 0,
        }
    }

    pub fn projective_fallback<S>(
        self,
        fallback: ProjectiveFallback<S>,
    ) -> WebCanvasRendererFactory<S> {
        WebCanvasRendererFactory {
            draw_observer: self.draw_observer,
            texture_pool: self.texture_pool,
            glyph_pool: self.glyph_pool,
            bounded_glyph_scratch: self.bounded_glyph_scratch,
            bounded_scratch_retry: self.bounded_scratch_retry,
            projective_fallback: Some(fallback),
            bounded_text_runs: self.bounded_text_runs,
            bounded_text_uploads: self.bounded_text_uploads,
            bounded_text_upload_bytes: self.bounded_text_upload_bytes,
            bounded_scratch_creations: self.bounded_scratch_creations,
            bounded_scratch_prepare_attempts: self.bounded_scratch_prepare_attempts,
            bounded_scratch_prepare_failures: self.bounded_scratch_prepare_failures,
            bounded_scratch_peak_usage: self.bounded_scratch_peak_usage,
            bounded_scratch_draws: self.bounded_scratch_draws,
            bounded_scratch_hits: self.bounded_scratch_hits,
            bounded_scratch_upload_bytes: self.bounded_scratch_upload_bytes,
            bounded_scratch_evictions: self.bounded_scratch_evictions,
            bounded_scratch_unprepared_fallbacks: self.bounded_scratch_unprepared_fallbacks,
            bounded_scratch_size_fallbacks: self.bounded_scratch_size_fallbacks,
            bounded_scratch_upload_fallbacks: self.bounded_scratch_upload_fallbacks,
            bounded_scratch_other_fallbacks: self.bounded_scratch_other_fallbacks,
        }
    }
}

impl<S> WebCanvasRendererFactory<S> {
    /// Observe successful draw submissions after clipping. The callback is
    /// installed once and borrows the request only for the duration of the call.
    pub fn draw_observer(mut self, observer: impl FnMut(&DrawRequest<'_, '_>) + 'static) -> Self {
        self.draw_observer = Some(Box::new(observer));
        self
    }

    /// Prepare retained browser glyph surfaces for bounded text.
    ///
    /// Dimensions are physical pixels. Repeating an existing capacity is a
    /// no-op; requesting a larger dimension grows that axis. Runs exceeding
    /// the prepared capacity continue through the glyph cache.
    pub fn prepare_bounded_text_raster(
        &mut self,
        max_physical_width: u16,
        max_physical_height: u16,
        retained_runs: usize,
    ) -> Result<(), RenderError> {
        let previous = self.bounded_glyph_scratch.as_ref();
        let request = ScratchPrepareRequest {
            width: max_physical_width,
            height: max_physical_height,
            slots: retained_runs,
            previous: previous.map(BoundedGlyphScratch::plan),
        };
        self.bounded_scratch_retry.before_attempt(request)?;
        if max_physical_width == 0 || max_physical_height == 0 || retained_runs == 0 {
            self.bounded_scratch_prepare_attempts =
                self.bounded_scratch_prepare_attempts.saturating_add(1);
            self.bounded_scratch_prepare_failures =
                self.bounded_scratch_prepare_failures.saturating_add(1);
            self.bounded_scratch_retry
                .deterministic_failure(request, RenderError::InvalidGeometry);
            return Err(RenderError::InvalidGeometry);
        }
        let (width, height) = previous
            .map(|scratch| scratch.dimensions())
            .unwrap_or((0, 0));
        if max_physical_width <= width
            && max_physical_height <= height
            && self
                .bounded_glyph_scratch
                .as_ref()
                .is_some_and(|scratch| retained_runs <= scratch.slot_count())
        {
            return Ok(());
        }
        self.bounded_scratch_prepare_attempts =
            self.bounded_scratch_prepare_attempts.saturating_add(1);
        let plan = match scratch_plan(
            width.max(max_physical_width),
            height.max(max_physical_height),
            retained_runs.max(
                self.bounded_glyph_scratch
                    .as_ref()
                    .map_or(0, |scratch| scratch.slot_count()),
            ),
        ) {
            Ok(plan) => plan,
            Err(error) => {
                self.bounded_scratch_prepare_failures =
                    self.bounded_scratch_prepare_failures.saturating_add(1);
                self.bounded_scratch_retry
                    .deterministic_failure(request, error);
                return Err(error);
            }
        };
        let previous = self.bounded_glyph_scratch.as_ref();
        if let Err(error) = plan.checked_resize_peak(
            previous.map(BoundedGlyphScratch::plan),
            SCRATCH_RESIZE_RUST_REQUEST_BUDGET,
        ) {
            self.bounded_scratch_prepare_failures =
                self.bounded_scratch_prepare_failures.saturating_add(1);
            self.bounded_scratch_retry
                .deterministic_failure(request, error);
            return Err(error);
        }
        let old_usage = previous.map_or(
            WebScratchResourceUsage::default(),
            BoundedGlyphScratch::resident_usage,
        );
        let mut new_usage = WebScratchResourceUsage::default();
        let result = BoundedGlyphScratch::new(plan, &mut new_usage);
        self.bounded_scratch_peak_usage
            .observe_peak(old_usage.combined(new_usage));
        let scratch = match result {
            Ok(scratch) => scratch,
            Err(error) => {
                self.bounded_scratch_prepare_failures =
                    self.bounded_scratch_prepare_failures.saturating_add(1);
                self.bounded_scratch_retry.transient_failure(request, error);
                return Err(error);
            }
        };
        if let Some(previous) = self.bounded_glyph_scratch.replace(scratch) {
            self.bounded_scratch_evictions = self
                .bounded_scratch_evictions
                .saturating_add(previous.evictions());
        }
        self.bounded_scratch_creations = self.bounded_scratch_creations.saturating_add(1);
        self.bounded_scratch_retry.clear();
        Ok(())
    }

    pub fn text_resource_stats(&self) -> WebTextResourceStats {
        let current_usage = self.bounded_glyph_scratch.as_ref().map_or(
            WebScratchResourceUsage::default(),
            BoundedGlyphScratch::resident_usage,
        );
        WebTextResourceStats {
            bounded_runs: self.bounded_text_runs,
            bounded_scratch_creations: self.bounded_scratch_creations,
            bounded_scratch_prepare_attempts: self.bounded_scratch_prepare_attempts,
            bounded_scratch_prepare_failures: self.bounded_scratch_prepare_failures,
            bounded_scratch_capacity_bytes: current_usage.rust_slot_capacity_bytes,
            bounded_scratch_slots: self
                .bounded_glyph_scratch
                .as_ref()
                .map_or(0, |scratch| scratch.slot_count()),
            bounded_scratch_current: current_usage,
            bounded_scratch_peak: self.bounded_scratch_peak_usage,
            bounded_scratch_draws: self.bounded_scratch_draws,
            bounded_scratch_hits: self.bounded_scratch_hits,
            bounded_scratch_upload_bytes: self.bounded_scratch_upload_bytes,
            bounded_scratch_evictions: self.bounded_scratch_evictions.saturating_add(
                self.bounded_glyph_scratch
                    .as_ref()
                    .map_or(0, |scratch| scratch.evictions()),
            ),
            bounded_scratch_unprepared_fallbacks: self.bounded_scratch_unprepared_fallbacks,
            bounded_scratch_size_fallbacks: self.bounded_scratch_size_fallbacks,
            bounded_scratch_upload_fallbacks: self.bounded_scratch_upload_fallbacks,
            bounded_scratch_other_fallbacks: self.bounded_scratch_other_fallbacks,
            bounded_cache_creations: self.bounded_text_uploads,
            bounded_uploads: self.bounded_text_uploads,
            bounded_upload_bytes: self.bounded_text_upload_bytes,
            glyph_cache_surfaces: self.glyph_pool.len(),
            glyph_cache_bytes: self.glyph_pool.current_size(),
        }
    }
}

impl Default for WebCanvasRendererFactory<Box<[u8]>> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: AsRef<[u8]> + AsMut<[u8]>> FullFrameFactory<WebCanvasSurface>
    for WebCanvasRendererFactory<S>
{
    type Renderer<'a>
        = WebCanvasRenderer<'a, S>
    where
        Self: 'a;

    fn make<'a>(
        &'a mut self,
        backend: &'a mut WebCanvasSurface,
        transform: &Viewport,
    ) -> WebCanvasRenderer<'a, S> {
        WebCanvasRenderer {
            factory: self,
            surface: backend,
            viewport: *transform,
            failure: None,
            physical_clip: None,
            clip_depth: 0,
            known_transform: None,
            current_text_run: None,
        }
    }
}

impl<S: AsRef<[u8]> + AsMut<[u8]>> RendererFactory<WebCanvasSurface>
    for WebCanvasRendererFactory<S>
{
    fn present_frame(
        &mut self,
        flush: ActiveFlush<'_, WebCanvasSurface>,
        viewport: &Viewport,
        plan: &crate::ui::dirty::DirtyRegions,
        physical: &[PhysicalRect],
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
    ) -> Result<PresentTimings, PresentError> {
        present_full_frame(self, flush, viewport, plan, physical, clock_ns, paint)
    }

    fn snapshot_frame<R>(
        &mut self,
        flush: ActiveFlush<'_, WebCanvasSurface>,
        viewport: &Viewport,
        plan: &crate::ui::dirty::DirtyRegions,
        area: PhysicalRect,
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
        readback: impl FnOnce(&mut dyn Renderer, &Viewport) -> Result<R, RenderError>,
    ) -> Result<(PresentTimings, Result<R, RenderError>), PresentError> {
        snapshot_full_frame(self, flush, viewport, plan, area, clock_ns, paint, readback)
    }

    fn prepare_text_raster_scratch(
        &mut self,
        viewport: &Viewport,
        max_logical_width: u16,
        max_logical_height: u16,
        retained_runs: usize,
    ) -> Result<(), RenderError> {
        let scale = viewport.scale();
        let width = physical_raster_scratch_extent(max_logical_width, scale)?;
        let height = physical_raster_scratch_extent(max_logical_height, scale)?;
        self.prepare_bounded_text_raster(width, height, retained_runs)
    }

    fn trim_memory(&mut self) {
        self.texture_pool = new_pool();
        self.glyph_pool = new_glyph_pool();
        if let Some(scratch) = self.bounded_glyph_scratch.take() {
            self.bounded_scratch_evictions = self
                .bounded_scratch_evictions
                .saturating_add(scratch.evictions());
        }
        self.bounded_scratch_retry.clear();
    }
}

pub struct WebCanvasRenderer<'a, S = Box<[u8]>> {
    clip_depth: usize,
    factory: &'a mut WebCanvasRendererFactory<S>,
    surface: &'a mut WebCanvasSurface,
    viewport: Viewport,
    failure: Option<RenderError>,
    physical_clip: Option<crate::types::PhysicalRect>,
    // Only command draws track their transform; direct Canvas calls may inherit external state.
    known_transform: Option<[f64; 6]>,
    current_text_run: Option<TextRunIdentity>,
}

impl<S> WebCanvasRenderer<'_, S> {
    fn ctx(&self) -> &CanvasRenderingContext2d {
        self.surface.ctx()
    }

    fn begin_path_clip(&mut self) {
        self.ctx().save();
        self.clip_depth += 1;
    }

    fn end_path_clip(&mut self) -> Result<(), RenderError> {
        if self.clip_depth == 0 {
            self.failure.get_or_insert(RenderError::InvalidScope);
        } else {
            self.ctx().restore();
            self.clip_depth -= 1;
        }
        self.failure.map_or(Ok(()), Err)
    }
}

impl<S> Drop for WebCanvasRenderer<'_, S> {
    fn drop(&mut self) {
        while self.clip_depth != 0 {
            let _ = self.end_path_clip();
        }
    }
}

struct GlyphRunDraw<'a> {
    pos: &'a Point,
    glyphs: &'a [textflow::shaping::PositionedGlyph],
    font: &'a crate::render::font::Font,
    transform: &'a Transform,
    clip: &'a Rect,
    color: &'a Color,
    opacity: u8,
}

struct PosedGlyphRunDraw<'a> {
    pos: &'a Point,
    glyphs: &'a [textflow::shaping::PositionedGlyph],
    frames: &'a [textflow::placement::GlyphFrame],
    font: &'a crate::render::font::Font,
    transform: &'a Transform,
    clip: &'a Rect,
    color: &'a Color,
    opacity: u8,
}

fn map_point(
    c: Point,
    units: crate::render::paint::GradientUnits,
    bbox: Option<Rect>,
) -> (f64, f64) {
    match units {
        crate::render::paint::GradientUnits::UserSpaceOnUse => {
            (c.x.to_f32() as f64, c.y.to_f32() as f64)
        }
        crate::render::paint::GradientUnits::ObjectBoundingBox => {
            let b = bbox.unwrap_or(Rect::new(0, 0, Fixed::ONE, Fixed::ONE));
            (
                (b.x + c.x * b.w).to_f32() as f64,
                (b.y + c.y * b.h).to_f32() as f64,
            )
        }
    }
}

fn compose_canvas_transform(base: [f64; 6], next: [f64; 6]) -> [f64; 6] {
    let [a, b, c, d, e, f] = base;
    let [g, h, i, j, k, l] = next;
    [
        a * g + c * h,
        b * g + d * h,
        a * i + c * j,
        b * i + d * j,
        a * k + c * l + e,
        b * k + d * l + f,
    ]
}

fn map_scalar_grad(
    v: Fixed,
    units: crate::render::paint::GradientUnits,
    bbox: Option<Rect>,
) -> f64 {
    match units {
        crate::render::paint::GradientUnits::UserSpaceOnUse => v.to_f32().max(0.0) as f64,
        crate::render::paint::GradientUnits::ObjectBoundingBox => {
            let b = bbox.unwrap_or(Rect::new(0, 0, Fixed::ONE, Fixed::ONE));
            (v * b.w).to_f32().max(0.0) as f64
        }
    }
}

fn map_gradient_points(
    start: Point,
    end: Point,
    units: crate::render::paint::GradientUnits,
    bbox: Option<Rect>,
) -> (f64, f64, f64, f64) {
    let (sx, sy) = map_point(start, units, bbox);
    let (ex, ey) = map_point(end, units, bbox);
    (sx, sy, ex, ey)
}

impl<S: AsRef<[u8]> + AsMut<[u8]>> Renderer for WebCanvasRenderer<'_, S> {
    type TargetState = ();

    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        WebCanvasRenderer::route(self, request)
    }

    fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
        let request = &draw.request();
        if draw.output_scale() != self.viewport.scale() {
            return Err(RenderError::InvalidScope);
        }
        if draw
            .texture_region()
            .is_some_and(|source| source.region().is_empty())
        {
            return Ok(());
        }
        WebCanvasRenderer::submit_routed(self, request, draw.route(), draw.texture_region())
    }

    fn submit_text_run(
        &mut self,
        draw: &::mirui::render::PreparedDraw<'_>,
        identity: TextRunIdentity,
    ) -> Result<(), RenderError> {
        self.current_text_run = Some(identity);
        let result = <Self as Renderer>::submit(self, draw);
        self.current_text_run = None;
        result
    }

    fn prepare<'data>(
        &mut self,
        request: DrawRequest<'_, 'data>,
        route: RenderRoute,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<Result<crate::render::PreparedDraw<'data>, RenderError>> {
        let result = if route == RenderRoute::Native {
            crate::render::PreparedDraw::poll_upload(request, route, self.viewport.scale(), cx)
        } else {
            crate::render::PreparedDraw::poll_complete(request, route, self.viewport.scale(), cx)
        };
        if let core::task::Poll::Ready(Err(error)) = result {
            self.failure.get_or_insert(error);
        }
        result
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        WebCanvasRenderer::flush(self)
    }

    fn output_scale(&self) -> Fixed {
        WebCanvasRenderer::output_scale(self)
    }

    fn plan_scope(&self, bounds: &Rect) -> Result<FallbackRegion, RenderError> {
        FallbackRegion::from_logical_bounds(
            *bounds,
            self.viewport,
            self.factory
                .projective_fallback
                .as_ref()
                .map(|fallback| fallback.capacity()),
        )
    }

    fn supports_offscreen(&self) -> bool {
        WebCanvasRenderer::supports_offscreen(self)
    }

    fn offscreen_format(&self) -> Option<ColorFormat> {
        WebCanvasRenderer::offscreen_format(self)
    }

    fn sample_target_region(&self, src: &Rect) -> Result<Option<Texture<'static>>, RenderError> {
        WebCanvasRenderer::sample_target_region(self, src)
    }

    fn read_target_region(&self, src: &Rect, dst: &mut Texture) -> Result<(), RenderError> {
        WebCanvasRenderer::read_target_region(self, src, dst)
    }

    fn modify_target_region(
        &mut self,
        src: &Rect,
        f: &mut dyn FnMut(&mut Texture) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        WebCanvasRenderer::modify_target_region(self, src, f)
    }
}

impl<S: AsRef<[u8]> + AsMut<[u8]>> WebCanvasRenderer<'_, S> {
    fn needs_blit_fallback(request: &DrawRequest<'_, '_>) -> bool {
        match request.command {
            DrawCommand::Blit {
                quad: Some(quad),
                texture,
                src_rect,
                radius,
                composite,
                ..
            } => {
                let resolved = texture.resolve_src_rect(*src_rect);
                *radius > Fixed::ZERO
                    || *composite != CompositeMode::SourceOver
                    || !quad_is_parallelogram(quad)
                    || quad_to_affine(quad, &Rect::new(0, 0, resolved.w, resolved.h)).is_none()
            }
            DrawCommand::Blit {
                quad: None,
                radius,
                transform,
                ..
            } => {
                *radius > Fixed::ZERO
                    && transform.classify() != crate::types::TransformClass::Identity
            }
            _ => false,
        }
    }

    fn needs_paint_fallback(request: &DrawRequest<'_, '_>) -> bool {
        match request.command {
            DrawCommand::FillPath {
                paint: Paint::LinearGradient(gradient),
                ..
            } => gradient.spread != crate::render::paint::SpreadMode::Pad,
            DrawCommand::FillPath {
                paint: Paint::RadialGradient(gradient),
                ..
            } => gradient.spread != crate::render::paint::SpreadMode::Pad,
            DrawCommand::StrokePath { paint, .. } => !matches!(paint, Paint::Color(_)),
            _ => false,
        }
    }

    fn dpr(&self) -> f64 {
        self.viewport.scale().to_f32() as f64
    }

    fn context_transform(&self) -> [f64; 6] {
        self.known_transform.unwrap_or_else(|| {
            let transform = self
                .ctx()
                .get_transform()
                .expect("CanvasRenderingContext2d.getTransform");
            [
                transform.a(),
                transform.b(),
                transform.c(),
                transform.d(),
                transform.e(),
                transform.f(),
            ]
        })
    }

    /// `None` when OOB — `getImageData` would silently return transparent
    /// black for the out-of-canvas portion (W3C spec).
    fn physical_clip_rect(&self, src: &Rect) -> Option<PhysicalRect> {
        let (pw, ph) = self.viewport.physical_size();
        let rect = self
            .viewport
            .physical_rect_in(*src, u32::from(pw), u32::from(ph))?;
        match self.physical_clip {
            Some(clip) => rect.intersection(clip),
            None => Some(rect),
        }
    }

    /// Clip in physical pixels so partial redraw edges do not blend with retained pixels. The scissor stays in screen space regardless of the current widget transform.
    fn push_rect_clip(&self, clip: &Rect) {
        let ctx = self.ctx();
        let saved = self.context_transform();
        ctx.save();
        ctx.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
            .expect("setTransform(identity)");
        ctx.begin_path();
        if let Some(physical) = self.physical_clip_rect(clip) {
            ctx.rect(
                f64::from(physical.x()),
                f64::from(physical.y()),
                f64::from(physical.width()),
                f64::from(physical.height()),
            );
        } else {
            ctx.rect(0.0, 0.0, 0.0, 0.0);
        }
        ctx.clip();
        ctx.set_transform(saved[0], saved[1], saved[2], saved[3], saved[4], saved[5])
            .expect("setTransform(restore)");
    }

    fn pop_rect_clip(&self) {
        self.ctx().restore();
    }

    fn set_fill(&self, color: &Color, opa: u8) {
        let ctx = self.ctx();
        ctx.set_global_alpha((color.a as f64 * opa as f64) / (255.0 * 255.0));
        ctx.set_fill_style_str(&css_color(color));
    }

    fn set_stroke(&self, color: &Color, width: Fixed, opa: u8) {
        let ctx = self.ctx();
        ctx.set_global_alpha((color.a as f64 * opa as f64) / (255.0 * 255.0));
        ctx.set_stroke_style_str(&css_color(color));
        ctx.set_line_width((width.to_f32() as f64).max(1.0));
    }

    fn set_fill_paint_transform(&self, paint: &Paint, bbox: Rect) {
        let (units, transform) = match paint {
            Paint::Color(_) => return,
            Paint::LinearGradient(gradient) => (gradient.units, gradient.transform),
            Paint::RadialGradient(gradient) => (gradient.units, gradient.transform),
        };
        let ctx = self.ctx();
        if units == crate::render::paint::GradientUnits::ObjectBoundingBox {
            ctx.transform(
                bbox.w.to_f32() as f64,
                0.0,
                0.0,
                bbox.h.to_f32() as f64,
                bbox.x.to_f32() as f64,
                bbox.y.to_f32() as f64,
            )
            .expect("valid gradient object bounds");
        }
        ctx.transform(
            transform.m00.to_f32() as f64,
            transform.m10.to_f32() as f64,
            transform.m01.to_f32() as f64,
            transform.m11.to_f32() as f64,
            transform.tx.to_f32() as f64,
            transform.ty.to_f32() as f64,
        )
        .expect("valid gradient transform");
    }

    fn set_paint_style(&self, paint: &Paint, opa: u8) {
        let ctx = self.ctx();
        match paint {
            Paint::Color(color) => self.set_fill(color, opa),
            Paint::LinearGradient(gradient) => {
                ctx.set_global_alpha(1.0);
                let (sx, sy, ex, ey) = map_gradient_points(
                    gradient.start,
                    gradient.end,
                    crate::render::paint::GradientUnits::UserSpaceOnUse,
                    None,
                );
                let grad = ctx.create_linear_gradient(sx, sy, ex, ey);
                add_gradient_stops(&grad, &gradient.stops, opa);
                ctx.set_fill_style_canvas_gradient(&grad);
            }
            Paint::RadialGradient(gradient) => {
                ctx.set_global_alpha(1.0);
                let units = crate::render::paint::GradientUnits::UserSpaceOnUse;
                let (fx, fy) = map_point(gradient.focal, units, None);
                let fr = map_scalar_grad(gradient.focal_radius, units, None);
                let (cx, cy) = map_point(gradient.center, units, None);
                let r = map_scalar_grad(gradient.radius, units, None);
                if let Ok(grad) = ctx.create_radial_gradient(fx, fy, fr, cx, cy, r) {
                    add_gradient_stops(&grad, &gradient.stops, opa);
                    ctx.set_fill_style_canvas_gradient(&grad);
                } else {
                    self.set_fill(&Color::rgba(0, 0, 0, 0), opa);
                }
            }
        }
    }

    #[expect(clippy::too_many_arguments, reason = "Canvas stroke parameters")]
    fn set_stroke_style(
        &self,
        paint: &Paint,
        width: Fixed,
        opa: u8,
        cap: LineCap,
        join: LineJoin,
        miter_limit: Fixed,
        bbox: Option<Rect>,
    ) {
        let ctx = self.ctx();
        ctx.set_line_width((width.to_f32() as f64).max(1.0));
        ctx.set_line_cap(line_cap_str(cap));
        ctx.set_line_join(line_join_str(join));
        ctx.set_miter_limit(miter_limit.to_f32().max(0.0) as f64);
        match paint {
            Paint::Color(color) => self.set_stroke(color, width, opa),
            Paint::LinearGradient(gradient) => {
                ctx.set_global_alpha(1.0);
                let (sx, sy, ex, ey) =
                    map_gradient_points(gradient.start, gradient.end, gradient.units, bbox);
                let grad = ctx.create_linear_gradient(sx, sy, ex, ey);
                add_gradient_stops(&grad, &gradient.stops, opa);
                ctx.set_stroke_style_canvas_gradient(&grad);
            }
            Paint::RadialGradient(gradient) => {
                ctx.set_global_alpha(1.0);
                let (fx, fy) = map_point(gradient.focal, gradient.units, bbox);
                let fr = map_scalar_grad(gradient.focal_radius, gradient.units, bbox);
                let (cx, cy) = map_point(gradient.center, gradient.units, bbox);
                let r = map_scalar_grad(gradient.radius, gradient.units, bbox);
                if let Ok(grad) = ctx.create_radial_gradient(fx, fy, fr, cx, cy, r) {
                    add_gradient_stops(&grad, &gradient.stops, opa);
                    ctx.set_stroke_style_canvas_gradient(&grad);
                } else {
                    self.set_stroke(&paint_color(paint), width, opa);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_inner(
        &mut self,
        src: &Texture,
        src_rect: &Rect,
        dst: Point,
        dst_size: Point,
        clip: &Rect,
        opa: u8,
        radius: Fixed,
        composite: CompositeMode,
        source: Option<&crate::render::texture::TextureRegion<'_>>,
    ) {
        if opa == 0 {
            return;
        }
        let uploaded =
            match texture_pool::source_canvas(&mut self.factory.texture_pool, src, source) {
                Ok(uploaded) => uploaded,
                Err(error) => {
                    self.failure.get_or_insert(error);
                    return;
                }
            };
        let canvas_ref = uploaded.canvas();

        self.push_rect_clip(clip);
        let ctx = self.ctx();
        let prev_alpha = ctx.global_alpha();
        let prev_composite = ctx.global_composite_operation().unwrap_or_default();
        let prev_smoothing = ctx.image_smoothing_enabled();
        ctx.set_global_alpha(opa as f64 / 255.0);
        ctx.set_image_smoothing_enabled(false);
        let op = match composite {
            CompositeMode::SourceOver => "source-over",
            CompositeMode::Add => "lighter",
            CompositeMode::Screen => "screen",
            CompositeMode::Multiply => "multiply",
            CompositeMode::Darken => "darken",
            CompositeMode::Lighten => "lighten",
            CompositeMode::Difference => "difference",
        };
        let _ = ctx.set_global_composite_operation(op);

        if radius > Fixed::ZERO {
            let saved = self.context_transform();
            let d = self.dpr();
            ctx.set_transform(d, 0.0, 0.0, d, 0.0, 0.0)
                .expect("setTransform(dpr)");
            ctx.save();
            ctx.begin_path();
            let x = dst.x.to_f32() as f64;
            let y = dst.y.to_f32() as f64;
            let w = dst_size.x.to_f32() as f64;
            let h = dst_size.y.to_f32() as f64;
            let r = radius.to_f32() as f64;
            let r = r.min(w / 2.0).min(h / 2.0);
            ctx.move_to(x + r, y);
            let _ = ctx.arc(x + w - r, y + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
            let _ = ctx.arc(x + w - r, y + h - r, r, 0.0, std::f64::consts::FRAC_PI_2);
            let _ = ctx.arc(
                x + r,
                y + h - r,
                r,
                std::f64::consts::FRAC_PI_2,
                std::f64::consts::PI,
            );
            let _ = ctx.arc(
                x + r,
                y + r,
                r,
                std::f64::consts::PI,
                std::f64::consts::FRAC_PI_2 * 3.0,
            );
            ctx.close_path();
            ctx.clip();
            ctx.set_transform(saved[0], saved[1], saved[2], saved[3], saved[4], saved[5])
                .expect("setTransform(restore)");
        }

        let result = ctx
            .draw_image_with_offscreen_canvas_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
                canvas_ref,
                src_rect.x.to_f32() as f64,
                src_rect.y.to_f32() as f64,
                src_rect.w.to_f32() as f64,
                src_rect.h.to_f32() as f64,
                dst.x.to_f32() as f64,
                dst.y.to_f32() as f64,
                dst_size.x.to_f32() as f64,
                dst_size.y.to_f32() as f64,
            );
        if radius > Fixed::ZERO {
            ctx.restore();
        }

        ctx.set_global_alpha(prev_alpha);
        ctx.set_image_smoothing_enabled(prev_smoothing);
        let _ = ctx.set_global_composite_operation(&prev_composite);
        self.pop_rect_clip();
        if result.is_err() {
            self.failure.get_or_insert(RenderError::BackendFailure);
        }
    }

    /// Affine quads use `setTransform` + `roundRect`; perspective
    /// quads fall back to `Path::rounded_quad`'s cubic bezier
    /// approximation — Canvas 2D has no homography.
    fn fill_quad_inner(
        &mut self,
        q: &[Point; 4],
        area: &Rect,
        clip: &Rect,
        paint: &Paint,
        radius: Fixed,
        opa: u8,
    ) {
        self.push_rect_clip(clip);
        let color = paint_color(paint);
        self.set_fill(&color, opa);
        if let Some(m) = quad_to_affine(q, area) {
            let ctx = self.ctx();
            let dpr = self.dpr();
            ctx.save();
            ctx.set_transform(
                m.0 * dpr,
                m.1 * dpr,
                m.2 * dpr,
                m.3 * dpr,
                m.4 * dpr,
                m.5 * dpr,
            )
            .expect("setTransform");
            self.fill_axis_aligned(area, radius);
            ctx.restore();
        } else {
            self.build_path(&Path::rounded_quad(q, radius));
            self.ctx().fill();
        }
        self.pop_rect_clip();
    }

    #[expect(clippy::too_many_arguments, reason = "DrawCommand border parameters")]
    fn stroke_quad_inner(
        &mut self,
        q: &[Point; 4],
        area: &Rect,
        width: Fixed,
        clip: &Rect,
        paint: &Paint,
        radius: Fixed,
        opa: u8,
    ) {
        if width <= Fixed::ZERO || area.w <= Fixed::ZERO || area.h <= Fixed::ZERO || opa == 0 {
            return;
        }
        self.push_rect_clip(clip);
        let color = paint_color(paint);
        self.set_fill(&color, opa);
        if let Some(m) = quad_to_affine(q, area) {
            if let Some(ring) =
                crate::render::path::inward_border_ring_commands(*area, width, radius)
            {
                let ctx = self.ctx();
                let dpr = self.dpr();
                ctx.save();
                ctx.set_transform(
                    m.0 * dpr,
                    m.1 * dpr,
                    m.2 * dpr,
                    m.3 * dpr,
                    m.4 * dpr,
                    m.5 * dpr,
                )
                .expect("setTransform");
                self.build_path_cmds(ring.commands());
                ctx.fill_with_canvas_winding_rule(CanvasWindingRule::Evenodd);
                ctx.restore();
            }
        } else if let Some(ring) =
            crate::render::path::inward_quad_border_ring_commands(q, width, radius)
        {
            self.build_path_cmds(ring.commands());
            self.ctx()
                .fill_with_canvas_winding_rule(CanvasWindingRule::Evenodd);
        }
        self.pop_rect_clip();
    }

    fn fill_axis_aligned(&self, area: &Rect, radius: Fixed) {
        let ctx = self.ctx();
        let x = area.x.to_f32() as f64;
        let y = area.y.to_f32() as f64;
        let w = area.w.to_f32() as f64;
        let h = area.h.to_f32() as f64;
        let r = radius.to_f32().max(0.0) as f64;
        if r <= 0.0 {
            ctx.fill_rect(x, y, w, h);
        } else {
            ctx.begin_path();
            if ctx
                .round_rect_with_f64(x, y, w, h, r.min(w * 0.5).min(h * 0.5))
                .is_err()
            {
                ctx.rect(x, y, w, h);
            }
            ctx.fill();
        }
    }

    /// Affine quads use a direct Canvas transform. Projective quads retain
    /// the legacy mesh approximation until the checked fallback owns them.
    fn blit_quad_inner(
        &mut self,
        src: &Texture,
        src_rect: &Rect,
        q: &[Point; 4],
        clip: &Rect,
        opa: u8,
        source: Option<&crate::render::texture::TextureRegion<'_>>,
    ) {
        if opa == 0 {
            return;
        }
        const MESH_N: i32 = 8;

        let uploaded =
            match texture_pool::source_canvas(&mut self.factory.texture_pool, src, source) {
                Ok(uploaded) => uploaded,
                Err(error) => {
                    self.failure.get_or_insert(error);
                    return;
                }
            };
        let canvas_ref = uploaded.canvas();

        self.push_rect_clip(clip);
        let ctx = self.ctx();
        let prev_alpha = ctx.global_alpha();
        let prev_smoothing = ctx.image_smoothing_enabled();
        ctx.set_global_alpha(opa as f64 / 255.0);
        ctx.set_image_smoothing_enabled(false);
        let sx = src_rect.x.to_f32() as f64;
        let sy = src_rect.y.to_f32() as f64;
        let src_w = src_rect.w.to_f32() as f64;
        let src_h = src_rect.h.to_f32() as f64;
        let full_w = src.width as f64;
        let full_h = src.height as f64;
        if let Some(m) = quad_to_affine(q, &Rect::new(0, 0, src_rect.w, src_rect.h)) {
            let dpr = self.dpr();
            ctx.set_transform(
                m.0 * dpr,
                m.1 * dpr,
                m.2 * dpr,
                m.3 * dpr,
                m.4 * dpr,
                m.5 * dpr,
            )
            .expect("setTransform");
            let failed = ctx
                .draw_image_with_offscreen_canvas_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
                    canvas_ref, sx, sy, src_w, src_h, 0.0, 0.0, src_w, src_h,
                )
                .is_err();
            ctx.set_global_alpha(prev_alpha);
            ctx.set_image_smoothing_enabled(prev_smoothing);
            self.pop_rect_clip();
            if failed {
                self.failure.get_or_insert(RenderError::BackendFailure);
            }
            return;
        }
        // Quad index order matches `apply_rect`: 0=TL, 1=TR, 2=BR, 3=BL.
        let interp = |u: f64, v: f64| -> (f64, f64) {
            let q0x = q[0].x.to_f32() as f64;
            let q0y = q[0].y.to_f32() as f64;
            let q1x = q[1].x.to_f32() as f64;
            let q1y = q[1].y.to_f32() as f64;
            let q2x = q[2].x.to_f32() as f64;
            let q2y = q[2].y.to_f32() as f64;
            let q3x = q[3].x.to_f32() as f64;
            let q3y = q[3].y.to_f32() as f64;
            let top_x = q0x * (1.0 - u) + q1x * u;
            let top_y = q0y * (1.0 - u) + q1y * u;
            let bot_x = q3x * (1.0 - u) + q2x * u;
            let bot_y = q3y * (1.0 - u) + q2y * u;
            (top_x * (1.0 - v) + bot_x * v, top_y * (1.0 - v) + bot_y * v)
        };

        let mut failed = false;
        'mesh: for j in 0..MESH_N {
            for i in 0..MESH_N {
                let u0 = i as f64 / MESH_N as f64;
                let v0 = j as f64 / MESH_N as f64;
                let u1 = (i + 1) as f64 / MESH_N as f64;
                let v1 = (j + 1) as f64 / MESH_N as f64;
                let s00 = (sx + u0 * src_w, sy + v0 * src_h);
                let s10 = (sx + u1 * src_w, sy + v0 * src_h);
                let s11 = (sx + u1 * src_w, sy + v1 * src_h);
                let s01 = (sx + u0 * src_w, sy + v1 * src_h);
                let d00 = interp(u0, v0);
                let d10 = interp(u1, v0);
                let d11 = interp(u1, v1);
                let d01 = interp(u0, v1);
                if !draw_textured_triangle(
                    ctx, canvas_ref, full_w, full_h, s00, s10, s11, d00, d10, d11,
                ) || !draw_textured_triangle(
                    ctx, canvas_ref, full_w, full_h, s00, s11, s01, d00, d11, d01,
                ) {
                    failed = true;
                    break 'mesh;
                }
            }
        }
        ctx.set_global_alpha(prev_alpha);
        ctx.set_image_smoothing_enabled(prev_smoothing);
        self.pop_rect_clip();
        if failed {
            self.failure.get_or_insert(RenderError::BackendFailure);
        }
    }

    /// Walk a `Path` and translate it into Canvas 2D path operations.
    /// Coordinates are logical; the active context transform applies
    /// the DPR + widget transform once for the whole frame's draw.
    fn build_path(&self, path: &Path) {
        self.build_path_cmds(path.commands());
    }

    fn build_path_cmds(&self, cmds: &[PathCmd]) {
        let ctx = self.ctx();
        ctx.begin_path();
        for cmd in cmds.iter() {
            match cmd {
                PathCmd::MoveTo(p) => {
                    ctx.move_to(p.x.to_f32() as f64, p.y.to_f32() as f64);
                }
                PathCmd::LineTo(p) => {
                    ctx.line_to(p.x.to_f32() as f64, p.y.to_f32() as f64);
                }
                PathCmd::QuadTo { ctrl, end } => {
                    ctx.quadratic_curve_to(
                        ctrl.x.to_f32() as f64,
                        ctrl.y.to_f32() as f64,
                        end.x.to_f32() as f64,
                        end.y.to_f32() as f64,
                    );
                }
                PathCmd::CubicTo { ctrl1, ctrl2, end } => {
                    ctx.bezier_curve_to(
                        ctrl1.x.to_f32() as f64,
                        ctrl1.y.to_f32() as f64,
                        ctrl2.x.to_f32() as f64,
                        ctrl2.y.to_f32() as f64,
                        end.x.to_f32() as f64,
                        end.y.to_f32() as f64,
                    );
                }
                PathCmd::Close => ctx.close_path(),
            }
        }
    }
}

impl<S: AsRef<[u8]> + AsMut<[u8]>> WebCanvasRenderer<'_, S> {
    fn draw_projective_plan(
        &mut self,
        plan: ProjectiveFallbackPlan,
        command: &DrawCommand,
        projective: &Transform3D,
    ) -> Result<(), RenderError> {
        if plan.width() == 0 || plan.height() == 0 {
            return Ok(());
        }
        let image = self
            .ctx()
            .get_image_data(
                f64::from(plan.x()),
                f64::from(plan.y()),
                f64::from(plan.width()),
                f64::from(plan.height()),
            )
            .map_err(|_| RenderError::BackendFailure)?;
        let source = image.data();
        let fallback = self
            .factory
            .projective_fallback
            .as_mut()
            .ok_or(ProjectiveDrawError::MissingFallbackStorage)?;
        fallback.copy_from_packed_rgba8(plan, &source.0)?;
        fallback.render(plan, command, projective, self.viewport)?;
        let output = web_sys::ImageData::new_with_u8_clamped_array_and_sh(
            wasm_bindgen::Clamped(fallback.packed_rgba8_mut(plan)?),
            u32::from(plan.width()),
            u32::from(plan.height()),
        )
        .map_err(|_| RenderError::BackendFailure)?;
        self.ctx()
            .put_image_data(&output, f64::from(plan.x()), f64::from(plan.y()))
            .map_err(|_| RenderError::BackendFailure)
    }

    fn classify_gradient_fill(paint: &Paint, bbox: Option<Rect>) -> Result<(), RenderError> {
        use crate::render::paint::SpreadMode;

        let spread = match paint {
            Paint::Color(_) => return Ok(()),
            Paint::LinearGradient(gradient) => gradient.spread,
            Paint::RadialGradient(gradient) => gradient.spread,
        };
        let Some(bbox) = bbox else {
            return Err(RenderError::InvalidGeometry);
        };
        if crate::render::paint::GradientPaint::new(paint, Transform::IDENTITY, bbox).is_none() {
            return Err(RenderError::InvalidGeometry);
        }
        if spread == SpreadMode::Pad {
            Ok(())
        } else {
            Err(RenderError::Unsupported(RenderFeature::GradientPaint))
        }
    }

    fn classify_request(request: &DrawRequest<'_, '_>) -> Result<(), RenderError> {
        request.validate_texture()?;
        let projected = !request.projective.is_identity();
        match request.command {
            DrawCommand::FillPath { path, paint, .. } if !projected => {
                Self::classify_gradient_fill(paint, path.bbox())?;
            }
            DrawCommand::StrokePath { paint, .. }
                if !projected && !matches!(paint, Paint::Color(_)) =>
            {
                return Err(RenderError::Unsupported(RenderFeature::GradientPaint));
            }
            _ => {}
        }
        Ok(())
    }
}

impl<S: AsRef<[u8]> + AsMut<[u8]>> WebCanvasRenderer<'_, S> {
    fn is_polygonal_path(path: &Path) -> bool {
        path.cmds.iter().all(|cmd| {
            matches!(
                cmd,
                PathCmd::MoveTo(_) | PathCmd::LineTo(_) | PathCmd::Close
            )
        })
    }

    fn build_projected_polygon_path(
        &self,
        path: &Path,
        transform: &Transform,
        projective: &Transform3D,
    ) -> Result<(), RenderError> {
        let ctx = self.ctx();
        ctx.begin_path();
        for cmd in path.cmds.iter() {
            match cmd {
                PathCmd::MoveTo(p) => {
                    let pt = projective
                        .apply_point(transform.apply_point(*p))
                        .ok_or(RenderError::InvalidGeometry)?;
                    ctx.move_to(pt.x.to_f32() as f64, pt.y.to_f32() as f64);
                }
                PathCmd::LineTo(p) => {
                    let pt = projective
                        .apply_point(transform.apply_point(*p))
                        .ok_or(RenderError::InvalidGeometry)?;
                    ctx.line_to(pt.x.to_f32() as f64, pt.y.to_f32() as f64);
                }
                PathCmd::Close => ctx.close_path(),
                _ => return Err(RenderError::Unsupported(RenderFeature::ProjectiveGeometry)),
            }
        }
        Ok(())
    }

    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        // Restoring a clip does not sample geometry or require fallback storage.
        if matches!(request.command, DrawCommand::PopClip) {
            return Ok(RenderRoute::Native);
        }
        request.validate_projection()?;
        request.validate_texture()?;
        request.validate_write_boundary(self.viewport)?;
        if let DrawCommand::PushClip { path, .. } = request.command
            && !request.projective.is_identity()
        {
            return if Self::is_polygonal_path(path) {
                Ok(RenderRoute::Native)
            } else {
                Err(RenderError::Unsupported(RenderFeature::ProjectiveGeometry))
            };
        }
        if let DrawCommand::ApplyBlur { alpha, region } = request.command {
            if !request.projective.is_identity() {
                return Err(RenderError::Unsupported(RenderFeature::ProjectiveGeometry));
            }
            if *alpha <= Fixed::ZERO || *alpha >= Fixed::ONE {
                return Ok(RenderRoute::Native);
            }
            let fallback = self.factory.projective_fallback.as_ref();
            return RenderRoute::target_readback(
                self.physical_clip_rect(region),
                fallback.as_ref().map(|f| f.capacity()),
                PlaneRequirements::CPU,
            );
        }
        let paint_fallback = Self::needs_paint_fallback(request);
        if !paint_fallback {
            Self::classify_request(request)?;
        }
        if request.projective.is_identity()
            && !Self::needs_blit_fallback(request)
            && !paint_fallback
        {
            return Ok(RenderRoute::Native);
        }
        let fallback = self
            .factory
            .projective_fallback
            .as_ref()
            .ok_or(RenderError::MissingWorkspace)?;
        let plan = fallback
            .plan(
                request.command,
                &request.clip,
                &request.projective,
                self.viewport,
            )
            .map_err(RenderError::from)?;
        Ok(RenderRoute::ExactFallback(plan.region()))
    }

    fn submit_routed(
        &mut self,
        request: &DrawRequest<'_, '_>,
        route: RenderRoute,
        source: Option<&crate::render::texture::TextureRegion<'_>>,
    ) -> Result<(), RenderError> {
        if matches!(request.command, DrawCommand::PopClip) {
            return self.end_path_clip();
        }
        if let Some(error) = self.failure {
            return Err(error);
        }
        let saved = self.physical_clip;
        request.validate_write_boundary(self.viewport)?;
        self.physical_clip = request.physical_clip;
        let result = request.clip_route(route).and_then(|route| {
            self.submit_clipped(request, route, source)?;
            if let Some(observe) = &mut self.factory.draw_observer
                && !matches!(route, RenderRoute::ExactFallback(r) if r.rect().is_empty())
                && request.clip.w > Fixed::ZERO
                && request.clip.h > Fixed::ZERO
                && !request.physical_clip.is_some_and(|clip| clip.is_empty())
            {
                observe(request);
            }
            Ok(())
        });
        self.physical_clip = saved;
        result
    }

    fn submit_clipped(
        &mut self,
        request: &DrawRequest<'_, '_>,
        route: RenderRoute,
        source: Option<&crate::render::texture::TextureRegion<'_>>,
    ) -> Result<(), RenderError> {
        request.validate_projection()?;
        request.validate_texture()?;
        if let DrawCommand::PushClip {
            path,
            transform,
            fill_rule,
        } = request.command
            && !request.projective.is_identity()
        {
            if route != RenderRoute::Native {
                return Err(RenderError::InvalidGeometry);
            }
            self.begin_path_clip();
            let dpr = self.dpr();
            self.ctx()
                .set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0)
                .map_err(|_| RenderError::BackendFailure)?;
            if let Err(err) =
                self.build_projected_polygon_path(path, transform, &request.projective)
            {
                let _ = self.end_path_clip();
                return Err(err);
            }
            match fill_rule {
                crate::render::raster::FillRule::EvenOdd => {
                    self.ctx()
                        .clip_with_canvas_winding_rule(CanvasWindingRule::Evenodd);
                }
                crate::render::raster::FillRule::NonZero => {
                    self.ctx().clip();
                }
            }
            return Ok(());
        }
        if let DrawCommand::ApplyBlur { alpha, region } = request.command {
            return self.blur_target_region(*alpha, region);
        }
        let paint_fallback = Self::needs_paint_fallback(request);
        if !paint_fallback {
            Self::classify_request(request)?;
        }
        let needs_fallback = !request.projective.is_identity()
            || Self::needs_blit_fallback(request)
            || paint_fallback;
        if !needs_fallback {
            if route != RenderRoute::Native {
                return Err(RenderError::InvalidGeometry);
            }
            self.draw(request.command, &request.clip, source);
            return if let Some(error) = self.failure {
                Err(error)
            } else {
                Ok(())
            };
        }
        let RenderRoute::ExactFallback(region) = route else {
            return Err(RenderError::InvalidGeometry);
        };
        let fallback = self
            .factory
            .projective_fallback
            .as_ref()
            .ok_or(RenderError::MissingWorkspace)?;
        if region.required_bytes() > fallback.capacity() {
            return Err(RenderError::InsufficientWorkspace {
                required_bytes: region.required_bytes(),
                capacity_bytes: fallback.capacity(),
            });
        }
        let requirements = self
            .factory
            .projective_fallback
            .as_ref()
            .map(|fallback| fallback.requirements())
            .ok_or(RenderError::MissingWorkspace)?;
        let plan = ProjectiveFallbackPlan::from_region(region, self.viewport, requirements)
            .map_err(RenderError::from)?;
        self.draw_projective_plan(plan, request.command, &request.projective)
    }

    fn output_scale(&self) -> Fixed {
        self.viewport.scale()
    }

    fn supports_offscreen(&self) -> bool {
        true
    }

    fn offscreen_format(&self) -> Option<ColorFormat> {
        Some(ColorFormat::RGBA8888)
    }

    fn sample_target_region(
        &self,
        src: &Rect,
    ) -> Result<Option<crate::render::texture::Texture<'static>>, RenderError> {
        let (sx0, sy0, sx1, sy1) = self.viewport.rect_to_physical_pixel_bounds(*src);
        let (pw, ph) = self.viewport.physical_size();
        if sx0 >= i32::from(pw) || sy0 >= i32::from(ph) || sx1 <= 0 || sy1 <= 0 {
            return Ok(None);
        }
        let w = u16::try_from((sx1 - sx0).max(1)).map_err(|_| RenderError::InvalidGeometry)?;
        let h = u16::try_from((sy1 - sy0).max(1)).map_err(|_| RenderError::InvalidGeometry)?;
        let mut tex = crate::render::texture::Texture::owned(w, h, ColorFormat::RGBA8888)?;
        self.read_target_region(src, &mut tex)?;
        Ok(Some(tex))
    }

    fn read_target_region(
        &self,
        src: &Rect,
        dst: &mut crate::render::texture::Texture,
    ) -> Result<(), RenderError> {
        let Some(phys) = self.physical_clip_rect(src) else {
            return Ok(());
        };
        let img = self
            .ctx()
            .get_image_data(
                f64::from(phys.x()),
                f64::from(phys.y()),
                f64::from(phys.width()),
                f64::from(phys.height()),
            )
            .map_err(|_| RenderError::BackendFailure)?;
        let (x, y, _, _) = self.viewport.rect_to_physical_pixel_bounds(*src);
        crate::render::renderer::copy_packed_rgba8(&img.data().0, phys, (x, y), dst)
    }

    fn modify_target_region(
        &mut self,
        src: &Rect,
        f: &mut dyn FnMut(&mut crate::render::texture::Texture) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        let Some(mut tex) = self.sample_target_region(src)? else {
            return Ok(false);
        };
        f(&mut tex)?;
        let Some(phys) = self.physical_clip_rect(src) else {
            return Ok(false);
        };
        let (sx0, sy0, _, _) = self.viewport.rect_to_physical_pixel_bounds(*src);
        let pixels = tex.read_pixels()?;
        let rgba = pixels.rgba8_upload_pixels()?;
        let tex_w = usize::from(tex.width);
        let cw = usize::from(phys.width());
        let ch = usize::from(phys.height());
        let cropped: alloc::borrow::Cow<'_, [u8]> = if sx0 == i32::from(phys.x())
            && sy0 == i32::from(phys.y())
            && tex.width == phys.width()
            && tex.height == phys.height()
        {
            rgba
        } else {
            let ox = (i32::from(phys.x()) - sx0).max(0) as usize;
            let oy = (i32::from(phys.y()) - sy0).max(0) as usize;
            let mut out = alloc::vec![0u8; cw * ch * 4];
            for row in 0..ch {
                let src_start = ((oy + row) * tex_w + ox) * 4;
                let dst_start = row * cw * 4;
                out[dst_start..dst_start + cw * 4]
                    .copy_from_slice(&rgba[src_start..src_start + cw * 4]);
            }
            alloc::borrow::Cow::Owned(out)
        };
        let Ok(img) = web_sys::ImageData::new_with_u8_clamped_array_and_sh(
            wasm_bindgen::Clamped(cropped.as_ref()),
            u32::from(phys.width()),
            u32::from(phys.height()),
        ) else {
            return Err(RenderError::BackendFailure);
        };
        self.ctx()
            .put_image_data(&img, f64::from(phys.x()), f64::from(phys.y()))
            .map_err(|_| RenderError::BackendFailure)?;
        Ok(true)
    }

    fn draw(
        &mut self,
        cmd: &DrawCommand,
        clip: &Rect,
        source: Option<&crate::render::texture::TextureRegion<'_>>,
    ) {
        if self.failure.is_some() {
            return;
        }
        let dpr = self.dpr();

        match cmd {
            DrawCommand::PushClip {
                path,
                transform,
                fill_rule,
            } => {
                self.begin_path_clip();
                let ctx = self.ctx();
                let tf = transform;
                ctx.set_transform(
                    tf.m00.to_f32() as f64 * dpr,
                    tf.m10.to_f32() as f64 * dpr,
                    tf.m01.to_f32() as f64 * dpr,
                    tf.m11.to_f32() as f64 * dpr,
                    tf.tx.to_f32() as f64 * dpr,
                    tf.ty.to_f32() as f64 * dpr,
                )
                .unwrap();
                self.build_path(path);
                match fill_rule {
                    crate::render::raster::FillRule::EvenOdd => {
                        ctx.clip_with_canvas_winding_rule(CanvasWindingRule::Evenodd);
                    }
                    crate::render::raster::FillRule::NonZero => {
                        ctx.clip();
                    }
                }
                return;
            }
            DrawCommand::PopClip => {
                let _ = self.end_path_clip();
                return;
            }
            DrawCommand::ApplyBlur { alpha, region } => {
                let _ = self.blur_target_region(*alpha, region);
                return;
            }
            _ => {}
        }

        let tf = cmd.transform();
        let has_quad = matches!(
            cmd,
            DrawCommand::Fill { quad: Some(_), .. }
                | DrawCommand::Border { quad: Some(_), .. }
                | DrawCommand::Blit { quad: Some(_), .. }
        );
        let matrix = if has_quad {
            [dpr, 0.0, 0.0, dpr, 0.0, 0.0]
        } else {
            [
                tf.m00.to_f32() as f64 * dpr,
                tf.m10.to_f32() as f64 * dpr,
                tf.m01.to_f32() as f64 * dpr,
                tf.m11.to_f32() as f64 * dpr,
                tf.tx.to_f32() as f64 * dpr,
                tf.ty.to_f32() as f64 * dpr,
            ]
        };
        let ctx = self.ctx();
        ctx.save();
        ctx.set_transform(
            matrix[0], matrix[1], matrix[2], matrix[3], matrix[4], matrix[5],
        )
        .expect("setTransform");
        let previous_transform = self.known_transform.replace(matrix);

        match cmd {
            DrawCommand::Fill {
                area,
                quad: Some(q),
                color,
                radius,
                opa,
                ..
            } => {
                let paint = Paint::Color(*color);
                self.fill_quad_inner(q, area, clip, &paint, *radius, *opa);
            }
            DrawCommand::Fill {
                area,
                color,
                radius,
                opa,
                ..
            } => {
                self.fill_rect(area, clip, color, *radius, *opa);
            }
            DrawCommand::Border {
                area,
                quad: Some(q),
                width,
                color,
                radius,
                opa,
                ..
            } => {
                let paint = Paint::Color(*color);
                self.stroke_quad_inner(q, area, *width, clip, &paint, *radius, *opa);
            }
            DrawCommand::Border {
                area,
                width,
                radius,
                color,
                opa,
                ..
            } => {
                self.stroke_rect(area, clip, *width, color, *radius, *opa);
            }
            DrawCommand::Blit {
                quad: Some(q),
                texture,
                src_rect,
                opa,
                ..
            } => {
                let resolved = texture.resolve_src_rect(*src_rect);
                self.blit_quad_inner(texture, &resolved, q, clip, *opa, source);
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
                let src_rect = texture.resolve_src_rect(*src_rect);
                self.blit_inner(
                    texture, &src_rect, *pos, *size, clip, *opa, *radius, *composite, source,
                );
            }
            DrawCommand::Line {
                p1,
                p2,
                width,
                color,
                opa,
                ..
            } => {
                self.draw_line(*p1, *p2, clip, *width, color, *opa);
            }
            DrawCommand::Arc {
                center,
                radius,
                start_angle,
                end_angle,
                width,
                color,
                opa,
                ..
            } => {
                self.draw_arc(
                    *center,
                    *radius,
                    *start_angle,
                    *end_angle,
                    clip,
                    *width,
                    color,
                    *opa,
                );
            }
            DrawCommand::FillPath {
                path,
                paint,
                opa,
                fill_rule,
                ..
            } => {
                self.fill_path(path, clip, paint, *opa, *fill_rule);
            }
            DrawCommand::StrokePath {
                path,
                width,
                paint,
                opa,
                line_cap,
                line_join,
                miter_limit,
                dash,
                ..
            } => {
                self.stroke_path(
                    path,
                    clip,
                    *width,
                    paint,
                    *opa,
                    *line_cap,
                    *line_join,
                    *miter_limit,
                    dash,
                );
            }
            DrawCommand::GlyphRun {
                pos,
                glyphs,
                font,
                transform,
                color,
                style,
                opa,
            } => {
                let eff_opa = style.effective_opa(*opa);
                if style.is_italic() {
                    let baseline_y =
                        (pos.y + font.metrics(font.size.max(1)).ascender).to_f32() as f64;
                    let shear = [1.0, 0.0, -0.2, 1.0, 0.2 * baseline_y, 0.0];
                    self.ctx().save();
                    let transformed = self
                        .ctx()
                        .transform(shear[0], shear[1], shear[2], shear[3], shear[4], shear[5]);
                    if transformed.is_ok() {
                        let prev = self.known_transform;
                        self.known_transform = prev.map(|cur| compose_canvas_transform(cur, shear));
                        self.draw_glyph_run_inner(GlyphRunDraw {
                            pos,
                            glyphs,
                            font,
                            transform,
                            clip,
                            color,
                            opacity: eff_opa,
                        });
                        if style.is_bold() {
                            let bold_pos = Point::new(pos.x + Fixed::ONE, pos.y);
                            self.draw_glyph_run_inner(GlyphRunDraw {
                                pos: &bold_pos,
                                glyphs,
                                font,
                                transform,
                                clip,
                                color,
                                opacity: eff_opa,
                            });
                        }
                        self.known_transform = prev;
                    }
                    self.ctx().restore();
                } else {
                    self.draw_glyph_run_inner(GlyphRunDraw {
                        pos,
                        glyphs,
                        font,
                        transform,
                        clip,
                        color,
                        opacity: eff_opa,
                    });
                    if style.is_bold() {
                        let bold_pos = Point::new(pos.x + Fixed::ONE, pos.y);
                        self.draw_glyph_run_inner(GlyphRunDraw {
                            pos: &bold_pos,
                            glyphs,
                            font,
                            transform,
                            clip,
                            color,
                            opacity: eff_opa,
                        });
                    }
                }
                if !style.is_plain() {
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
                            } => self.fill_rect(&rect, clip, &color, Fixed::ZERO, opa),
                            crate::render::text_style::GlyphDecoration::Line {
                                p1,
                                p2,
                                width,
                                color,
                                opa,
                            } => self.draw_line(p1, p2, clip, width, &color, opa),
                        },
                    );
                }
            }
            DrawCommand::PosedGlyphRun {
                pos,
                glyphs,
                font,
                transform,
                color,
                style,
                opa,
            } => {
                self.draw_posed_glyph_run_inner(PosedGlyphRunDraw {
                    pos,
                    glyphs: glyphs.glyphs(),
                    frames: glyphs.frames(),
                    font,
                    transform,
                    clip,
                    color,
                    opacity: style.effective_opa(*opa),
                });
            }
            DrawCommand::PushClip { .. } | DrawCommand::PopClip | DrawCommand::ApplyBlur { .. } => {
            }
        }

        self.ctx().restore();
        self.known_transform = previous_transform;
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        Canvas::flush(self)
    }
}

impl<S: AsRef<[u8]> + AsMut<[u8]>> WebCanvasRenderer<'_, S> {
    #[allow(clippy::too_many_arguments)]
    fn blit_glyph_canvas(
        &self,
        canvas: &web_sys::OffscreenCanvas,
        bounds: crate::render::font::RasterRunBounds,
        pos: &Point,
        clip: &Rect,
        color: &Color,
        opacity: u8,
    ) -> bool {
        self.push_rect_clip(clip);
        self.ctx()
            .set_global_alpha((color.a as f64 * opacity as f64) / (255.0 * 255.0));
        let result = self
            .ctx()
            .draw_image_with_offscreen_canvas_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
                canvas,
                0.0,
                0.0,
                f64::from(bounds.width),
                f64::from(bounds.height),
                (pos.x + bounds.offset.x).to_f32() as f64,
                (pos.y + bounds.offset.y).to_f32() as f64,
                bounds.size.x.to_f32() as f64,
                bounds.size.y.to_f32() as f64,
            );
        self.pop_rect_clip();
        result.is_ok()
    }

    fn draw_posed_glyph_run_inner(&mut self, draw: PosedGlyphRunDraw<'_>) {
        let line_origin = draw.font.line_origin_for_baseline(Point::ZERO);
        for (positioned, frame) in draw.glyphs.iter().zip(draw.frames) {
            let tangent_x = crate::types::fixed::from_textflow(frame.unit_tangent.x);
            let tangent_y = crate::types::fixed::from_textflow(frame.unit_tangent.y);
            let origin_x = draw.pos.x + crate::types::fixed::from_textflow(frame.local_origin.x);
            let origin_y = draw.pos.y + crate::types::fixed::from_textflow(frame.local_origin.y);
            let pose = [
                tangent_x.to_f32() as f64,
                tangent_y.to_f32() as f64,
                -tangent_y.to_f32() as f64,
                tangent_x.to_f32() as f64,
                origin_x.to_f32() as f64,
                origin_y.to_f32() as f64,
            ];
            self.ctx().save();
            let transformed = self
                .ctx()
                .transform(pose[0], pose[1], pose[2], pose[3], pose[4], pose[5]);
            if transformed.is_ok() {
                let previous_transform = self.known_transform;
                self.known_transform =
                    previous_transform.map(|transform| compose_canvas_transform(transform, pose));
                let glyph = [textflow::shaping::PositionedGlyph::new(
                    positioned.glyph_id(),
                    textflow::shaping::FlowPoint { x: 0, y: 0 },
                )];
                self.draw_glyph_run_inner(GlyphRunDraw {
                    pos: &line_origin,
                    glyphs: &glyph,
                    font: draw.font,
                    transform: draw.transform,
                    clip: draw.clip,
                    color: draw.color,
                    opacity: draw.opacity,
                });
                self.known_transform = previous_transform;
            }
            self.ctx().restore();
        }
    }

    fn draw_glyph_run_inner(&mut self, draw: GlyphRunDraw<'_>) {
        let GlyphRunDraw {
            pos,
            glyphs,
            font,
            transform,
            clip,
            color,
            opacity,
        } = draw;
        let scale = self.viewport.scale() * transform.raster_scale();
        let output_ppem = crate::render::font::output_ppem(font.size, scale);
        let Some(bounds) = font.raster_run_bounds(glyphs, output_ppem, scale) else {
            return;
        };
        let pw = bounds.width;
        let ph = bounds.height;
        let Some(raster_bytes) = usize::from(pw)
            .checked_mul(usize::from(ph))
            .and_then(|pixels| pixels.checked_mul(4))
        else {
            self.failure.get_or_insert(RenderError::BackendFailure);
            return;
        };
        if self.current_text_run.is_some() {
            self.factory.bounded_text_runs = self.factory.bounded_text_runs.saturating_add(1);
        }
        let key = font.raster_run_key(glyphs, color, scale);
        let use_scratch = if self.current_text_run.is_some() {
            match self.factory.bounded_glyph_scratch.as_ref() {
                None => {
                    self.factory.bounded_scratch_unprepared_fallbacks = self
                        .factory
                        .bounded_scratch_unprepared_fallbacks
                        .saturating_add(1);
                    false
                }
                Some(scratch) if !scratch.fits(pw, ph) => {
                    self.factory.bounded_scratch_size_fallbacks = self
                        .factory
                        .bounded_scratch_size_fallbacks
                        .saturating_add(1);
                    false
                }
                Some(_) => true,
            }
        } else {
            false
        };
        if use_scratch {
            let scratch = self.factory.bounded_glyph_scratch.as_mut().unwrap();
            match scratch.rasterize_and_upload(
                BoundedGlyphRunKey {
                    identity: self.current_text_run.expect("bounded run identity"),
                    raster: key,
                },
                bounds,
                scale,
                glyphs,
                font,
                color,
            ) {
                Ok((slot, hit)) => {
                    if hit {
                        self.factory.bounded_scratch_hits =
                            self.factory.bounded_scratch_hits.saturating_add(1);
                    } else {
                        let uploaded_bytes = scratch.upload_bytes() as u64;
                        self.factory.bounded_scratch_upload_bytes = self
                            .factory
                            .bounded_scratch_upload_bytes
                            .saturating_add(uploaded_bytes);
                    }
                    let canvas = self
                        .factory
                        .bounded_glyph_scratch
                        .as_ref()
                        .unwrap()
                        .canvas(slot);
                    if self.blit_glyph_canvas(canvas, bounds, pos, clip, color, opacity) {
                        self.factory.bounded_scratch_draws =
                            self.factory.bounded_scratch_draws.saturating_add(1);
                    } else {
                        self.failure.get_or_insert(RenderError::BackendFailure);
                    }
                    return;
                }
                Err(RenderError::BackendFailure) => {
                    self.factory.bounded_scratch_upload_fallbacks = self
                        .factory
                        .bounded_scratch_upload_fallbacks
                        .saturating_add(1);
                }
                Err(_) => {
                    self.factory.bounded_scratch_other_fallbacks = self
                        .factory
                        .bounded_scratch_other_fallbacks
                        .saturating_add(1);
                }
            }
        }

        let entry = self.factory.glyph_pool.entry(key);
        let new_upload = matches!(&entry, crate::core::cache::Entry::Vacant(_));
        let handle = match entry.or_try_insert_with::<_, RenderError>(|| {
            let mut buf = Vec::new();
            buf.try_reserve_exact(raster_bytes)
                .map_err(|_| RenderError::ResourceLimit(RenderResource::Texture))?;
            buf.resize(raster_bytes, 0);
            {
                let mut texture = Texture::new(&mut buf, pw, ph, ColorFormat::RGBA8888)?;
                texture.alpha_mode = AlphaMode::Blend;
                let mut sw = SwRenderer::new(texture);
                sw.viewport = Viewport::new(pw, ph, scale);
                let origin = Point {
                    x: -bounds.offset.x,
                    y: -bounds.offset.y,
                };
                let full = Rect {
                    x: Fixed::ZERO,
                    y: Fixed::ZERO,
                    w: bounds.size.x,
                    h: bounds.size.y,
                };
                let raster_color = Color { a: 255, ..*color };
                sw.draw_glyph_run(&origin, glyphs, font, &full, &raster_color, 255);
            }
            let texture = Texture::new(&mut buf, pw, ph, ColorFormat::RGBA8888)?;
            texture_pool::upload(&texture)
        }) {
            Ok(handle) => handle,
            Err(error) => {
                self.failure.get_or_insert(error);
                return;
            }
        };
        if new_upload && self.current_text_run.is_some() {
            self.factory.bounded_text_uploads = self.factory.bounded_text_uploads.saturating_add(1);
            self.factory.bounded_text_upload_bytes = self
                .factory
                .bounded_text_upload_bytes
                .saturating_add(raster_bytes as u64);
        }
        if !self.blit_glyph_canvas(&handle.get().canvas, bounds, pos, clip, color, opacity) {
            self.failure.get_or_insert(RenderError::BackendFailure);
        }
    }
}

impl<S: AsRef<[u8]> + AsMut<[u8]>> Canvas for WebCanvasRenderer<'_, S> {
    fn fill_rect(&mut self, area: &Rect, clip: &Rect, color: &Color, radius: Fixed, opa: u8) {
        self.push_rect_clip(clip);
        self.set_fill(color, opa);
        let x = area.x.to_f32() as f64;
        let y = area.y.to_f32() as f64;
        let w = area.w.to_f32() as f64;
        let h = area.h.to_f32() as f64;
        let r = radius.to_f32().max(0.0) as f64;
        let ctx = self.ctx();
        if r <= 0.0 {
            ctx.fill_rect(x, y, w, h);
        } else {
            ctx.begin_path();
            // `round_rect` is Safari 16 / Firefox 113 / Chromium new —
            // older engines return `Err`; fall back to a square corner.
            if ctx
                .round_rect_with_f64(x, y, w, h, r.min(w * 0.5).min(h * 0.5))
                .is_err()
            {
                ctx.rect(x, y, w, h);
            }
            ctx.fill();
        }
        self.pop_rect_clip();
    }

    fn fill_path(
        &mut self,
        path: &Path,
        clip: &Rect,
        paint: &Paint,
        opa: u8,
        fill_rule: crate::render::raster::FillRule,
    ) {
        self.push_rect_clip(clip);
        self.build_path(path);
        if !matches!(paint, Paint::Color(_)) {
            let Some(bbox) = path.bbox() else {
                self.pop_rect_clip();
                return;
            };
            self.ctx().save();
            self.set_fill_paint_transform(paint, bbox);
        }
        self.set_paint_style(paint, opa);
        match fill_rule {
            crate::render::raster::FillRule::EvenOdd => self
                .ctx()
                .fill_with_canvas_winding_rule(CanvasWindingRule::Evenodd),
            crate::render::raster::FillRule::NonZero => self.ctx().fill(),
        }
        if !matches!(paint, Paint::Color(_)) {
            self.ctx().restore();
        }
        self.pop_rect_clip();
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
        self.push_rect_clip(clip);
        let bbox = path.bbox();
        self.set_stroke_style(paint, width, opa, cap, join, miter_limit, bbox);
        if !dash.is_empty() && dash.iter().all(|length| *length > Fixed::ZERO) {
            let pattern = js_sys::Array::new();
            for length in dash {
                pattern.push(&wasm_bindgen::JsValue::from_f64(length.to_f32() as f64));
            }
            self.ctx().set_line_dash(&pattern).expect("valid line dash");
        }
        self.build_path(path);
        self.ctx().stroke();
        self.pop_rect_clip();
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
        self.blit_inner(
            src, src_rect, dst, dst_size, clip, opa, radius, composite, None,
        );
    }

    fn clear(&mut self, area: &PhysicalRect, color: &Color) {
        if self.failure.is_some() {
            return;
        }
        let (width, height) = self.viewport.physical_size();
        let Some(area) = area.intersection(PhysicalRect::from_size(width, height)) else {
            return;
        };
        if self.clip_depth != 0 {
            self.failure.get_or_insert(RenderError::InvalidScope);
            return;
        }
        let ctx = self.ctx();
        ctx.save();
        let result = (|| {
            ctx.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)?;
            ctx.set_global_composite_operation("source-over")?;
            let (x, y, w, h) = (
                f64::from(area.x()),
                f64::from(area.y()),
                f64::from(area.width()),
                f64::from(area.height()),
            );
            ctx.clear_rect(x, y, w, h);
            if color.a != 0 {
                ctx.set_global_alpha(f64::from(color.a) / 255.0);
                ctx.set_fill_style_str(&css_color(color));
                ctx.fill_rect(x, y, w, h);
            }
            Ok::<(), wasm_bindgen::JsValue>(())
        })();
        ctx.restore();
        if result.is_err() {
            self.failure.get_or_insert(RenderError::BackendFailure);
        }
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
        self.draw_glyph_run_inner(GlyphRunDraw {
            pos,
            glyphs,
            font,
            transform: &Transform::IDENTITY,
            clip,
            color,
            opacity: opa,
        });
    }

    fn draw_posed_glyph_run(
        &mut self,
        pos: &Point,
        glyphs: PosedGlyphs<'_>,
        font: &crate::render::font::Font,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        self.draw_posed_glyph_run_inner(PosedGlyphRunDraw {
            pos,
            glyphs: glyphs.glyphs(),
            frames: glyphs.frames(),
            font,
            transform: &Transform::IDENTITY,
            clip,
            color,
            opacity: opa,
        });
    }

    fn push_clip(
        &mut self,
        path: &Path,
        _transform: &Transform,
        fill_rule: crate::render::raster::FillRule,
    ) {
        self.begin_path_clip();
        self.build_path(path);
        match fill_rule {
            crate::render::raster::FillRule::EvenOdd => self
                .ctx()
                .clip_with_canvas_winding_rule(CanvasWindingRule::Evenodd),
            crate::render::raster::FillRule::NonZero => self.ctx().clip(),
        }
    }

    fn pop_clip(&mut self) {
        let _ = self.end_path_clip();
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        Ok(())
    }
}

fn css_color(c: &Color) -> String {
    format!("rgb({}, {}, {})", c.r, c.g, c.b)
}

fn css_color_with_opa(c: impl Into<Color>, opa: u8) -> String {
    let color = c.into().scale_alpha(opa);
    format!(
        "rgba({}, {}, {}, {:.6})",
        color.r,
        color.g,
        color.b,
        color.a as f64 / 255.0
    )
}

fn add_gradient_stops(
    gradient: &CanvasGradient,
    stops: &[crate::render::paint::GradientStop],
    opa: u8,
) {
    for stop in stops {
        let _ = gradient.add_color_stop(
            stop.offset.to_f32().clamp(0.0, 1.0),
            &css_color_with_opa(stop.color, opa),
        );
    }
}

fn line_cap_str(cap: LineCap) -> &'static str {
    match cap {
        LineCap::Butt => "butt",
        LineCap::Round => "round",
        LineCap::Square => "square",
    }
}

fn line_join_str(join: LineJoin) -> &'static str {
    match join {
        LineJoin::Miter => "miter",
        LineJoin::Round => "round",
        LineJoin::Bevel => "bevel",
    }
}

fn quad_is_parallelogram(q: &[Point; 4]) -> bool {
    let x = |index: usize| q[index].x.to_f32() as f64;
    let y = |index: usize| q[index].y.to_f32() as f64;
    x(0) + x(2) == x(1) + x(3) && y(0) + y(2) == y(1) + y(3)
}

/// Returns the affine transform mapping `area` to `q` when its opposite
/// edges agree within the rounding tolerance.
fn quad_to_affine(q: &[Point; 4], area: &Rect) -> Option<(f64, f64, f64, f64, f64, f64)> {
    let q0x = q[0].x.to_f32() as f64;
    let q0y = q[0].y.to_f32() as f64;
    let q1x = q[1].x.to_f32() as f64;
    let q1y = q[1].y.to_f32() as f64;
    let q2x = q[2].x.to_f32() as f64;
    let q2y = q[2].y.to_f32() as f64;
    let q3x = q[3].x.to_f32() as f64;
    let q3y = q[3].y.to_f32() as f64;

    let top_dx = q1x - q0x;
    let top_dy = q1y - q0y;
    let bot_dx = q2x - q3x;
    let bot_dy = q2y - q3y;

    // 0.5 px tolerance — `apply_rect` rounds to integer points before
    // emitting, so a true affine quad rounds to within one pixel.
    const EPS: f64 = 0.5;
    if (top_dx - bot_dx).abs() > EPS || (top_dy - bot_dy).abs() > EPS {
        return None;
    }

    let w = area.w.to_f32() as f64;
    let h = area.h.to_f32() as f64;
    if w.abs() < 1e-6 || h.abs() < 1e-6 {
        return None;
    }

    let ax = area.x.to_f32() as f64;
    let ay = area.y.to_f32() as f64;
    let a = (q1x - q0x) / w;
    let b = (q1y - q0y) / w;
    let c = (q3x - q0x) / h;
    let d = (q3y - q0y) / h;
    let e = q0x - a * ax - c * ay;
    let f = q0y - b * ax - d * ay;
    Some((a, b, c, d, e, f))
}

#[allow(clippy::too_many_arguments)]
fn draw_textured_triangle(
    ctx: &CanvasRenderingContext2d,
    src_canvas: &web_sys::OffscreenCanvas,
    src_w: f64,
    src_h: f64,
    s0: (f64, f64),
    s1: (f64, f64),
    s2: (f64, f64),
    d0: (f64, f64),
    d1: (f64, f64),
    d2: (f64, f64),
) -> bool {
    let det = (s1.0 - s0.0) * (s2.1 - s0.1) - (s2.0 - s0.0) * (s1.1 - s0.1);
    if det.abs() < 1e-6 {
        return true;
    }
    let inv = 1.0 / det;
    let a = ((d1.0 - d0.0) * (s2.1 - s0.1) - (d2.0 - d0.0) * (s1.1 - s0.1)) * inv;
    let c = ((d2.0 - d0.0) * (s1.0 - s0.0) - (d1.0 - d0.0) * (s2.0 - s0.0)) * inv;
    let e = d0.0 - a * s0.0 - c * s0.1;
    let b = ((d1.1 - d0.1) * (s2.1 - s0.1) - (d2.1 - d0.1) * (s1.1 - s0.1)) * inv;
    let d = ((d2.1 - d0.1) * (s1.0 - s0.0) - (d1.1 - d0.1) * (s2.0 - s0.0)) * inv;
    let f = d0.1 - b * s0.0 - d * s0.1;

    ctx.save();
    // Post-multiply onto the caller's `dpr × widget_tf` (don't replace).
    if ctx.transform(a, b, c, d, e, f).is_err() {
        ctx.restore();
        return false;
    }
    ctx.begin_path();
    ctx.move_to(s0.0, s0.1);
    ctx.line_to(s1.0, s1.1);
    ctx.line_to(s2.0, s2.1);
    ctx.close_path();
    ctx.clip();
    let drawn = ctx
        .draw_image_with_offscreen_canvas_and_dw_and_dh(src_canvas, 0.0, 0.0, src_w, src_h)
        .is_ok();
    ctx.restore();
    drawn
}
