//! wgpu-backed Renderer + Canvas.

mod arena;
mod pipeline;
#[cfg(not(target_arch = "wasm32"))]
mod readback;
#[cfg(not(target_arch = "wasm32"))]
mod target;
mod texture_pool;

use wgpu::util::DeviceExt;

use crate::render::PlaneRequirements;
use crate::render::PosedGlyphs;
use crate::render::canvas::{Canvas, Paint};
use crate::render::command::{CompositeMode, DrawCommand};
use crate::render::factory::{
    ActiveFlush, FramePaintContext, FullFrameFactory, PresentError, PresentTimings,
    RendererFactory, present_full_frame, snapshot_full_frame,
};
use crate::render::font::Font;
use crate::render::font::scalar::ScalarSurfaceKey;
use crate::render::path::{Path, PathCmd};
use crate::render::projective_fallback::{ProjectiveFallback, ProjectiveFallbackPlan};
use crate::render::raster::{FillRule, StrokeScratch, StrokeSpec};
use crate::render::renderer::{
    DrawRequest, FallbackRegion, RenderError, RenderFeature, RenderRoute, Renderer,
};
use crate::render::texture::Texture;
use crate::surface::wgpu_surface::WgpuTarget;
use crate::types::{Color, Fixed, PhysicalRect, Point, Rect, Transform, Transform3D, Viewport};

use self::arena::{
    ByteBufferArena, GLYPHS_PER_BATCH, GlyphBufferArena, RectBufferArena, UniformArena,
};
#[cfg(test)]
use self::arena::{GLYPH_BUFFER_CAPACITY, UNIFORM_ALIGN, UNIFORM_ARENA_SIZE, uniform_arena_full};
use self::pipeline::{
    BlitQuadVertex, BlitUniform, GlyphInstance, GlyphUniform, PATH_GRADIENT_STOP_CAPACITY,
    PathPaintUniform, PipelineCache, PipelineKey, QuadSdfUniform, QuadSdfVertex, RectInstance,
    ShaderKind, ViewportUniform,
};
use self::texture_pool::{
    BlitSource, CachedScalarSurface, ScalarSurfacePool, TexturePool, new_pool,
    new_scalar_surface_pool,
};
use crate::render::backends::tessellation::{FillTessellator, StrokeTessellator};

#[cfg(test)]
const TEST_SAMPLES: u32 = 4;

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

fn gradient_stops(paint: &Paint) -> Option<&[crate::render::paint::GradientStop]> {
    match paint {
        Paint::Color(_) => None,
        Paint::LinearGradient(gradient) => Some(&gradient.stops),
        Paint::RadialGradient(gradient) => Some(&gradient.stops),
    }
}

fn gradient_spread_code(spread: crate::render::paint::SpreadMode) -> u32 {
    match spread {
        crate::render::paint::SpreadMode::Pad => 0,
        crate::render::paint::SpreadMode::Repeat => 1,
        crate::render::paint::SpreadMode::Reflect => 2,
    }
}

#[derive(Clone, Copy)]
struct GradientAffine {
    m00: f32,
    m01: f32,
    tx: f32,
    m10: f32,
    m11: f32,
    ty: f32,
}

impl GradientAffine {
    fn from_draw(transform: Transform) -> Self {
        Self {
            m00: transform.m00.to_f32(),
            m01: transform.m01.to_f32(),
            tx: transform.tx.to_f32(),
            m10: transform.m10.to_f32(),
            m11: transform.m11.to_f32(),
            ty: transform.ty.to_f32(),
        }
    }

    fn compose(self, other: Self) -> Self {
        Self {
            m00: self.m00 * other.m00 + self.m01 * other.m10,
            m01: self.m00 * other.m01 + self.m01 * other.m11,
            tx: self.m00 * other.tx + self.m01 * other.ty + self.tx,
            m10: self.m10 * other.m00 + self.m11 * other.m10,
            m11: self.m10 * other.m01 + self.m11 * other.m11,
            ty: self.m10 * other.tx + self.m11 * other.ty + self.ty,
        }
    }

    fn inverse(self) -> Option<Self> {
        let determinant = self.m00 * self.m11 - self.m01 * self.m10;
        if determinant == 0.0 || !determinant.is_finite() {
            return None;
        }
        let inverse = determinant.recip();
        Some(Self {
            m00: self.m11 * inverse,
            m01: -self.m01 * inverse,
            tx: (self.m01 * self.ty - self.m11 * self.tx) * inverse,
            m10: -self.m10 * inverse,
            m11: self.m00 * inverse,
            ty: (self.m10 * self.tx - self.m00 * self.ty) * inverse,
        })
    }
}

fn gradient_inverse(
    draw: Transform,
    bbox: Rect,
    units: crate::render::paint::GradientUnits,
    paint: Transform,
) -> Result<GradientAffine, RenderError> {
    let units = match units {
        crate::render::paint::GradientUnits::UserSpaceOnUse => {
            GradientAffine::from_draw(Transform::IDENTITY)
        }
        crate::render::paint::GradientUnits::ObjectBoundingBox => {
            if bbox.w <= Fixed::ZERO || bbox.h <= Fixed::ZERO {
                return Err(RenderError::InvalidGeometry);
            }
            GradientAffine {
                m00: bbox.w.to_f32(),
                m01: 0.0,
                tx: bbox.x.to_f32(),
                m10: 0.0,
                m11: bbox.h.to_f32(),
                ty: bbox.y.to_f32(),
            }
        }
    };
    GradientAffine::from_draw(draw)
        .compose(units)
        .compose(GradientAffine::from_draw(paint))
        .inverse()
        .ok_or(RenderError::InvalidGeometry)
}

fn solid_path_paint_uniform(color: Color, opacity: u8) -> PathPaintUniform {
    PathPaintUniform {
        color: [
            color.r as f32 / 255.0,
            color.g as f32 / 255.0,
            color.b as f32 / 255.0,
            color.a as f32 / 255.0 * opacity as f32 / 255.0,
        ],
        ..PathPaintUniform::default()
    }
}

fn path_paint_uniform(
    path: &Path,
    draw: Transform,
    paint: &Paint,
    opacity: u8,
) -> Result<PathPaintUniform, RenderError> {
    let mut uniform = PathPaintUniform::default();
    match paint {
        Paint::Color(color) => {
            return Ok(solid_path_paint_uniform(*color, opacity));
        }
        Paint::LinearGradient(gradient) => {
            let start = gradient.start;
            let end = gradient.end;
            if start == end {
                return Err(RenderError::InvalidGeometry);
            }
            let bbox = path.bbox().ok_or(RenderError::InvalidGeometry)?;
            let inverse = gradient_inverse(draw, bbox, gradient.units, gradient.transform)?;
            uniform.kind_spread_count[0] = 1;
            uniform.kind_spread_count[1] = gradient_spread_code(gradient.spread);
            uniform.inverse_row_0 = [inverse.m00, inverse.m01, inverse.tx, 0.0];
            uniform.inverse_row_1 = [inverse.m10, inverse.m11, inverse.ty, 0.0];
            uniform.geometry_0 = [
                start.x.to_f32(),
                start.y.to_f32(),
                end.x.to_f32(),
                end.y.to_f32(),
            ];
        }
        Paint::RadialGradient(gradient) => {
            let center = gradient.center;
            let focal = gradient.focal;
            let radius = gradient.radius;
            let focal_radius = gradient.focal_radius;
            if radius < Fixed::ZERO
                || focal_radius < Fixed::ZERO
                || (center == focal && radius == focal_radius)
            {
                return Err(RenderError::InvalidGeometry);
            }
            let bbox = path.bbox().ok_or(RenderError::InvalidGeometry)?;
            let inverse = gradient_inverse(draw, bbox, gradient.units, gradient.transform)?;
            uniform.kind_spread_count[0] = 2;
            uniform.kind_spread_count[1] = gradient_spread_code(gradient.spread);
            uniform.inverse_row_0 = [inverse.m00, inverse.m01, inverse.tx, 0.0];
            uniform.inverse_row_1 = [inverse.m10, inverse.m11, inverse.ty, 0.0];
            uniform.geometry_0 = [
                center.x.to_f32(),
                center.y.to_f32(),
                radius.to_f32(),
                focal_radius.to_f32(),
            ];
            uniform.geometry_1 = [focal.x.to_f32(), focal.y.to_f32(), 0.0, 0.0];
        }
    }

    let stops = gradient_stops(paint).expect("gradient paint has stops");
    if !crate::render::paint::GradientStop::sequence_is_valid(stops) {
        return Err(RenderError::InvalidGeometry);
    }
    if stops.len() > PATH_GRADIENT_STOP_CAPACITY {
        return Err(RenderError::Unsupported(RenderFeature::GradientPaint));
    }
    uniform.kind_spread_count[2] = stops.len() as u32;
    for (index, stop) in stops.iter().enumerate() {
        let offset = stop.offset.to_f32();
        if index < 4 {
            uniform.stop_offsets_0[index] = offset;
        } else {
            uniform.stop_offsets_1[index - 4] = offset;
        }
        let color = stop.color;
        uniform.stop_colors[index] = [
            color.r as f32 / 255.0,
            color.g as f32 / 255.0,
            color.b as f32 / 255.0,
            color.a as f32 / 255.0 * opacity as f32 / 255.0,
        ];
    }
    Ok(uniform)
}

fn quad_projection_valid(width: Fixed, height: Fixed, quad: &[Point; 4]) -> bool {
    if width <= Fixed::ZERO || height <= Fixed::ZERO {
        return false;
    }
    let Some(forward) = Transform3D::from_quad(Rect::new(0, 0, width, height), quad) else {
        return false;
    };
    let width = width.to_f32();
    let height = height.to_f32();
    [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)]
        .into_iter()
        .all(|(x, y)| {
            let w = forward.m20.to_f32() * x + forward.m21.to_f32() * y + forward.m22.to_f32();
            w.is_finite() && w > 0.0
        })
}

fn glyph_uniform(color: Color, opacity: u8, spread: u16, transform: Transform3D) -> GlyphUniform {
    GlyphUniform {
        color: [
            color.r as f32 / 255.0,
            color.g as f32 / 255.0,
            color.b as f32 / 255.0,
            color.a as f32 / 255.0 * opacity as f32 / 255.0,
        ],
        spread_pad: [f32::from(spread), 0.0, 0.0, 0.0],
        projective_row_0: [
            transform.m00.to_f32(),
            transform.m01.to_f32(),
            transform.m02.to_f32(),
            0.0,
        ],
        projective_row_1: [
            transform.m10.to_f32(),
            transform.m11.to_f32(),
            transform.m12.to_f32(),
            0.0,
        ],
        projective_row_2: [
            transform.m20.to_f32(),
            transform.m21.to_f32(),
            transform.m22.to_f32(),
            0.0,
        ],
    }
}

pub struct WgpuRendererFactory {
    device: Option<wgpu::Device>,
    #[cfg(not(target_arch = "wasm32"))]
    readback: core::cell::RefCell<readback::Readback>,
    target_edit_budget_bytes: Option<usize>,
    #[cfg(not(target_arch = "wasm32"))]
    target_edit_bytes: alloc::vec::Vec<u8>,
    cache: Option<PipelineCache>,
    tessellator: FillTessellator,
    stroke_tessellator: StrokeTessellator,
    stroke_scratch: StrokeScratch,
    texture_pool: TexturePool,
    texture_cache_budget: usize,
    scalar_surface_pool: ScalarSurfacePool,
    scalar_samples: alloc::vec::Vec<u8>,
    glyph_instances: alloc::vec::Vec<GlyphInstance>,
    /// Persistent device-scoped frame workspace (GPU upload arenas,
    /// viewport/uniform buffers, shared bind groups, and reusable staging
    /// vectors). Cleared on device switch or `trim_memory()`.
    frame: Option<Frame>,
    /// Samplers are immutable; one instance covers every frame.
    linear_sampler: Option<wgpu::Sampler>,
    nearest_sampler: Option<wgpu::Sampler>,
}

impl WgpuRendererFactory {
    pub fn new() -> Self {
        Self {
            device: None,
            #[cfg(not(target_arch = "wasm32"))]
            readback: Default::default(),
            target_edit_budget_bytes: None,
            #[cfg(not(target_arch = "wasm32"))]
            target_edit_bytes: alloc::vec::Vec::new(),
            cache: None,
            tessellator: FillTessellator::new(),
            stroke_tessellator: StrokeTessellator::new(),
            stroke_scratch: StrokeScratch::new(),
            texture_pool: new_pool(texture_pool::TEXTURE_BUDGET),
            texture_cache_budget: texture_pool::TEXTURE_BUDGET,
            scalar_surface_pool: new_scalar_surface_pool(),
            scalar_samples: alloc::vec::Vec::new(),
            glyph_instances: alloc::vec::Vec::new(),
            frame: None,
            linear_sampler: None,
            nearest_sampler: None,
        }
    }

    /// Limit checked target edits to this many physical RGBA bytes.
    pub fn target_edit_budget(mut self, bytes: usize) -> Self {
        self.target_edit_budget_bytes = Some(bytes);
        #[cfg(not(target_arch = "wasm32"))]
        if self.target_edit_bytes.capacity() > bytes {
            self.target_edit_bytes = alloc::vec::Vec::new();
        }
        self
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn check_target_edit(&self, required: usize) -> Result<usize, RenderError> {
        let capacity = self
            .target_edit_budget_bytes
            .ok_or(RenderError::MissingWorkspace)?;
        if required > capacity {
            return Err(RenderError::InsufficientWorkspace {
                required_bytes: required,
                capacity_bytes: capacity,
            });
        }
        Ok(capacity)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn reserve_target_edit(&mut self, required: usize) -> Result<(), RenderError> {
        let capacity = self.check_target_edit(required)?;
        if required > self.target_edit_bytes.len() {
            self.target_edit_bytes
                .try_reserve_exact(required - self.target_edit_bytes.len())
                .map_err(|_| RenderError::ResourceLimit(crate::render::RenderResource::Target))?;
            if self.target_edit_bytes.capacity() > capacity {
                self.target_edit_bytes = alloc::vec::Vec::new();
                return Err(RenderError::ResourceLimit(
                    crate::render::RenderResource::Target,
                ));
            }
            self.target_edit_bytes.resize(required, 0);
        }
        Ok(())
    }

    /// Limits retained RGBA image uploads in bytes. Zero disables retention.
    /// Defaults to 16 MiB; glyph surfaces have a separate budget.
    pub fn texture_cache_budget(mut self, bytes: usize) -> Self {
        self.texture_pool = new_pool(bytes);
        self.texture_cache_budget = bytes;
        self
    }
}

impl Default for WgpuRendererFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl<B: WgpuTarget> FullFrameFactory<B> for WgpuRendererFactory {
    type Renderer<'a>
        = WgpuRenderer<'a, B>
    where
        Self: 'a,
        B: 'a;

    fn make<'a>(&'a mut self, backend: &'a mut B, transform: &Viewport) -> WgpuRenderer<'a, B> {
        if let Some(error) = backend
            .device_context()
            .and_then(|state| state.check().err())
        {
            return WgpuRenderer {
                factory: self,
                surface: backend,
                viewport: *transform,
                failure: Some(error),
                physical_clip: None,
            };
        }
        let device = &backend
            .device_context()
            .expect("WgpuSurface must be initialised before make()")
            .device;
        if self.device.as_ref() != Some(device) {
            <Self as RendererFactory<B>>::trim_memory(self);
            self.device = Some(device.clone());
        }
        if let Some(frame) = self.frame.as_mut() {
            frame.target = None;
            frame.clear_pending_pass();
        }
        if self.cache.is_none() || self.linear_sampler.is_none() || self.nearest_sampler.is_none() {
            let state = backend
                .device_context()
                .expect("WgpuSurface must be initialised before make()");
            if self.cache.is_none() {
                self.cache = Some(PipelineCache::new(&state.device));
            }
            if self.linear_sampler.is_none() {
                self.linear_sampler = Some(state.device.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("mirui-linear-sampler"),
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    ..Default::default()
                }));
            }
            if self.nearest_sampler.is_none() {
                self.nearest_sampler =
                    Some(state.device.create_sampler(&wgpu::SamplerDescriptor {
                        label: Some("mirui-nearest-sampler"),
                        mag_filter: wgpu::FilterMode::Nearest,
                        min_filter: wgpu::FilterMode::Nearest,
                        ..Default::default()
                    }));
            }
        }
        WgpuRenderer {
            factory: self,
            surface: backend,
            viewport: *transform,
            failure: None,
            physical_clip: None,
        }
    }
}

impl<B: WgpuTarget> RendererFactory<B> for WgpuRendererFactory {
    fn present_frame(
        &mut self,
        flush: ActiveFlush<'_, B>,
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
        flush: ActiveFlush<'_, B>,
        viewport: &Viewport,
        plan: &crate::ui::dirty::DirtyRegions,
        area: PhysicalRect,
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
        readback: impl FnOnce(&mut dyn Renderer, &Viewport) -> Result<R, RenderError>,
    ) -> Result<(PresentTimings, Result<R, RenderError>), PresentError> {
        snapshot_full_frame(self, flush, viewport, plan, area, clock_ns, paint, readback)
    }

    fn trim_memory(&mut self) {
        self.device = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.readback = Default::default();
            self.target_edit_bytes = alloc::vec::Vec::new();
        }
        self.cache = None;
        self.tessellator = FillTessellator::new();
        self.stroke_tessellator = StrokeTessellator::new();
        self.stroke_scratch = StrokeScratch::new();
        self.texture_pool = new_pool(self.texture_cache_budget);
        self.scalar_surface_pool = new_scalar_surface_pool();
        self.scalar_samples = alloc::vec::Vec::new();
        self.glyph_instances = alloc::vec::Vec::new();
        self.frame = None;
        self.linear_sampler = None;
        self.nearest_sampler = None;
    }
}

pub struct WgpuRenderer<'a, B: WgpuTarget> {
    factory: &'a mut WgpuRendererFactory,
    surface: &'a mut B,
    viewport: Viewport,
    failure: Option<RenderError>,
    physical_clip: Option<crate::types::PhysicalRect>,
}

impl<B: WgpuTarget> Drop for WgpuRenderer<'_, B> {
    fn drop(&mut self) {
        // Release the surface drawable's TextureView before Surface::end_flush
        // presents the swapchain, while preserving GPU arenas and staging capacity.
        if let Some(frame) = self.factory.frame.as_mut() {
            frame.target = None;
            frame.clear_pending_pass();
        }
    }
}

struct Frame {
    target: Option<FrameTarget>,
    /// One viewport uniform shared across frames and targets on this device.
    viewport_buf: wgpu::Buffer,
    last_viewport_size: Option<[f32; 2]>,
    /// CPU-staged dynamic uniform arena; uploaded once per flush pass.
    uniforms: UniformArena,
    /// CPU-staged instanced rect/border upload arena.
    rects: RectBufferArena,
    /// CPU-staged instanced glyph upload arena.
    glyphs: GlyphBufferArena,
    /// CPU-staged dynamic vertex/index arenas for paths, SDF quads, and blit quads.
    vertices: ByteBufferArena,
    indices: ByteBufferArena,
    /// Cached device-scoped bind groups referencing `(viewport_buf, uniforms.buffer)`.
    rect_bind_group: Option<wgpu::BindGroup>,
    quad_sdf_bind_group: Option<wgpu::BindGroup>,
    path_bind_group: Option<wgpu::BindGroup>,
    /// Tail-coalescing metadata for consecutive identical-style glyph batches.
    last_glyph_coalesce: Option<GlyphCoalesceKey>,
    /// Encoded into one render pass on `flush_ops`.
    ops: alloc::vec::Vec<DrawOp>,
}

#[derive(Clone)]
struct FrameTarget {
    view: wgpu::TextureView,
    msaa_view: Option<wgpu::TextureView>,
    has_committed_pass: bool,
    native: bool,
}

impl FrameTarget {
    fn texture(&self) -> &wgpu::Texture {
        self.view.texture()
    }

    fn pipeline_key(&self, shader: ShaderKind, composite: CompositeMode) -> PipelineKey {
        PipelineKey {
            shader,
            format: self.texture().format(),
            samples: self
                .msaa_view
                .as_ref()
                .unwrap_or(&self.view)
                .texture()
                .sample_count(),
            composite,
        }
    }

    fn clip_rect(&self, viewport: Viewport, rect: Rect) -> Option<PhysicalRect> {
        viewport.physical_rect_in(rect, self.texture().width(), self.texture().height())
    }

    fn viewport_uniform(&self, viewport: Viewport) -> ViewportUniform {
        let scale = viewport.scale().to_f32();
        ViewportUniform {
            size: [
                self.texture().width() as f32 / scale,
                self.texture().height() as f32 / scale,
            ],
            _pad: [0.0; 2],
        }
    }
}

impl Frame {
    fn target(&self) -> &FrameTarget {
        self.target
            .as_ref()
            .expect("draw requires an active attachment")
    }

    fn clear_pending_pass(&mut self) {
        self.ops.clear();
        self.uniforms.clear();
        self.rects.clear();
        self.glyphs.reset();
        self.vertices.clear();
        self.indices.clear();
        self.last_glyph_coalesce = None;
    }

    fn replace_target(
        &mut self,
        target: Option<FrameTarget>,
        viewport: Viewport,
        queue: &wgpu::Queue,
    ) -> Option<FrameTarget> {
        if let Some(target) = &target {
            let uniform = target.viewport_uniform(viewport);
            if self.last_viewport_size != Some(uniform.size) {
                queue.write_buffer(&self.viewport_buf, 0, bytemuck::bytes_of(&uniform));
                self.last_viewport_size = Some(uniform.size);
            }
        }
        core::mem::replace(&mut self.target, target)
    }

    fn new(device: &wgpu::Device, target: FrameTarget, viewport: Viewport) -> Self {
        let uniform = target.viewport_uniform(viewport);
        Self {
            viewport_buf: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mirui-frame-viewport"),
                contents: bytemuck::bytes_of(&uniform),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            }),
            last_viewport_size: Some(uniform.size),
            target: Some(target),
            uniforms: UniformArena::new(device),
            rects: RectBufferArena::new(),
            glyphs: GlyphBufferArena::new(),
            vertices: ByteBufferArena::new(wgpu::BufferUsages::VERTEX, "mirui-dynamic-vertices"),
            indices: ByteBufferArena::new(wgpu::BufferUsages::INDEX, "mirui-dynamic-indices"),
            rect_bind_group: None,
            quad_sdf_bind_group: None,
            path_bind_group: None,
            last_glyph_coalesce: None,
            ops: alloc::vec::Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VertexBufRef {
    None,
    RectArena,
    GlyphArena,
    DynamicVertexArena,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IndexBufRef {
    None,
    DynamicIndexArena,
}

/// Recorded draw operation referencing persistent arena slices rather than
/// cloning per-draw GPU buffers.
struct DrawOp {
    pipeline_key: PipelineKey,
    pipeline: wgpu::RenderPipeline,
    bind_group: BindGroupRef,
    vertex_buf: VertexBufRef,
    vertex_range: core::ops::Range<u64>,
    index_buf: IndexBufRef,
    index_range: core::ops::Range<u64>,
    index_format: wgpu::IndexFormat,
    /// `draw_indexed(0..count)` when `index_buf != None`, else `draw(0..count)`.
    count: u32,
    instance_count: u32,
    /// Physical-pixel scissor `(x, y, w, h)`; clamped to target extent.
    scissor: [u32; 4],
    dynamic_offset: Option<u32>,
    #[cfg(all(feature = "sync", not(target_arch = "wasm32")))]
    _native_source: Option<crate::core::threading::Shared<target::Storage>>,
}

enum BindGroupRef {
    /// Cached texture/glyph bind group (or ephemeral native-target blit bind group).
    Owned(wgpu::BindGroup),
    /// Frame-shared instanced rect/border bind group (`[viewport_buf]`).
    Rect,
    /// Frame-shared QuadSdf bind group (`[viewport_buf, uniform_arena]`).
    QuadSdf,
    /// Frame-shared Path bind group (`[viewport_buf, uniform_arena]`).
    Path,
}

fn bind_group_eq(a: &BindGroupRef, b: &BindGroupRef) -> bool {
    match (a, b) {
        (BindGroupRef::Rect, BindGroupRef::Rect)
        | (BindGroupRef::QuadSdf, BindGroupRef::QuadSdf)
        | (BindGroupRef::Path, BindGroupRef::Path) => true,
        (BindGroupRef::Owned(x), BindGroupRef::Owned(y)) => x == y,
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GlyphCoalesceKey {
    batch: GlyphBatchKey,
    scissor: [u32; 4],
    color: Color,
    opa: u8,
    projective: Transform3D,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GlyphBatchKey {
    surface: ScalarSurfaceKey,
    shader: ShaderKind,
    spread: u16,
    sampling: GlyphSampling,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GlyphSampling {
    Linear,
    Nearest,
}

const fn glyph_sampling(shader: ShaderKind, bits: u8) -> GlyphSampling {
    if matches!(shader, ShaderKind::GlyphCoverage) && bits == 1 {
        GlyphSampling::Nearest
    } else {
        GlyphSampling::Linear
    }
}

struct GlyphBatch {
    key: GlyphBatchKey,
    handle: crate::core::cache::Handle<CachedScalarSurface>,
}

struct GlyphRunDraw<'a> {
    pos: &'a Point,
    glyphs: &'a [textflow::shaping::PositionedGlyph],
    font: &'a crate::render::font::Font,
    transform: &'a crate::types::Transform,
    clip: &'a Rect,
    color: &'a Color,
    opacity: u8,
    projective: Transform3D,
}

struct PosedGlyphRunDraw<'a> {
    pos: &'a Point,
    glyphs: PosedGlyphs<'a>,
    font: &'a Font,
    transform: &'a Transform,
    clip: &'a Rect,
    color: &'a Color,
    opacity: u8,
    projective: Transform3D,
}

impl<B: WgpuTarget> WgpuRenderer<'_, B> {
    fn draw_projective_validated(
        &mut self,
        cmd: &DrawCommand,
        clip: &Rect,
        projective: &Transform3D,
        source: Option<&crate::render::texture::TextureRegion<'_>>,
    ) -> Result<(), crate::render::ProjectiveDrawError> {
        use crate::render::ProjectiveDrawError;

        let transform = projective.compose(&Transform3D::from_affine(cmd.transform()));
        match cmd {
            DrawCommand::Fill {
                area,
                color,
                radius,
                opa,
                ..
            } => {
                let quad = transform
                    .apply_rect(*area)
                    .ok_or(ProjectiveDrawError::InvalidProjection)?;
                self.fill_quad_inner(area, &quad, *radius, clip, color, *opa);
            }
            DrawCommand::Border {
                area,
                width,
                radius,
                color,
                opa,
                ..
            } => {
                let quad = transform
                    .apply_rect(*area)
                    .ok_or(ProjectiveDrawError::InvalidProjection)?;
                self.stroke_quad_inner(area, &quad, *width, *radius, clip, color, *opa);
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
                let quad = transform
                    .apply_rect(Rect::new(pos.x, pos.y, size.x, size.y))
                    .ok_or(ProjectiveDrawError::InvalidProjection)?;
                let resolved = texture.resolve_src_rect(*src_rect);
                self.blit_quad_inner(
                    texture,
                    &resolved,
                    &quad,
                    BlitMask {
                        size: *size,
                        radius: *radius,
                    },
                    clip,
                    *opa,
                    *composite,
                    source,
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
                self.draw_glyph_run_inner(GlyphRunDraw {
                    pos,
                    glyphs,
                    font,
                    transform,
                    clip,
                    color,
                    opacity: style.effective_opa(*opa),
                    projective: *projective,
                });
                if !style.is_plain() {
                    let logical = projective.compose(&Transform3D::from_affine(*transform));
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
                                let cmd = DrawCommand::Fill {
                                    area: rect,
                                    transform: *transform,
                                    quad: None,
                                    color,
                                    radius: Fixed::ZERO,
                                    opa,
                                };
                                let _ =
                                    self.draw_projective_validated(&cmd, clip, projective, None);
                            }
                            crate::render::text_style::GlyphDecoration::Line {
                                p1,
                                p2,
                                width,
                                color,
                                opa,
                            } => {
                                if width <= Fixed::ZERO || opa == 0 {
                                    return;
                                }
                                let dx = (p2.x - p1.x).to_f32();
                                let dy = (p2.y - p1.y).to_f32();
                                let len_f = (dx * dx + dy * dy).sqrt();
                                if len_f <= 1e-4 {
                                    return;
                                }
                                let half_w = width.to_f32() * 0.5;
                                let nx = Fixed::from_f32(-dy / len_f * half_w);
                                let ny = Fixed::from_f32(dx / len_f * half_w);
                                let corners = [
                                    Point::new(p1.x + nx, p1.y + ny),
                                    Point::new(p2.x + nx, p2.y + ny),
                                    Point::new(p2.x - nx, p2.y - ny),
                                    Point::new(p1.x - nx, p1.y - ny),
                                ];
                                let (Some(q0), Some(q1), Some(q2), Some(q3)) = (
                                    logical.apply_point(corners[0]),
                                    logical.apply_point(corners[1]),
                                    logical.apply_point(corners[2]),
                                    logical.apply_point(corners[3]),
                                ) else {
                                    return;
                                };
                                let seg_area = Rect {
                                    x: Fixed::ZERO,
                                    y: Fixed::ZERO,
                                    w: Fixed::from_f32(len_f),
                                    h: width,
                                };
                                self.fill_quad_inner(
                                    &seg_area,
                                    &[q0, q1, q2, q3],
                                    Fixed::ZERO,
                                    clip,
                                    &color,
                                    opa,
                                );
                            }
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
            } => self.draw_posed_glyph_run_inner(PosedGlyphRunDraw {
                pos,
                glyphs: *glyphs,
                font,
                transform,
                clip,
                color,
                opacity: style.effective_opa(*opa),
                projective: *projective,
            }),
            _ => return Err(ProjectiveDrawError::Unsupported),
        }
        if self.failure.is_some() {
            Err(ProjectiveDrawError::BackendFailure)
        } else {
            Ok(())
        }
    }

    fn non_native_fallback_plan(
        &self,
        request: &DrawRequest<'_, '_>,
    ) -> Result<Option<ProjectiveFallbackPlan>, RenderError> {
        if !self.needs_non_native_fallback(request)? {
            return Ok(None);
        }
        #[cfg(target_arch = "wasm32")]
        return Err(RenderError::Unsupported(RenderFeature::Readback));
        #[cfg(not(target_arch = "wasm32"))]
        {
            let capacity = self
                .factory
                .target_edit_budget_bytes
                .ok_or(RenderError::MissingWorkspace)?;
            ProjectiveFallback::<&mut [u8]>::measure(
                capacity,
                request.command,
                &request.clip,
                &request.projective,
                self.viewport,
                PlaneRequirements::CPU,
            )
            .map(Some)
            .map_err(RenderError::from)
        }
    }

    fn needs_non_native_fallback(
        &self,
        request: &DrawRequest<'_, '_>,
    ) -> Result<bool, RenderError> {
        if crate::render::projective_fallback::transformed_stroke(request)
            || (!request.projective.is_identity()
                && matches!(
                    request.command,
                    DrawCommand::FillPath { .. } | DrawCommand::StrokePath { .. }
                ))
        {
            return Ok(true);
        }
        let needs_fallback = match request.command {
            DrawCommand::Blit { composite, .. } => {
                (self
                    .factory
                    .frame
                    .as_ref()
                    .and_then(|frame| frame.target.as_ref())
                    .is_some_and(|target| target.native)
                    && *composite != CompositeMode::SourceOver)
                    || matches!(
                        composite,
                        CompositeMode::Darken | CompositeMode::Lighten | CompositeMode::Difference
                    )
            }
            DrawCommand::FillPath {
                path,
                transform,
                paint,
                opa,
                ..
            } => {
                if matches!(paint, Paint::Color(_)) {
                    false
                } else {
                    match path_paint_uniform(path, *transform, paint, *opa) {
                        Ok(_) => false,
                        Err(RenderError::Unsupported(RenderFeature::GradientPaint)) => true,
                        Err(error) => return Err(error),
                    }
                }
            }
            DrawCommand::StrokePath { paint, .. } => {
                matches!(paint, Paint::LinearGradient(_) | Paint::RadialGradient(_))
            }
            _ => false,
        };
        Ok(needs_fallback)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn draw_composite_fallback(
        &mut self,
        plan: ProjectiveFallbackPlan,
        request: &DrawRequest<'_, '_>,
    ) -> Result<(), RenderError> {
        if plan.required_bytes() == 0 {
            return Ok(());
        }
        let viewport = self.viewport;
        self.edit_region(plan.region(), &mut |texture| {
            let mut pixels = texture.pixels_mut()?;
            ProjectiveFallback::borrowed(pixels.bytes_mut()).render(
                plan,
                request.command,
                &request.projective,
                viewport,
            )
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn edit_region(
        &mut self,
        region: FallbackRegion,
        body: &mut dyn FnMut(&mut Texture<'_>) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        self.factory.reserve_target_edit(region.required_bytes())?;
        self.flush()?;
        let area = region.rect();
        let state = self
            .surface
            .device_context()
            .ok_or(RenderError::BackendFailure)?;
        state.check()?;
        let view = {
            let WgpuRendererFactory {
                frame,
                target_edit_bytes,
                readback,
                texture_pool,
                texture_cache_budget,
                ..
            } = &mut *self.factory;
            let frame = frame.as_ref().ok_or(RenderError::BackendFailure)?;
            let target = frame.target.as_ref().ok_or(RenderError::BackendFailure)?;
            let mut texture = Texture::new(
                &mut target_edit_bytes[..region.required_bytes()],
                area.width(),
                area.height(),
                crate::render::texture::ColorFormat::RGBA8888,
            )?
            .with_stride(region.stride_bytes())?;
            texture.alpha_mode = crate::render::texture::AlphaMode::Blend;
            readback
                .try_borrow_mut()
                .map_err(|_| RenderError::InvalidScope)?
                .read_into(
                    &state.device,
                    &state.queue,
                    target.texture(),
                    area,
                    &mut texture.pixels_mut()?,
                )?;
            body(&mut texture)?;
            if (texture.width(), texture.height(), texture.format())
                != (
                    area.width(),
                    area.height(),
                    crate::render::texture::ColorFormat::RGBA8888,
                )
            {
                return Err(RenderError::InvalidTexture);
            }
            texture_pool::source_view(texture_pool, *texture_cache_budget, state, &texture, None)?
        };
        let scale = self.viewport.scale();
        self.blit_view_inner(
            view,
            area.width(),
            area.height(),
            &Rect::new(0, 0, area.width(), area.height()),
            Point::new(Fixed::from(area.x()) / scale, Fixed::from(area.y()) / scale),
            Point::new(
                Fixed::from(area.width()) / scale,
                Fixed::from(area.height()) / scale,
            ),
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
            ShaderKind::BlitReplace,
            [
                u32::from(area.x()),
                u32::from(area.y()),
                u32::from(area.width()),
                u32::from(area.height()),
            ],
        );
        if let Some(error) = self.failure {
            Err(error)
        } else {
            Ok(())
        }
    }

    fn classify_request(request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        use crate::types::TransformClass;

        request.validate_texture()?;

        match request.command {
            DrawCommand::PushClip { .. } | DrawCommand::PopClip => {
                return Err(RenderError::Unsupported(RenderFeature::PathClip));
            }
            DrawCommand::StrokePath { paint, .. } => {
                if !matches!(paint, Paint::Color(_)) {
                    return Err(RenderError::Unsupported(RenderFeature::GradientPaint));
                }
            }
            DrawCommand::FillPath {
                path,
                transform,
                paint,
                opa,
                ..
            } => {
                path_paint_uniform(path, *transform, paint, *opa)?;
            }
            DrawCommand::Blit { composite, .. } => {
                if matches!(
                    composite,
                    CompositeMode::Darken | CompositeMode::Lighten | CompositeMode::Difference
                ) {
                    return Err(RenderError::Unsupported(RenderFeature::Composite(
                        *composite,
                    )));
                }
            }
            _ => {}
        }

        let explicit_quad = match request.command {
            DrawCommand::Fill {
                area,
                quad: Some(quad),
                ..
            }
            | DrawCommand::Border {
                area,
                quad: Some(quad),
                ..
            } => Some((area.w, area.h, quad)),
            DrawCommand::Blit {
                texture,
                src_rect,
                quad: Some(quad),
                ..
            } => {
                let src = texture.resolve_src_rect(*src_rect);
                Some((src.w, src.h, quad))
            }
            _ => None,
        };
        if explicit_quad
            .is_some_and(|(width, height, quad)| !quad_projection_valid(width, height, quad))
        {
            return Err(RenderError::InvalidGeometry);
        }

        if !request.projective.is_identity() {
            return match request.command {
                DrawCommand::Fill { .. }
                | DrawCommand::Border { .. }
                | DrawCommand::Blit { .. }
                | DrawCommand::GlyphRun { .. }
                | DrawCommand::PosedGlyphRun { .. } => Ok(RenderRoute::Native),
                _ => Err(RenderError::Unsupported(RenderFeature::ProjectiveGeometry)),
            };
        }

        let supports_affine = match request.command {
            DrawCommand::Fill { quad, .. }
            | DrawCommand::Border { quad, .. }
            | DrawCommand::Blit { quad, .. } => quad.is_some(),
            DrawCommand::GlyphRun { .. }
            | DrawCommand::PosedGlyphRun { .. }
            | DrawCommand::FillPath { .. }
            | DrawCommand::StrokePath { .. } => true,
            _ => false,
        };
        if !supports_affine
            && !matches!(
                request.command.transform().classify(),
                TransformClass::Identity | TransformClass::Translate
            )
        {
            return Err(RenderError::Unsupported(RenderFeature::AffineGeometry));
        }
        Ok(RenderRoute::Native)
    }

    /// Start recording against the drawable prepared by the surface.
    fn begin_frame(&mut self) -> bool {
        if let Some(state) = self.surface.device_context()
            && let Err(error) = state.check()
        {
            self.failure.get_or_insert(error);
            return false;
        }
        if self
            .factory
            .frame
            .as_ref()
            .is_some_and(|frame| frame.target.is_some())
        {
            return true;
        }
        let Some((view, msaa_view)) = self.surface.frame_attachments() else {
            return false;
        };
        let state = self
            .surface
            .device_context()
            .expect("WgpuSurface state missing in begin_frame");
        let target = FrameTarget {
            view,
            msaa_view,
            has_committed_pass: false,
            native: false,
        };
        if let Some(frame) = self.factory.frame.as_mut() {
            frame.replace_target(Some(target), self.viewport, &state.queue);
        } else {
            self.factory.frame = Some(Frame::new(&state.device, target, self.viewport));
        }
        true
    }

    /// Submit recorded operations without presenting the surface-owned drawable.
    fn flush_ops(&mut self) -> Result<(), RenderError> {
        if let Some(state) = self.surface.device_context() {
            state.check()?;
        }
        let Some(frame) = self.factory.frame.as_mut() else {
            return Ok(());
        };
        let Some(target) = frame.target.as_mut() else {
            return Ok(());
        };
        if frame.ops.is_empty() && target.has_committed_pass {
            return Ok(());
        }
        let state = self
            .surface
            .device_context()
            .ok_or(RenderError::BackendFailure)?;
        let load = if target.has_committed_pass {
            wgpu::LoadOp::Load
        } else {
            wgpu::LoadOp::Clear(if frame.ops.is_empty() && !target.native {
                wgpu::Color::BLACK
            } else {
                wgpu::Color::TRANSPARENT
            })
        };

        // Batch-upload all CPU-staged arenas in at most one `queue.write_buffer` each.
        let Frame {
            target,
            uniforms,
            rects,
            glyphs,
            vertices,
            indices,
            rect_bind_group,
            quad_sdf_bind_group,
            path_bind_group,
            ops,
            last_glyph_coalesce,
            ..
        } = frame;
        let target = target.as_mut().expect("target checked above");
        uniforms.upload(&state.queue);
        let rect_buf = rects.upload(&state.device, &state.queue);
        let glyph_buf = glyphs.upload(&state.device, &state.queue);
        let vertex_buf = vertices.upload(&state.device, &state.queue);
        let index_buf = indices.upload(&state.device, &state.queue);

        let mut encoder = state
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("mirui-wgpu-encoder"),
            });
        {
            let (view, resolve_target) = match target.msaa_view.as_ref() {
                Some(msaa_view) => (msaa_view, Some(&target.view)),
                None => (&target.view, None),
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mirui-frame-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut last_scissor: Option<[u32; 4]> = None;
            let mut last_pipeline: Option<PipelineKey> = None;
            let mut last_bg_idx: Option<usize> = None;
            let mut last_dynamic_offset: Option<u32> = None;
            for (idx, op) in ops.iter().enumerate() {
                if last_scissor != Some(op.scissor) {
                    pass.set_scissor_rect(
                        op.scissor[0],
                        op.scissor[1],
                        op.scissor[2],
                        op.scissor[3],
                    );
                    last_scissor = Some(op.scissor);
                }
                if last_pipeline != Some(op.pipeline_key) {
                    pass.set_pipeline(&op.pipeline);
                    last_pipeline = Some(op.pipeline_key);
                }
                let same_bg = last_bg_idx.is_some_and(|prev| {
                    bind_group_eq(&ops[prev].bind_group, &op.bind_group)
                        && last_dynamic_offset == op.dynamic_offset
                });
                if !same_bg {
                    let bg: &wgpu::BindGroup = match &op.bind_group {
                        BindGroupRef::Owned(bg) => bg,
                        BindGroupRef::Rect => rect_bind_group
                            .as_ref()
                            .expect("rect bind group must be created before Rect op"),
                        BindGroupRef::QuadSdf => quad_sdf_bind_group
                            .as_ref()
                            .expect("quad_sdf bind group must be created before QuadSdf op"),
                        BindGroupRef::Path => path_bind_group
                            .as_ref()
                            .expect("path bind group must be created before Path op"),
                    };
                    match op.dynamic_offset {
                        Some(o) => pass.set_bind_group(0, bg, &[o]),
                        None => pass.set_bind_group(0, bg, &[]),
                    }
                    last_bg_idx = Some(idx);
                    last_dynamic_offset = op.dynamic_offset;
                }
                match op.vertex_buf {
                    VertexBufRef::None => {}
                    VertexBufRef::RectArena => {
                        let vb = rect_buf.expect("rect instance arena uploaded");
                        pass.set_vertex_buffer(0, vb.slice(op.vertex_range.clone()));
                    }
                    VertexBufRef::GlyphArena => {
                        let vb = glyph_buf.expect("glyph instance arena uploaded");
                        pass.set_vertex_buffer(0, vb.slice(op.vertex_range.clone()));
                    }
                    VertexBufRef::DynamicVertexArena => {
                        let vb = vertex_buf.expect("dynamic vertex arena uploaded");
                        pass.set_vertex_buffer(0, vb.slice(op.vertex_range.clone()));
                    }
                }
                match op.index_buf {
                    IndexBufRef::None => {
                        pass.draw(0..op.count, 0..op.instance_count);
                    }
                    IndexBufRef::DynamicIndexArena => {
                        let ib = index_buf.expect("dynamic index arena uploaded");
                        pass.set_index_buffer(ib.slice(op.index_range.clone()), op.index_format);
                        pass.draw_indexed(0..op.count, 0, 0..op.instance_count);
                    }
                }
            }
        }
        let commands = encoder.finish();
        let submission = crate::core::perf::submission("wgpu.queue.submit");
        state.queue.submit(Some(commands));
        submission.finish(crate::core::perf::SubmissionOutcome::Issued);
        ops.clear();
        uniforms.clear();
        rects.clear();
        glyphs.reset();
        vertices.clear();
        indices.clear();
        *last_glyph_coalesce = None;
        target.has_committed_pass = true;

        Ok(())
    }

    /// Flush the current pass if the caller needs space in any upload arena.
    fn ensure_pass_capacity(
        &mut self,
        need_uniform: bool,
        need_rects: usize,
        need_glyphs: usize,
        need_vertex_bytes: usize,
        need_index_bytes: usize,
    ) -> bool {
        let needs_flush = {
            let Some(frame) = self.factory.frame.as_ref() else {
                return false;
            };
            (need_uniform && frame.uniforms.is_full())
                || (need_rects > 0 && !frame.rects.can_fit(need_rects))
                || (need_glyphs > 0 && !frame.glyphs.can_fit(need_glyphs))
                || (need_vertex_bytes > 0 && !frame.vertices.can_fit(need_vertex_bytes))
                || (need_index_bytes > 0 && !frame.indices.can_fit(need_index_bytes))
        };
        if needs_flush
            && self
                .factory
                .frame
                .as_ref()
                .is_some_and(|frame| !frame.ops.is_empty())
            && self.flush_ops().is_err()
        {
            self.failure.get_or_insert(RenderError::BackendFailure);
            return false;
        }
        true
    }

    fn fill_rect_inner(&mut self, area: &Rect, clip: &Rect, color: &Color, radius: Fixed, opa: u8) {
        if opa == 0 || color.a == 0 || area.w <= Fixed::ZERO || area.h <= Fixed::ZERO {
            return;
        }
        if !self.begin_frame() {
            return;
        }
        let scissor = self.scissor_from_clip(clip);
        if scissor[2] == 0 || scissor[3] == 0 {
            return;
        }

        let instance = RectInstance {
            pos: [area.x.to_f32(), area.y.to_f32()],
            size: [area.w.to_f32(), area.h.to_f32()],
            color: [
                color.r as f32 / 255.0,
                color.g as f32 / 255.0,
                color.b as f32 / 255.0,
                color.a as f32 / 255.0 * opa as f32 / 255.0,
            ],
            radius_stroke: [radius.to_f32().max(0.0), 0.0, 0.0, 0.0],
        };
        self.submit_rect_instance(instance, scissor, ShaderKind::Fill);
    }

    fn stroke_rect_inner(
        &mut self,
        area: &Rect,
        width: Fixed,
        radius: Fixed,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        if width <= Fixed::ZERO
            || opa == 0
            || color.a == 0
            || area.w <= Fixed::ZERO
            || area.h <= Fixed::ZERO
        {
            return;
        }
        if !self.begin_frame() {
            return;
        }
        let scissor = self.scissor_from_clip(clip);
        if scissor[2] == 0 || scissor[3] == 0 {
            return;
        }

        let stroke_w = if width * Fixed::from_int(2) >= area.w.min(area.h) {
            0.0
        } else {
            width.to_f32()
        };
        let instance = RectInstance {
            pos: [area.x.to_f32(), area.y.to_f32()],
            size: [area.w.to_f32(), area.h.to_f32()],
            color: [
                color.r as f32 / 255.0,
                color.g as f32 / 255.0,
                color.b as f32 / 255.0,
                color.a as f32 / 255.0 * opa as f32 / 255.0,
            ],
            radius_stroke: [radius.to_f32().max(0.0), stroke_w, 0.0, 0.0],
        };
        self.submit_rect_instance(instance, scissor, ShaderKind::Fill);
    }

    fn submit_rect_instance(
        &mut self,
        instance: RectInstance,
        scissor: [u32; 4],
        shader: ShaderKind,
    ) {
        if !self.ensure_pass_capacity(false, 1, 0, 0, 0) {
            return;
        }
        let state = self
            .surface
            .device_context()
            .expect("WgpuSurface state missing in fill_rect");
        let WgpuRendererFactory { frame, cache, .. } = &mut *self.factory;
        let frame = frame.as_mut().expect("frame just initialised");
        let cache = cache
            .as_mut()
            .expect("PipelineCache must be initialised before fill_rect");

        let Some(range) = frame.rects.push(instance) else {
            self.failure.get_or_insert(RenderError::BackendFailure);
            return;
        };
        frame.last_glyph_coalesce = None;

        let key = frame
            .target()
            .pipeline_key(shader, CompositeMode::SourceOver);
        if let Some(last) = frame.ops.last_mut()
            && last.vertex_buf == VertexBufRef::RectArena
            && last.pipeline_key == key
            && last.scissor == scissor
            && last.vertex_range.end == range.start
        {
            last.vertex_range.end = range.end;
            last.instance_count += 1;
            return;
        }

        if frame.rect_bind_group.is_none() {
            frame.rect_bind_group =
                Some(state.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("mirui-rect-bind-group"),
                    layout: &cache.rect_bgl,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: frame.viewport_buf.as_entire_binding(),
                    }],
                }));
        }

        let pipeline = cache.get_or_build(&state.device, key);

        frame.ops.push(DrawOp {
            #[cfg(all(feature = "sync", not(target_arch = "wasm32")))]
            _native_source: None,
            pipeline_key: key,
            pipeline,
            bind_group: BindGroupRef::Rect,
            vertex_buf: VertexBufRef::RectArena,
            vertex_range: range,
            index_buf: IndexBufRef::None,
            index_range: 0..0,
            index_format: wgpu::IndexFormat::Uint32,
            count: 4,
            instance_count: 1,
            scissor,
            dynamic_offset: None,
        });
    }

    fn blit_source_view(
        &mut self,
        src: &Texture,
        source: Option<&crate::render::texture::TextureRegion<'_>>,
    ) -> Option<BlitSource> {
        if self.failure.is_some() {
            return None;
        }
        match self.blit_source_view_checked(src, source) {
            Ok(view) => Some(view),
            Err(error) => {
                self.failure.get_or_insert(error);
                None
            }
        }
    }

    fn blit_source_view_checked(
        &mut self,
        src: &Texture,
        source: Option<&crate::render::texture::TextureRegion<'_>>,
    ) -> Result<BlitSource, RenderError> {
        let state = self
            .surface
            .device_context()
            .ok_or(RenderError::SurfaceUnavailable)?;
        texture_pool::source_view(
            &mut self.factory.texture_pool,
            self.factory.texture_cache_budget,
            state,
            src,
            source,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_inner(
        &mut self,
        src: &Texture,
        src_rect: &Rect,
        dst_pos: Point,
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
        if !self.begin_frame() {
            return;
        }
        let scissor = self.scissor_from_clip(clip);
        if scissor[2] == 0 || scissor[3] == 0 {
            return;
        }

        let Some(tex_view) = self.blit_source_view(src, source) else {
            return;
        };

        self.blit_view_inner(
            tex_view,
            src.width,
            src.height,
            src_rect,
            dst_pos,
            dst_size,
            opa,
            radius,
            composite,
            ShaderKind::Blit,
            scissor,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_view_inner(
        &mut self,
        source: BlitSource,
        texture_width: u16,
        texture_height: u16,
        src_rect: &Rect,
        dst_pos: Point,
        dst_size: Point,
        opa: u8,
        radius: Fixed,
        composite: CompositeMode,
        shader: ShaderKind,
        scissor: [u32; 4],
    ) {
        if !self.ensure_pass_capacity(true, 0, 0, 0, 0) {
            return;
        }
        let state = self
            .surface
            .device_context()
            .expect("WgpuSurface state missing in blit");
        let WgpuRendererFactory {
            frame,
            cache,
            nearest_sampler,
            ..
        } = &mut *self.factory;
        let frame = frame.as_mut().expect("frame just initialised");
        let cache = cache
            .as_mut()
            .expect("PipelineCache must be initialised before blit");
        let sampler = nearest_sampler
            .as_ref()
            .expect("nearest sampler must be initialised before blit");

        let tw = texture_width as f32;
        let th = texture_height as f32;
        let blit_uniform = BlitUniform {
            dst_pos: [dst_pos.x.to_f32(), dst_pos.y.to_f32()],
            dst_size: [dst_size.x.to_f32(), dst_size.y.to_f32()],
            uv: [
                src_rect.x.to_f32() / tw,
                src_rect.y.to_f32() / th,
                (src_rect.x.to_f32() + src_rect.w.to_f32()) / tw,
                (src_rect.y.to_f32() + src_rect.h.to_f32()) / th,
            ],
            alpha: [
                opa as f32 / 255.0,
                radius.to_f32().max(0.0),
                if source.alpha == crate::render::TargetAlpha::Premultiplied {
                    1.0
                } else {
                    0.0
                },
                0.0,
            ],
        };

        let Some(offset) = frame.uniforms.push(&blit_uniform) else {
            self.failure.get_or_insert(RenderError::BackendFailure);
            return;
        };
        frame.last_glyph_coalesce = None;

        let make_bind_group = |view: &wgpu::TextureView| {
            state.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mirui-blit-bind-group"),
                layout: &cache.blit_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: frame.viewport_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &frame.uniforms.buffer,
                            offset: 0,
                            size: core::num::NonZeroU64::new(
                                core::mem::size_of::<BlitUniform>() as u64
                            ),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            })
        };
        let bind_group = match source.cached.as_ref() {
            Some(cached) => cached
                .blit_bind_group
                .get_or_init(|| make_bind_group(&cached.view))
                .clone(),
            None => make_bind_group(&source.view),
        };

        let key = frame.target().pipeline_key(shader, composite);
        let pipeline = cache.get_or_build(&state.device, key);

        frame.ops.push(DrawOp {
            #[cfg(all(feature = "sync", not(target_arch = "wasm32")))]
            _native_source: source.storage,
            pipeline_key: key,
            pipeline,
            bind_group: BindGroupRef::Owned(bind_group),
            vertex_buf: VertexBufRef::None,
            vertex_range: 0..0,
            index_buf: IndexBufRef::None,
            index_range: 0..0,
            index_format: wgpu::IndexFormat::Uint32,
            count: 4,
            instance_count: 1,
            scissor,
            dynamic_offset: Some(offset),
        });
    }
}

impl<B: WgpuTarget> WgpuRenderer<'_, B> {
    fn scissor_from_clip(&self, clip: &Rect) -> [u32; 4] {
        let Some(rect) = self.physical_clip_rect(clip) else {
            return [0, 0, 0, 0];
        };
        [
            u32::from(rect.x()),
            u32::from(rect.y()),
            u32::from(rect.width()),
            u32::from(rect.height()),
        ]
    }
}

struct BlitMask {
    size: Point,
    radius: Fixed,
}

fn offset_rect(r: &Rect, tx: Fixed, ty: Fixed) -> Rect {
    Rect {
        x: r.x + tx,
        y: r.y + ty,
        w: r.w,
        h: r.h,
    }
}

fn offset_point(p: &Point, tx: Fixed, ty: Fixed) -> Point {
    Point {
        x: p.x + tx,
        y: p.y + ty,
    }
}

impl<B: WgpuTarget> WgpuRenderer<'_, B> {
    fn fill_path_transformed_inner(
        &mut self,
        path: &Path,
        clip: &Rect,
        cmd_tf: &crate::types::Transform,
        paint: &Paint,
        opa: u8,
        fill_rule: FillRule,
    ) {
        let Ok(paint_uniform) = path_paint_uniform(path, *cmd_tf, paint, opa) else {
            self.failure.get_or_insert(RenderError::BackendFailure);
            return;
        };
        if let Err(error) = self.factory.tessellator.fill(path, Some(cmd_tf), fill_rule) {
            self.failure.get_or_insert(error);
            return;
        }
        let mesh = self.factory.tessellator.take_mesh();
        self.draw_path_mesh(&mesh.vertices, &mesh.indices, clip, &paint_uniform);
        self.factory.tessellator.restore_mesh(mesh);
    }
}

impl<B: WgpuTarget> WgpuRenderer<'_, B> {
    fn physical_clip_rect(&self, src: &Rect) -> Option<PhysicalRect> {
        let rect = if let Some(target) = self
            .factory
            .frame
            .as_ref()
            .and_then(|frame| frame.target.as_ref())
        {
            target.clip_rect(self.viewport, *src)?
        } else {
            let (width, height) = self.surface.target_extent()?;
            self.viewport.physical_rect_in(*src, width, height)?
        };
        match self.physical_clip {
            Some(clip) => rect.intersection(clip),
            None => Some(rect),
        }
    }
}

#[cfg(test)]
fn readback_pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    rect: PhysicalRect,
) -> Result<alloc::vec::Vec<u8>, RenderError> {
    let texture = readback::Readback::default().read(device, queue, texture, rect)?;
    Ok(texture.read_pixels()?.bytes().to_vec())
}

impl<B: WgpuTarget> WgpuRenderer<'_, B> {
    fn fill_path_inner(
        &mut self,
        path: &Path,
        clip: &Rect,
        paint: &Paint,
        opa: u8,
        fill_rule: FillRule,
    ) {
        let Ok(paint_uniform) = path_paint_uniform(path, Transform::IDENTITY, paint, opa) else {
            self.failure.get_or_insert(RenderError::BackendFailure);
            return;
        };
        if let Err(error) = self.factory.tessellator.fill(path, None, fill_rule) {
            self.failure.get_or_insert(error);
            return;
        }
        let mesh = self.factory.tessellator.take_mesh();
        self.draw_path_mesh(&mesh.vertices, &mesh.indices, clip, &paint_uniform);
        self.factory.tessellator.restore_mesh(mesh);
    }

    fn stroke_path_styled_inner(
        &mut self,
        path: &Path,
        clip: &Rect,
        transform: Option<&Transform>,
        spec: StrokeSpec<'_>,
        color: &Color,
        opa: u8,
    ) {
        self.stroke_commands_styled_inner(path.commands(), clip, transform, spec, color, opa);
    }

    fn stroke_commands_styled_inner(
        &mut self,
        commands: &[PathCmd],
        clip: &Rect,
        transform: Option<&Transform>,
        spec: StrokeSpec<'_>,
        color: &Color,
        opa: u8,
    ) {
        if spec.width <= Fixed::ZERO || opa == 0 {
            return;
        }
        if spec.dash.is_empty() {
            if let Err(error) = self
                .factory
                .stroke_tessellator
                .stroke_commands(commands, transform, spec)
            {
                self.failure.get_or_insert(error);
                return;
            }
            let mesh = self.factory.stroke_tessellator.take_mesh();
            let paint_uniform = solid_path_paint_uniform(*color, opa);
            self.draw_path_mesh(&mesh.vertices, &mesh.indices, clip, &paint_uniform);
            self.factory.stroke_tessellator.restore_mesh(mesh);
            return;
        }
        let outline = self
            .factory
            .stroke_scratch
            .outline(commands, transform, spec);
        if let Err(error) = self
            .factory
            .tessellator
            .fill(outline, None, FillRule::NonZero)
        {
            self.failure.get_or_insert(error);
            return;
        }
        let mesh = self.factory.tessellator.take_mesh();
        let paint_uniform = solid_path_paint_uniform(*color, opa);
        self.draw_path_mesh(&mesh.vertices, &mesh.indices, clip, &paint_uniform);
        self.factory.tessellator.restore_mesh(mesh);
    }

    fn draw_path_mesh(
        &mut self,
        verts: &[lyon::math::Point],
        indices: &[u32],
        clip: &Rect,
        paint_uniform: &PathPaintUniform,
    ) {
        if verts.is_empty() || indices.is_empty() {
            return;
        }
        if !self.begin_frame() {
            return;
        }
        let scissor = self.scissor_from_clip(clip);
        if scissor[2] == 0 || scissor[3] == 0 {
            return;
        }

        // lyon::math::Point is repr(C) over (f32, f32) — same wire layout
        // as `[f32; 2]`, so cast straight into the staging arena without
        // an intermediate copy.
        // SAFETY: `lyon::math::Point` has `#[repr(C)]` layout `(f32, f32)`
        // matching `[f32; 2]`, and `verts` is live for this immutable slice.
        let vertex_bytes: &[u8] = bytemuck::cast_slice(unsafe {
            core::slice::from_raw_parts(verts.as_ptr() as *const [f32; 2], verts.len())
        });
        let index_bytes: &[u8] = bytemuck::cast_slice(indices);

        if !self.ensure_pass_capacity(true, 0, 0, vertex_bytes.len(), index_bytes.len()) {
            return;
        }

        let state = self
            .surface
            .device_context()
            .expect("WgpuSurface state missing in path");
        let WgpuRendererFactory { frame, cache, .. } = &mut *self.factory;
        let frame = frame.as_mut().expect("frame just initialised");
        let cache = cache
            .as_mut()
            .expect("PipelineCache must be initialised before path");

        let (Some(offset), Some(vertex_range), Some(index_range)) = (
            frame.uniforms.push(paint_uniform),
            frame.vertices.push(vertex_bytes),
            frame.indices.push(index_bytes),
        ) else {
            self.failure.get_or_insert(RenderError::BackendFailure);
            return;
        };
        frame.last_glyph_coalesce = None;

        if frame.path_bind_group.is_none() {
            frame.path_bind_group =
                Some(state.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("mirui-path-bind-group"),
                    layout: &cache.path_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: frame.viewport_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &frame.uniforms.buffer,
                                offset: 0,
                                size: core::num::NonZeroU64::new(core::mem::size_of::<
                                    PathPaintUniform,
                                >()
                                    as u64),
                            }),
                        },
                    ],
                }));
        }

        let key = frame
            .target()
            .pipeline_key(ShaderKind::Path, CompositeMode::SourceOver);
        let pipeline = cache.get_or_build(&state.device, key);

        let count = indices.len() as u32;
        frame.ops.push(DrawOp {
            #[cfg(all(feature = "sync", not(target_arch = "wasm32")))]
            _native_source: None,
            pipeline_key: key,
            pipeline,
            bind_group: BindGroupRef::Path,
            vertex_buf: VertexBufRef::DynamicVertexArena,
            vertex_range,
            index_buf: IndexBufRef::DynamicIndexArena,
            index_range,
            index_format: wgpu::IndexFormat::Uint32,
            count,
            instance_count: 1,
            scissor,
            dynamic_offset: Some(offset),
        });
    }

    fn fill_quad_inner(
        &mut self,
        area: &Rect,
        q: &[Point; 4],
        radius: Fixed,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        self.quad_sdf_inner(area, q, radius, Fixed::ZERO, clip, color, opa);
    }

    #[allow(clippy::too_many_arguments)]
    fn stroke_quad_inner(
        &mut self,
        area: &Rect,
        q: &[Point; 4],
        width: Fixed,
        radius: Fixed,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        if width <= Fixed::ZERO || area.w <= Fixed::ZERO || area.h <= Fixed::ZERO || opa == 0 {
            return;
        }
        self.quad_sdf_inner(area, q, radius, width, clip, color, opa);
    }

    /// `stroke_width = 0` paints a fill; `> 0` paints an inward ring of
    /// that width covering `[0, stroke_width]` inside `area`.
    #[allow(clippy::too_many_arguments)]
    fn quad_sdf_inner(
        &mut self,
        area: &Rect,
        q: &[Point; 4],
        radius: Fixed,
        stroke_width: Fixed,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        if !self.begin_frame() {
            return;
        }
        let scissor = self.scissor_from_clip(clip);
        if scissor[2] == 0 || scissor[3] == 0 {
            return;
        }

        // The homography's bottom row gives each corner's projective `w`.
        let widget_w = area.w.to_f32();
        let widget_h = area.h.to_f32();
        if widget_w <= 0.0 || widget_h <= 0.0 {
            return;
        }
        let src_rect = Rect::new(0, 0, area.w, area.h);
        let Some(forward) = crate::types::Transform3D::from_quad(src_rect, q) else {
            return;
        };
        let m20 = forward.m20.to_f32();
        let m21 = forward.m21.to_f32();
        let m22 = forward.m22.to_f32();
        let corners = [
            (0.0_f32, 0.0_f32),
            (widget_w, 0.0),
            (widget_w, widget_h),
            (0.0, widget_h),
        ];
        let mut verts = [QuadSdfVertex::default(); 4];
        for (i, (lx, ly)) in corners.iter().enumerate() {
            let w = m20 * lx + m21 * ly + m22;
            if w <= 0.0 {
                return;
            }
            let inv_w = 1.0 / w;
            verts[i] = QuadSdfVertex {
                pos: [q[i].x.to_f32(), q[i].y.to_f32()],
                local_uvw: [lx * inv_w, ly * inv_w, inv_w],
            };
        }
        let indices: [u16; 6] = [0, 1, 2, 0, 2, 3];

        let uniform = QuadSdfUniform {
            size: [widget_w, widget_h],
            _pad0: [0.0, 0.0],
            color: [
                color.r as f32 / 255.0,
                color.g as f32 / 255.0,
                color.b as f32 / 255.0,
                color.a as f32 / 255.0 * opa as f32 / 255.0,
            ],
            radius_stroke: [radius.to_f32(), stroke_width.to_f32(), 0.0, 0.0],
        };
        let vertex_bytes = bytemuck::cast_slice(&verts);
        let index_bytes = bytemuck::cast_slice(&indices);
        if !self.ensure_pass_capacity(true, 0, 0, vertex_bytes.len(), index_bytes.len()) {
            return;
        }

        let state = self
            .surface
            .device_context()
            .expect("WgpuSurface state missing in quad_sdf");
        let WgpuRendererFactory { frame, cache, .. } = &mut *self.factory;
        let frame = frame.as_mut().expect("frame just initialised");
        let cache = cache
            .as_mut()
            .expect("PipelineCache must be initialised before quad_sdf");

        let (Some(offset), Some(vertex_range), Some(index_range)) = (
            frame.uniforms.push(&uniform),
            frame.vertices.push(vertex_bytes),
            frame.indices.push(index_bytes),
        ) else {
            self.failure.get_or_insert(RenderError::BackendFailure);
            return;
        };
        frame.last_glyph_coalesce = None;

        if frame.quad_sdf_bind_group.is_none() {
            frame.quad_sdf_bind_group =
                Some(state.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("mirui-quad-sdf-bind-group"),
                    layout: &cache.quad_sdf_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: frame.viewport_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &frame.uniforms.buffer,
                                offset: 0,
                                size: core::num::NonZeroU64::new(
                                    core::mem::size_of::<QuadSdfUniform>() as u64,
                                ),
                            }),
                        },
                    ],
                }));
        }

        let key = frame
            .target()
            .pipeline_key(ShaderKind::QuadSdf, CompositeMode::SourceOver);
        let pipeline = cache.get_or_build(&state.device, key);

        frame.ops.push(DrawOp {
            #[cfg(all(feature = "sync", not(target_arch = "wasm32")))]
            _native_source: None,
            pipeline_key: key,
            pipeline,
            bind_group: BindGroupRef::QuadSdf,
            vertex_buf: VertexBufRef::DynamicVertexArena,
            vertex_range,
            index_buf: IndexBufRef::DynamicIndexArena,
            index_range,
            index_format: wgpu::IndexFormat::Uint16,
            count: 6,
            instance_count: 1,
            scissor,
            dynamic_offset: Some(offset),
        });
    }

    /// Perspective-correct quad blit via `Transform3D::from_quad`.
    #[allow(clippy::too_many_arguments)]
    fn blit_quad_inner(
        &mut self,
        src: &Texture,
        src_rect: &Rect,
        q: &[Point; 4],
        mask: BlitMask,
        clip: &Rect,
        opa: u8,
        composite: CompositeMode,
        source: Option<&crate::render::texture::TextureRegion<'_>>,
    ) {
        if opa == 0 {
            return;
        }
        if !self.begin_frame() {
            return;
        }
        let scissor = self.scissor_from_clip(clip);
        if scissor[2] == 0 || scissor[3] == 0 {
            return;
        }

        let unit_src = Rect::new(0, 0, src_rect.w, src_rect.h);
        let Some(forward) = crate::types::Transform3D::from_quad(unit_src, q) else {
            return;
        };

        let corners = [(0.0_f32, 0.0_f32), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        let m20 = forward.m20.to_f32();
        let m21 = forward.m21.to_f32();
        let m22 = forward.m22.to_f32();
        // `from_quad` takes a pixel-space src rect, so unit corners need
        // source-size scaling before plugging into the bottom row.
        let sw = src_rect.w.to_f32();
        let sh = src_rect.h.to_f32();
        let tw = src.width as f32;
        let th = src.height as f32;
        let uv_rect = [
            src_rect.x.to_f32() / tw,
            src_rect.y.to_f32() / th,
            sw / tw,
            sh / th,
        ];

        let params = [
            opa as f32 / 255.0,
            mask.radius.to_f32().max(0.0),
            mask.size.x.to_f32(),
            mask.size.y.to_f32(),
        ];
        let mut verts = [BlitQuadVertex::default(); 4];
        for (i, (u, v)) in corners.iter().enumerate() {
            let pixel_u = u * sw;
            let pixel_v = v * sh;
            let w = m20 * pixel_u + m21 * pixel_v + m22;
            if w <= 0.0 {
                // Corner behind the near plane — drop rather than emit NaN UVs.
                return;
            }
            // Encode `(u/w, v/w, 1/w)`: linear interpolation of these
            // across screen-space gives perspective-correct attributes
            // when the fragment shader divides `xy / z`. Encoding
            // `(u·w, v·w, w)` would also satisfy `xy / z = (u, v)` at
            // each vertex but only stays correct under uniform `w`.
            let inv_w = 1.0 / w;
            verts[i] = BlitQuadVertex {
                pos: [q[i].x.to_f32(), q[i].y.to_f32()],
                uvw: [u * inv_w, v * inv_w, inv_w],
                params,
                premultiplied: 0.0,
                uv_rect,
            };
        }
        let indices: [u16; 6] = [0, 1, 2, 0, 2, 3];

        let Some(source) = self.blit_source_view(src, source) else {
            return;
        };

        for vertex in &mut verts {
            vertex.premultiplied = if source.alpha == crate::render::TargetAlpha::Premultiplied {
                1.0
            } else {
                0.0
            };
        }

        let vertex_bytes = bytemuck::cast_slice(&verts);
        let index_bytes = bytemuck::cast_slice(&indices);
        if !self.ensure_pass_capacity(false, 0, 0, vertex_bytes.len(), index_bytes.len()) {
            return;
        }

        let state = self
            .surface
            .device_context()
            .expect("WgpuSurface state missing in blit_quad");
        let WgpuRendererFactory {
            frame,
            cache,
            nearest_sampler,
            ..
        } = &mut *self.factory;
        let frame = frame.as_mut().expect("frame just initialised");
        let cache = cache
            .as_mut()
            .expect("PipelineCache must be initialised before blit_quad");
        let sampler = nearest_sampler
            .as_ref()
            .expect("nearest sampler must be initialised before blit_quad");

        let (Some(vertex_range), Some(index_range)) = (
            frame.vertices.push(vertex_bytes),
            frame.indices.push(index_bytes),
        ) else {
            self.failure.get_or_insert(RenderError::BackendFailure);
            return;
        };
        frame.last_glyph_coalesce = None;

        let make_bind_group = |view: &wgpu::TextureView| {
            state.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mirui-blit-quad-bind-group"),
                layout: &cache.blit_quad_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: frame.viewport_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            })
        };
        let bind_group = match source.cached.as_ref() {
            Some(cached) => cached
                .blit_quad_bind_group
                .get_or_init(|| make_bind_group(&cached.view))
                .clone(),
            None => make_bind_group(&source.view),
        };

        let key = frame.target().pipeline_key(ShaderKind::BlitQuad, composite);
        let pipeline = cache.get_or_build(&state.device, key);

        frame.ops.push(DrawOp {
            #[cfg(all(feature = "sync", not(target_arch = "wasm32")))]
            _native_source: source.storage,
            pipeline_key: key,
            pipeline,
            bind_group: BindGroupRef::Owned(bind_group),
            vertex_buf: VertexBufRef::DynamicVertexArena,
            vertex_range,
            index_buf: IndexBufRef::DynamicIndexArena,
            index_range,
            index_format: wgpu::IndexFormat::Uint16,
            count: 6,
            instance_count: 1,
            scissor,
            dynamic_offset: None,
        });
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
            projective,
        } = draw;
        let Some(first) = glyphs.first().copied() else {
            return;
        };
        let requested_size = font.size.max(1);
        let raster_scale = self.viewport.scale() * transform.raster_scale();
        let output_ppem = crate::render::font::output_ppem(requested_size, raster_scale);
        let metrics = font.metrics(requested_size);
        self.draw_glyph_quads(
            glyphs,
            font,
            output_ppem,
            clip,
            color,
            opacity,
            projective,
            |_, positioned, raster, _| {
                let quad = raster.positioned_quad(
                    *pos,
                    first.origin,
                    positioned,
                    requested_size,
                    metrics.ascender,
                    *transform,
                )?;
                Some((quad.rect, quad.transform))
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_glyph_quads(
        &mut self,
        glyphs: &[textflow::shaping::PositionedGlyph],
        font: &Font,
        output_ppem: u16,
        clip: &Rect,
        color: &Color,
        opacity: u8,
        projective: Transform3D,
        mut geometry: impl FnMut(
            usize,
            &textflow::shaping::PositionedGlyph,
            crate::render::font::RasterGlyph<'_>,
            mirx::image::Region,
        ) -> Option<(Rect, Transform)>,
    ) {
        if !self.begin_frame() {
            return;
        }
        let scissor = self.scissor_from_clip(clip);
        if scissor[2] == 0 || scissor[3] == 0 {
            return;
        }
        let requested_size = font.size.max(1);
        let mut active: Option<GlyphBatch> = None;
        self.factory.glyph_instances.clear();

        for (index, positioned) in glyphs.iter().enumerate() {
            font.with_raster_for_output(
                positioned.glyph_id(),
                requested_size,
                output_ppem,
                |raster| {
                    let Some(region) = raster
                        .region
                        .filter(|region| region.width() > 0 && region.height() > 0)
                    else {
                        return;
                    };
                    let (shader, spread, bits) = match raster.representation.kind() {
                        mirx::font::FontRepresentationKind::Coverage { bits } => {
                            (ShaderKind::GlyphCoverage, 0, bits)
                        }
                        mirx::font::FontRepresentationKind::SignedDistance { bits, spread } => {
                            (ShaderKind::GlyphSdf, spread, bits)
                        }
                        _ => return,
                    };
                    if crate::render::font::scalar::alpha_bits(raster.surface.sample_layout())
                        != Some(bits)
                    {
                        return;
                    }
                    let Some((rect, transform)) = geometry(index, positioned, raster, region)
                    else {
                        return;
                    };
                    let key = GlyphBatchKey {
                        surface: ScalarSurfaceKey::new(
                            font.face_id(),
                            font.revision(),
                            raster.surface,
                        ),
                        shader,
                        spread,
                        sampling: glyph_sampling(shader, bits),
                    };
                    if active.as_ref().map(|batch| batch.key) != Some(key)
                        || self.factory.glyph_instances.len() >= GLYPHS_PER_BATCH
                    {
                        if let Some(batch) = active.take() {
                            self.submit_glyph_batch(batch, scissor, color, opacity, projective);
                        }
                        let Some(handle) = self.ensure_scalar_surface(key.surface, raster.surface)
                        else {
                            return;
                        };
                        active = Some(GlyphBatch { key, handle });
                    } else if let Some(batch) = active.as_ref()
                        && batch.handle.content_revision.get() != raster.surface.content_revision()
                    {
                        self.refresh_scalar_surface(&batch.handle, raster.surface);
                    }

                    append_glyph_instance(
                        &mut self.factory.glyph_instances,
                        rect,
                        region,
                        raster.surface,
                        &transform,
                    );
                },
            );
        }
        if let Some(batch) = active {
            self.submit_glyph_batch(batch, scissor, color, opacity, projective);
        }
    }

    fn refresh_scalar_surface(
        &mut self,
        handle: &CachedScalarSurface,
        surface: crate::render::font::GlyphSurface<'_>,
    ) {
        let Some(state) = self.surface.device_context() else {
            return;
        };
        let size = handle.texture.size();
        if size.width != surface.width() || size.height != surface.height() {
            return;
        }
        if crate::render::font::scalar::unpack_surface(surface, &mut self.factory.scalar_samples)
            .is_none()
        {
            self.failure.get_or_insert(RenderError::BackendFailure);
            return;
        }
        state.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &handle.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &self.factory.scalar_samples,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(surface.width()),
                rows_per_image: Some(surface.height()),
            },
            wgpu::Extent3d {
                width: surface.width(),
                height: surface.height(),
                depth_or_array_layers: 1,
            },
        );
        handle.content_revision.set(surface.content_revision());
    }

    fn ensure_scalar_surface(
        &mut self,
        key: ScalarSurfaceKey,
        surface: crate::render::font::GlyphSurface<'_>,
    ) -> Option<crate::core::cache::Handle<CachedScalarSurface>> {
        let state = self
            .surface
            .device_context()
            .expect("WgpuSurface state missing in glyph batch");
        let WgpuRendererFactory {
            scalar_surface_pool,
            scalar_samples,
            ..
        } = &mut *self.factory;
        match scalar_surface_pool
            .entry(key)
            .or_try_insert_with::<_, ()>(|| {
                crate::render::font::scalar::unpack_surface(surface, scalar_samples).ok_or(())?;
                let texture = state.device.create_texture_with_data(
                    &state.queue,
                    &wgpu::TextureDescriptor {
                        label: Some("mirui-glyph-surface"),
                        size: wgpu::Extent3d {
                            width: surface.width(),
                            height: surface.height(),
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::R8Unorm,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    },
                    wgpu::util::TextureDataOrder::LayerMajor,
                    scalar_samples,
                );
                Ok(CachedScalarSurface::new(
                    texture,
                    surface.content_revision(),
                ))
            }) {
            Ok(handle) => {
                if handle.content_revision.get() != surface.content_revision() {
                    self.refresh_scalar_surface(&handle, surface);
                }
                Some(handle)
            }
            Err(_) => {
                self.factory.glyph_instances.clear();
                self.failure.get_or_insert(RenderError::BackendFailure);
                None
            }
        }
    }

    fn draw_posed_glyph_run_inner(&mut self, draw: PosedGlyphRunDraw<'_>) {
        let PosedGlyphRunDraw {
            pos,
            glyphs,
            font,
            transform,
            clip,
            color,
            opacity,
            projective,
        } = draw;
        let visible = glyphs
            .ink_bounds(font, *pos, *transform, self.viewport.scale())
            .and_then(|bounds| {
                if projective.is_identity() {
                    bounds.intersect(clip)
                } else {
                    projective
                        .apply_rect(bounds)
                        .map(|quad| Rect::bounding_quad(&quad))
                        .and_then(|bounds| bounds.intersect(clip))
                }
            });
        if visible.is_none() {
            return;
        }
        let requested_size = font.size.max(1);
        let output_ppem = crate::render::font::output_ppem(
            requested_size,
            self.viewport.scale() * transform.raster_scale(),
        );
        self.draw_glyph_quads(
            glyphs.glyphs(),
            font,
            output_ppem,
            clip,
            color,
            opacity,
            projective,
            |index, _, raster, region| {
                let frame = glyphs.frames().get(index)?;
                let quad = raster.posed_quad(*pos, *frame, requested_size, *transform)?;
                debug_assert_eq!(raster.region, Some(region));
                Some((quad.rect, quad.transform))
            },
        );
    }

    fn submit_glyph_batch(
        &mut self,
        batch: GlyphBatch,
        scissor: [u32; 4],
        color: &Color,
        opa: u8,
        projective: Transform3D,
    ) {
        if self.factory.glyph_instances.is_empty() {
            return;
        }
        let glyph_count = self.factory.glyph_instances.len();
        let coalesce_key = GlyphCoalesceKey {
            batch: batch.key,
            scissor,
            color: *color,
            opa,
            projective,
        };

        // Fast path: extend the immediately preceding glyph batch when all
        // shader state, atlas surface, scissor, and uniform values match.
        let can_coalesce = self.factory.frame.as_ref().is_some_and(|frame| {
            frame.last_glyph_coalesce == Some(coalesce_key)
                && frame.glyphs.can_fit(glyph_count)
                && frame
                    .ops
                    .last()
                    .is_some_and(|op| op.vertex_buf == VertexBufRef::GlyphArena)
        });
        if can_coalesce {
            let WgpuRendererFactory {
                frame,
                glyph_instances,
                ..
            } = &mut *self.factory;
            let frame = frame.as_mut().expect("frame initialised for glyph batch");
            if let Some(range) = frame.glyphs.stage(glyph_instances)
                && let Some(last) = frame.ops.last_mut()
                && last.vertex_range.end == range.start
            {
                last.vertex_range.end = range.end;
                last.instance_count += glyph_count as u32;
                glyph_instances.clear();
                return;
            }
            glyph_instances.clear();
            self.failure.get_or_insert(RenderError::BackendFailure);
            return;
        }

        if !self.ensure_pass_capacity(true, 0, glyph_count, 0, 0) {
            self.factory.glyph_instances.clear();
            return;
        }

        let state = self
            .surface
            .device_context()
            .expect("WgpuSurface state missing in glyph batch");
        let WgpuRendererFactory {
            frame,
            cache,
            glyph_instances,
            linear_sampler,
            nearest_sampler,
            ..
        } = &mut *self.factory;
        let frame = frame.as_mut().expect("frame initialised for glyph batch");
        let cache = cache
            .as_mut()
            .expect("PipelineCache must be initialised before glyph batch");
        let handle = batch.handle;

        let uniform = glyph_uniform(*color, opa, batch.key.spread, projective);
        let (Some(offset), Some(vertex_range)) = (
            frame.uniforms.push(&uniform),
            frame.glyphs.stage(glyph_instances),
        ) else {
            glyph_instances.clear();
            self.failure.get_or_insert(RenderError::BackendFailure);
            return;
        };

        let (sampler, slot) = match batch.key.sampling {
            GlyphSampling::Linear => (
                linear_sampler
                    .as_ref()
                    .expect("linear sampler must be initialised before glyph batch"),
                &handle.linear_bind_group,
            ),
            GlyphSampling::Nearest => (
                nearest_sampler
                    .as_ref()
                    .expect("nearest sampler must be initialised before glyph batch"),
                &handle.nearest_bind_group,
            ),
        };
        let bind_group = slot
            .get_or_init(|| {
                state.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("mirui-glyph-bind-group"),
                    layout: &cache.glyph_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: frame.viewport_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &frame.uniforms.buffer,
                                offset: 0,
                                size: core::num::NonZeroU64::new(
                                    core::mem::size_of::<GlyphUniform>() as u64,
                                ),
                            }),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&handle.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::Sampler(sampler),
                        },
                    ],
                })
            })
            .clone();

        let key = frame
            .target()
            .pipeline_key(batch.key.shader, CompositeMode::SourceOver);
        let pipeline = cache.get_or_build(&state.device, key);
        frame.ops.push(DrawOp {
            #[cfg(all(feature = "sync", not(target_arch = "wasm32")))]
            _native_source: None,
            pipeline_key: key,
            pipeline,
            bind_group: BindGroupRef::Owned(bind_group),
            vertex_buf: VertexBufRef::GlyphArena,
            vertex_range,
            index_buf: IndexBufRef::None,
            index_range: 0..0,
            index_format: wgpu::IndexFormat::Uint16,
            count: 6,
            instance_count: glyph_count as u32,
            scissor,
            dynamic_offset: Some(offset),
        });
        frame.last_glyph_coalesce = Some(coalesce_key);
        glyph_instances.clear();
    }
}

fn append_glyph_instance(
    instances: &mut alloc::vec::Vec<GlyphInstance>,
    rect: Rect,
    region: mirx::image::Region,
    surface: crate::render::font::GlyphSurface<'_>,
    transform: &crate::types::Transform,
) {
    let points = transform.apply_rect(rect);
    let width = surface.width() as f32;
    let height = surface.height() as f32;
    let x0 = region.x() as f32 / width;
    let y0 = region.y() as f32 / height;
    let x1 = region.x().saturating_add(region.width()) as f32 / width;
    let y1 = region.y().saturating_add(region.height()) as f32 / height;
    let origin = [points[0].x.to_f32(), points[0].y.to_f32()];
    instances.push(GlyphInstance {
        origin,
        axis_x: [
            points[1].x.to_f32() - origin[0],
            points[1].y.to_f32() - origin[1],
        ],
        axis_y: [
            points[3].x.to_f32() - origin[0],
            points[3].y.to_f32() - origin[1],
        ],
        uv_bounds: [x0, y0, x1, y1],
    });
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/wgpu/mod/route_tests.rs"]
mod route_tests;

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/wgpu/mod/blit_tests.rs"]
mod blit_tests;

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/wgpu/mod/glyph_tests.rs"]
mod glyph_tests;

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/wgpu/mod/bench_and_parity_tests.rs"]
mod bench_and_parity_tests;

impl<B: WgpuTarget> WgpuRenderer<'_, B> {
    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        request.validate_projection()?;
        request.validate_texture()?;
        request.validate_write_boundary(self.viewport)?;
        if let Some(plan) = self.non_native_fallback_plan(request)? {
            return Ok(RenderRoute::ExactFallback(plan.region()));
        }
        if let DrawCommand::ApplyBlur { alpha, region } = request.command {
            if !request.projective.is_identity() {
                return Err(RenderError::Unsupported(RenderFeature::ProjectiveGeometry));
            }
            if *alpha <= Fixed::ZERO || *alpha >= Fixed::ONE {
                return Ok(RenderRoute::Native);
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = region;
                return Err(RenderError::Unsupported(RenderFeature::Readback));
            }
            #[cfg(not(target_arch = "wasm32"))]
            return RenderRoute::target_readback(
                self.physical_clip_rect(region),
                self.factory.target_edit_budget_bytes,
                PlaneRequirements::CPU,
            );
        }
        let route = Self::classify_request(request)?;
        if !request.projective.is_identity() {
            self.preflight_projective(request.command, &request.clip, &request.projective)
                .map_err(RenderError::from)?;
        }
        Ok(route)
    }

    fn submit_routed(
        &mut self,
        request: &DrawRequest<'_, '_>,
        route: RenderRoute,
        source: Option<&crate::render::texture::TextureRegion<'_>>,
    ) -> Result<(), RenderError> {
        let saved = self.physical_clip;
        request.validate_write_boundary(self.viewport)?;
        self.physical_clip = request.physical_clip;
        let result = request
            .clip_route(route)
            .and_then(|route| self.submit_clipped(request, route, source));
        self.physical_clip = saved;
        result
    }

    fn submit_clipped(
        &mut self,
        request: &DrawRequest<'_, '_>,
        route: RenderRoute,
        source: Option<&crate::render::texture::TextureRegion<'_>>,
    ) -> Result<(), RenderError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        request.validate_projection()?;
        request.validate_texture()?;
        if self.needs_non_native_fallback(request)? {
            let RenderRoute::ExactFallback(region) = route else {
                return Err(RenderError::InvalidGeometry);
            };
            let capacity_bytes = self
                .factory
                .target_edit_budget_bytes
                .ok_or(RenderError::MissingWorkspace)?;
            if region.required_bytes() > capacity_bytes {
                return Err(RenderError::InsufficientWorkspace {
                    required_bytes: region.required_bytes(),
                    capacity_bytes,
                });
            }
            let plan =
                ProjectiveFallbackPlan::from_region(region, self.viewport, PlaneRequirements::CPU)
                    .map_err(RenderError::from)?;
            if plan.required_bytes() == 0 {
                return Ok(());
            }
            if !self.begin_frame() {
                return Err(RenderError::BackendFailure);
            }
            #[cfg(not(target_arch = "wasm32"))]
            return self.draw_composite_fallback(plan, request);
            #[cfg(target_arch = "wasm32")]
            return Err(RenderError::Unsupported(RenderFeature::Readback));
        }
        if let DrawCommand::ApplyBlur { alpha, region } = request.command {
            if *alpha <= Fixed::ZERO
                || *alpha >= Fixed::ONE
                || self.physical_clip_rect(region).is_none()
            {
                return Ok(());
            }
            if !self.begin_frame() {
                return Err(RenderError::BackendFailure);
            }
            return self.blur_target_region(*alpha, region);
        }
        if route != RenderRoute::Native {
            return Err(RenderError::InvalidGeometry);
        }
        Self::classify_request(request)?;
        if !self.begin_frame() {
            return Err(RenderError::BackendFailure);
        }
        if request.projective.is_identity() {
            self.draw(request.command, &request.clip, source);
            return if let Some(error) = self.failure {
                Err(error)
            } else {
                Ok(())
            };
        }
        let result = self.draw_projective_validated(
            request.command,
            &request.clip,
            &request.projective,
            source,
        );
        match self.failure {
            Some(error) => Err(error),
            None => result.map_err(RenderError::from),
        }
    }

    fn output_scale(&self) -> Fixed {
        self.viewport.scale()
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
        use crate::types::TransformClass;

        // Explicit leaf quads short-circuit before affine dispatch.
        match cmd {
            DrawCommand::PushClip { .. } | DrawCommand::PopClip | DrawCommand::ApplyBlur { .. } => {
            }
            DrawCommand::Fill {
                area,
                quad: Some(q),
                color,
                radius,
                opa,
                ..
            } => {
                self.fill_quad_inner(area, q, *radius, clip, color, *opa);
                return;
            }
            DrawCommand::Border {
                area,
                quad: Some(q),
                width,
                radius,
                color,
                opa,
                ..
            } => {
                self.stroke_quad_inner(area, q, *width, *radius, clip, color, *opa);
                return;
            }
            DrawCommand::Blit {
                quad: Some(q),
                texture,
                src_rect,
                opa,
                radius,
                composite,
                size,
                ..
            } => {
                let resolved = texture.resolve_src_rect(*src_rect);
                self.blit_quad_inner(
                    texture,
                    &resolved,
                    q,
                    BlitMask {
                        size: *size,
                        radius: *radius,
                    },
                    clip,
                    *opa,
                    *composite,
                    source,
                );
                return;
            }
            DrawCommand::FillPath {
                path,
                transform,
                paint,
                opa,
                fill_rule,
                ..
            } if !matches!(
                transform.classify(),
                TransformClass::Identity | TransformClass::Translate
            ) =>
            {
                self.fill_path_transformed_inner(path, clip, transform, paint, *opa, *fill_rule);
                return;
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
                let color = paint_color(paint);
                self.stroke_path_styled_inner(
                    path,
                    clip,
                    Some(transform),
                    StrokeSpec {
                        width: *width,
                        cap: *line_cap,
                        join: *line_join,
                        miter_limit: *miter_limit,
                        dash,
                        dash_scale: Fixed::ONE,
                    },
                    &color,
                    *opa,
                );
                return;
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
                self.draw_glyph_run_inner(GlyphRunDraw {
                    pos,
                    glyphs,
                    font,
                    transform,
                    clip,
                    color,
                    opacity: style.effective_opa(*opa),
                    projective: Transform3D::IDENTITY,
                });
                if !style.is_plain() {
                    let is_affine = !matches!(
                        transform.classify(),
                        TransformClass::Identity | TransformClass::Translate
                    );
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
                                if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
                                    return;
                                }
                                let cmd = DrawCommand::Fill {
                                    area: rect,
                                    transform: *transform,
                                    quad: is_affine.then(|| transform.apply_rect(rect)),
                                    color,
                                    radius: Fixed::ZERO,
                                    opa,
                                };
                                self.draw(&cmd, clip, None);
                            }
                            crate::render::text_style::GlyphDecoration::Line {
                                p1,
                                p2,
                                width,
                                color,
                                opa,
                            } => {
                                let cmds = [PathCmd::MoveTo(p1), PathCmd::LineTo(p2)];
                                self.stroke_commands_styled_inner(
                                    &cmds,
                                    clip,
                                    Some(transform),
                                    StrokeSpec {
                                        width,
                                        cap: crate::render::raster::LineCap::Butt,
                                        join: crate::render::raster::LineJoin::Miter,
                                        miter_limit: Fixed::from_int(4),
                                        dash: &[],
                                        dash_scale: Fixed::ONE,
                                    },
                                    &color,
                                    opa,
                                );
                            }
                        },
                    );
                }
                return;
            }
            DrawCommand::Line {
                p1,
                p2,
                transform,
                width,
                color,
                opa,
            } => {
                let cmds = [PathCmd::MoveTo(*p1), PathCmd::LineTo(*p2)];
                self.stroke_commands_styled_inner(
                    &cmds,
                    clip,
                    Some(transform),
                    StrokeSpec {
                        width: *width,
                        cap: crate::render::raster::LineCap::Butt,
                        join: crate::render::raster::LineJoin::Miter,
                        miter_limit: Fixed::from_int(4),
                        dash: &[],
                        dash_scale: Fixed::ONE,
                    },
                    color,
                    *opa,
                );
                return;
            }
            DrawCommand::Arc {
                center,
                transform,
                radius,
                start_angle,
                end_angle,
                width,
                color,
                opa,
            } => {
                let path = Path::arc(*center, *radius, *start_angle, *end_angle);
                self.stroke_commands_styled_inner(
                    path.commands(),
                    clip,
                    Some(transform),
                    StrokeSpec {
                        width: *width,
                        cap: crate::render::raster::LineCap::Butt,
                        join: crate::render::raster::LineJoin::Miter,
                        miter_limit: Fixed::from_int(4),
                        dash: &[],
                        dash_scale: Fixed::ONE,
                    },
                    color,
                    *opa,
                );
                return;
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
                self.draw_posed_glyph_run_inner(PosedGlyphRunDraw {
                    pos,
                    glyphs: *glyphs,
                    font,
                    transform,
                    clip,
                    color,
                    opacity: style.effective_opa(*opa),
                    projective: Transform3D::IDENTITY,
                });
                return;
            }
            _ => {}
        }

        let tf = cmd.transform();
        let (tx, ty) = match tf.classify() {
            TransformClass::Identity => (Fixed::ZERO, Fixed::ZERO),
            TransformClass::Translate => (tf.tx, tf.ty),
            other => unimplemented!(
                "wgpu backend: transform class {:?} not yet handled — render_system should pre-project to a quad",
                other
            ),
        };

        match cmd {
            DrawCommand::PushClip { .. } | DrawCommand::PopClip | DrawCommand::ApplyBlur { .. } => {
            }
            DrawCommand::Fill {
                area,
                color,
                radius,
                opa,
                ..
            } => {
                let area = offset_rect(area, tx, ty);
                self.fill_rect_inner(&area, clip, color, *radius, *opa);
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
                let pos = offset_point(pos, tx, ty);
                self.blit_inner(
                    texture, &src_rect, pos, *size, clip, *opa, *radius, *composite, source,
                );
            }
            DrawCommand::Border {
                area,
                width,
                radius,
                color,
                opa,
                ..
            } => {
                let area = offset_rect(area, tx, ty);
                self.stroke_rect_inner(&area, *width, *radius, clip, color, *opa);
            }
            DrawCommand::Line { .. } | DrawCommand::Arc { .. } => {
                unreachable!("line and arc return before transform dispatch")
            }
            DrawCommand::FillPath {
                path,
                paint,
                opa,
                fill_rule,
                ..
            } => {
                if tx == Fixed::ZERO && ty == Fixed::ZERO {
                    self.fill_path_inner(path, clip, paint, *opa, *fill_rule);
                } else {
                    let translate = crate::types::Transform::translate(tx, ty);
                    self.fill_path_transformed_inner(
                        path, clip, &translate, paint, *opa, *fill_rule,
                    );
                }
            }
            DrawCommand::StrokePath { .. } => unreachable!("stroke path returns before dispatch"),
            DrawCommand::GlyphRun { .. } | DrawCommand::PosedGlyphRun { .. } => {
                unreachable!("glyph runs return before transform dispatch")
            }
        }
    }

    fn preflight_projective(
        &self,
        command: &DrawCommand,
        _clip: &Rect,
        projective: &Transform3D,
    ) -> Result<(), crate::render::ProjectiveDrawError> {
        use crate::render::ProjectiveDrawError;

        if projective.is_identity() {
            return Ok(());
        }
        let logical = projective.compose(&Transform3D::from_affine(command.transform()));
        if logical.inverse().is_none() {
            return Err(ProjectiveDrawError::InvalidProjection);
        }
        let supported = matches!(
            command,
            DrawCommand::Fill { .. }
                | DrawCommand::Border { .. }
                | DrawCommand::Blit { .. }
                | DrawCommand::GlyphRun { .. }
                | DrawCommand::PosedGlyphRun { .. }
        );
        if !supported {
            return Err(ProjectiveDrawError::Unsupported);
        }
        let valid_geometry = match command {
            DrawCommand::Fill { area, .. } | DrawCommand::Border { area, .. } => logical
                .apply_rect(*area)
                .is_some_and(|quad| quad_projection_valid(area.w, area.h, &quad)),
            DrawCommand::Blit {
                pos,
                size,
                texture,
                src_rect,
                ..
            } => {
                let src = texture.resolve_src_rect(*src_rect);
                logical
                    .apply_rect(Rect::new(pos.x, pos.y, size.x, size.y))
                    .is_some_and(|quad| quad_projection_valid(src.w, src.h, &quad))
            }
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
                let output_ppem = crate::render::font::output_ppem(
                    font.size.max(1),
                    self.viewport.scale() * transform.raster_scale(),
                );
                font.glyph_run_ink_bounds(glyphs, *pos, *transform, output_ppem)
                    .is_none_or(|bounds| projective.apply_rect(bounds).is_some())
            }
            DrawCommand::Line { .. }
            | DrawCommand::Arc { .. }
            | DrawCommand::FillPath { .. }
            | DrawCommand::StrokePath { .. }
            | DrawCommand::PushClip { .. }
            | DrawCommand::PopClip
            | DrawCommand::ApplyBlur { .. } => true,
        };
        if !valid_geometry {
            return Err(ProjectiveDrawError::InvalidProjection);
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), RenderError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        self.flush_ops()
    }

    fn supports_offscreen(&self) -> bool {
        true
    }

    fn offscreen_format(&self) -> Option<crate::render::texture::ColorFormat> {
        Some(crate::render::texture::ColorFormat::RGBA8888)
    }

    fn prepare_readback(&mut self, _src: &Rect) -> Result<(), RenderError> {
        self.flush()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn sample_target_region(
        &self,
        src: &Rect,
    ) -> Result<Option<crate::render::texture::Texture<'static>>, RenderError> {
        let Some(phys) = self.physical_clip_rect(src) else {
            return Ok(None);
        };
        let frame = self
            .factory
            .frame
            .as_ref()
            .ok_or(RenderError::BackendFailure)?;
        let target = frame.target.as_ref().ok_or(RenderError::BackendFailure)?;
        let state = self
            .surface
            .device_context()
            .ok_or(RenderError::BackendFailure)?;
        state.check()?;
        self.factory
            .readback
            .try_borrow_mut()
            .map_err(|_| RenderError::InvalidScope)?
            .read(&state.device, &state.queue, target.texture(), phys)
            .map(Some)
    }

    #[cfg(target_arch = "wasm32")]
    fn sample_target_region(
        &self,
        _src: &Rect,
    ) -> Result<Option<crate::render::texture::Texture<'static>>, RenderError> {
        Err(RenderError::Unsupported(RenderFeature::Readback))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn read_target_region(
        &self,
        src: &Rect,
        dst: &mut crate::render::texture::Texture,
    ) -> Result<(), RenderError> {
        let Some(phys) = self.physical_clip_rect(src) else {
            return Ok(());
        };
        let Some(frame) = self.factory.frame.as_ref() else {
            return Err(RenderError::BackendFailure);
        };
        let target = frame.target.as_ref().ok_or(RenderError::BackendFailure)?;
        let Some(state) = self.surface.device_context() else {
            return Err(RenderError::BackendFailure);
        };
        state.check()?;
        let (x, y, _, _) = self.viewport.rect_to_physical_pixel_bounds(*src);
        crate::render::renderer::with_rgba8_readback(phys, (x, y), dst, |area, pixels| {
            self.factory
                .readback
                .try_borrow_mut()
                .map_err(|_| RenderError::InvalidScope)?
                .read_into(&state.device, &state.queue, target.texture(), area, pixels)
        })
    }

    #[cfg(target_arch = "wasm32")]
    fn read_target_region(
        &self,
        _src: &Rect,
        _dst: &mut crate::render::texture::Texture,
    ) -> Result<(), RenderError> {
        Err(RenderError::Unsupported(RenderFeature::Readback))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn modify_target_region(
        &mut self,
        src: &Rect,
        f: &mut dyn FnMut(&mut crate::render::texture::Texture) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        let Some(phys) = self.physical_clip_rect(src) else {
            return Ok(false);
        };
        self.edit_region(FallbackRegion::rgba8(phys, PlaneRequirements::CPU)?, f)?;
        Ok(true)
    }

    #[cfg(target_arch = "wasm32")]
    fn modify_target_region(
        &mut self,
        _src: &Rect,
        _f: &mut dyn FnMut(&mut crate::render::texture::Texture) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        Err(RenderError::Unsupported(RenderFeature::Readback))
    }
}

impl<B: WgpuTarget> Renderer for WgpuRenderer<'_, B> {
    #[cfg(not(target_arch = "wasm32"))]
    type TargetState = target::TargetState;
    #[cfg(target_arch = "wasm32")]
    type TargetState = ();

    #[cfg(not(target_arch = "wasm32"))]
    fn plan_target(
        &self,
        layout: crate::render::PlaneLayout,
    ) -> Result<Option<crate::render::TargetPlan>, RenderError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        let state = self
            .surface
            .device_context()
            .ok_or(RenderError::BackendFailure)?;
        let plan = target::plan(state, self.surface.target_samples(), layout)?;
        match self.factory.check_target_edit(layout.required_bytes()) {
            Ok(_) => Ok(plan),
            Err(RenderError::MissingWorkspace | RenderError::InsufficientWorkspace { .. }) => {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn can_reuse_target(
        &self,
        target: &dyn crate::render::BackendTarget,
        plan: &crate::render::TargetPlan,
    ) -> Result<bool, RenderError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        let state = self
            .surface
            .device_context()
            .ok_or(RenderError::BackendFailure)?;
        target::can_reuse(state, self.surface.target_samples(), target, plan)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn create_target(
        &mut self,
        plan: &crate::render::TargetPlan,
    ) -> Result<alloc::boxed::Box<dyn crate::render::BackendTarget>, RenderError> {
        let state = self
            .surface
            .device_context()
            .ok_or(RenderError::BackendFailure)?;
        target::create(state, self.surface.target_samples(), plan)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn bind_target(
        &mut self,
        target: &mut dyn crate::render::BackendTarget,
        viewport: Viewport,
        update: crate::render::TargetUpdate,
        _workspace: &mut [u8],
    ) -> Result<Self::TargetState, RenderError> {
        self.bind_native_target(target, viewport, update)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn restore_target(
        &mut self,
        state: Self::TargetState,
        completed: bool,
    ) -> Result<(), RenderError> {
        self.restore_native_target(state, completed)
    }

    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        WgpuRenderer::route(self, request)
    }

    fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
        let request = &draw.request();
        if draw.output_scale() != self.viewport.scale() {
            return Err(RenderError::InvalidScope);
        }
        let region = draw.texture_region().map(|source| source.region());
        if region.is_some_and(|area| area.is_empty()) {
            return Ok(());
        }
        let result =
            WgpuRenderer::submit_routed(self, request, draw.route(), draw.texture_region());
        if let Err(error) = result {
            self.failure.get_or_insert(error);
        }
        result
    }

    fn prepare<'data>(
        &mut self,
        request: DrawRequest<'_, 'data>,
        route: RenderRoute,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<Result<crate::render::PreparedDraw<'data>, RenderError>> {
        let result = (|| {
            if let DrawCommand::Blit { texture, .. } = request.command
                && route == RenderRoute::Native
            {
                let state = self
                    .surface
                    .device_context()
                    .ok_or(RenderError::SurfaceUnavailable)?;
                if texture_pool::can_sample(state, texture)? {
                    return core::task::Poll::Ready(crate::render::PreparedDraw::native(
                        request,
                        route,
                        self.viewport.scale(),
                    ));
                }
            }
            if route == RenderRoute::Native {
                crate::render::PreparedDraw::poll_upload(request, route, self.viewport.scale(), cx)
            } else {
                crate::render::PreparedDraw::poll_complete(
                    request,
                    route,
                    self.viewport.scale(),
                    cx,
                )
            }
        })();
        if let core::task::Poll::Ready(Err(error)) = result {
            self.failure.get_or_insert(error);
        }
        result
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        WgpuRenderer::flush(self)
    }

    fn output_scale(&self) -> Fixed {
        WgpuRenderer::output_scale(self)
    }

    fn plan_scope(&self, bounds: &Rect) -> Result<FallbackRegion, RenderError> {
        FallbackRegion::from_logical_bounds(
            *bounds,
            self.viewport,
            self.factory.target_edit_budget_bytes,
        )
    }

    fn supports_offscreen(&self) -> bool {
        WgpuRenderer::supports_offscreen(self)
    }

    fn offscreen_format(&self) -> Option<crate::render::texture::ColorFormat> {
        WgpuRenderer::offscreen_format(self)
    }

    fn prepare_readback(&mut self, src: &Rect) -> Result<(), RenderError> {
        WgpuRenderer::prepare_readback(self, src)
    }

    fn sample_target_region(&self, src: &Rect) -> Result<Option<Texture<'static>>, RenderError> {
        WgpuRenderer::sample_target_region(self, src)
    }

    fn read_target_region(&self, src: &Rect, dst: &mut Texture) -> Result<(), RenderError> {
        WgpuRenderer::read_target_region(self, src, dst)
    }

    fn modify_target_region(
        &mut self,
        src: &Rect,
        f: &mut dyn FnMut(&mut Texture) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        let result = WgpuRenderer::modify_target_region(self, src, f);
        if let Err(error) = result {
            self.failure.get_or_insert(error);
        }
        result
    }
}

impl<B: WgpuTarget> Canvas for WgpuRenderer<'_, B> {
    fn fill_rect(&mut self, area: &Rect, clip: &Rect, color: &Color, radius: Fixed, opa: u8) {
        self.fill_rect_inner(area, clip, color, radius, opa);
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
        self.stroke_rect_inner(area, width, radius, clip, color, opa);
    }

    fn fill_path(
        &mut self,
        path: &Path,
        clip: &Rect,
        paint: &Paint,
        opa: u8,
        fill_rule: crate::render::raster::FillRule,
    ) {
        self.fill_path_inner(path, clip, paint, opa, fill_rule);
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
        let color = paint_color(paint);
        self.stroke_path_styled_inner(
            path,
            clip,
            None,
            StrokeSpec {
                width,
                cap,
                join,
                miter_limit,
                dash,
                dash_scale: Fixed::ONE,
            },
            &color,
            opa,
        );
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
        if area.is_empty() || !self.begin_frame() {
            return;
        }
        let target = self
            .factory
            .frame
            .as_ref()
            .expect("frame initialized")
            .target();
        let bounds = PhysicalRect::from_size(
            target.texture().width().min(u32::from(u16::MAX)) as u16,
            target.texture().height().min(u32::from(u16::MAX)) as u16,
        );
        let Some(area) = area.intersection(bounds) else {
            return;
        };
        let scale = self.viewport.scale().to_f32();
        let instance = RectInstance {
            pos: [0.0; 2],
            size: [
                f32::from(bounds.width()) / scale,
                f32::from(bounds.height()) / scale,
            ],
            color: [
                f32::from(color.r) / 255.0,
                f32::from(color.g) / 255.0,
                f32::from(color.b) / 255.0,
                f32::from(color.a) / 255.0,
            ],
            radius_stroke: [0.0; 4],
        };
        self.submit_rect_instance(
            instance,
            [
                u32::from(area.x()),
                u32::from(area.y()),
                u32::from(area.width()),
                u32::from(area.height()),
            ],
            ShaderKind::FillReplace,
        );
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
            transform: &crate::types::Transform::IDENTITY,
            clip,
            color,
            opacity: opa,
            projective: Transform3D::IDENTITY,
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
            glyphs,
            font,
            transform: &Transform::IDENTITY,
            clip,
            color,
            opacity: opa,
            projective: Transform3D::IDENTITY,
        });
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        Renderer::flush(self)
    }
}
