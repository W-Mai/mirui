//! Render pipelines and bind-group layouts. One pipeline per
//! shader, format, sample count, and compositing configuration, lazily built and cached.

#![allow(dead_code)]

use bytemuck::{Pod, Zeroable};

use crate::core::cache::{Cache, HasSize, HashLookup, Lru, MaxSize};

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/wgpu/clear_tests.rs"]
mod clear_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShaderKind {
    Fill,
    FillReplace,
    Blit,
    BlitReplace,
    BlitQuad,
    GlyphCoverage,
    GlyphSdf,
    QuadSdf,
    Path,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PipelineKey {
    pub shader: ShaderKind,
    pub format: wgpu::TextureFormat,
    pub samples: u32,
    /// Only meaningful for `ShaderKind::Blit` / `BlitQuad`; other shader
    /// kinds always fold `CompositeMode::SourceOver` in so they share a
    /// single pipeline regardless of what the caller passes.
    pub composite: crate::render::command::CompositeMode,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct ViewportUniform {
    pub size: [f32; 2],
    pub _pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct RectInstance {
    pub pos: [f32; 2],
    pub size: [f32; 2],
    pub color: [f32; 4],
    /// `[radius, stroke_width, 0, 0]`: `stroke_width <= 0` paints a solid fill;
    /// `stroke_width > 0` paints an inward rounded-rect border ring.
    pub radius_stroke: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct BlitUniform {
    pub dst_pos: [f32; 2],
    pub dst_size: [f32; 2],
    pub uv: [f32; 4],
    /// `.x` carries opacity in [0..1]; `.y` carries logical corner radius; `.z` is one for premultiplied sources, zero for straight sources.
    /// The vec4 matches the shader's 16-byte member alignment and 48-byte uniform layout.
    pub alpha: [f32; 4],
}

pub const PATH_GRADIENT_STOP_CAPACITY: usize = 8;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct PathPaintUniform {
    pub kind_spread_count: [u32; 4],
    pub color: [f32; 4],
    pub inverse_row_0: [f32; 4],
    pub inverse_row_1: [f32; 4],
    pub geometry_0: [f32; 4],
    pub geometry_1: [f32; 4],
    pub stop_offsets_0: [f32; 4],
    pub stop_offsets_1: [f32; 4],
    pub stop_colors: [[f32; 4]; PATH_GRADIENT_STOP_CAPACITY],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct GlyphUniform {
    pub color: [f32; 4],
    pub spread_pad: [f32; 4],
    pub projective_row_0: [f32; 4],
    pub projective_row_1: [f32; 4],
    pub projective_row_2: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct GlyphInstance {
    pub origin: [f32; 2],
    pub axis_x: [f32; 2],
    pub axis_y: [f32; 2],
    pub uv_bounds: [f32; 4],
}

/// `uvw = (u/w, v/w, 1/w)`; fragment recovers `uv = uvw.xy / uvw.z`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct BlitQuadVertex {
    pub pos: [f32; 2],
    pub uvw: [f32; 3],
    /// Opacity, logical radius, logical width, logical height.
    pub params: [f32; 4],
    /// One for premultiplied source channels, zero for straight channels.
    pub premultiplied: f32,
    /// Normalized source UV sub-rect `(u0, v0, u_span, v_span)`.
    pub uv_rect: [f32; 4],
}

/// `local_uvw = (lx/w, ly/w, 1/w)` where `(lx, ly)` are widget-local
/// pixels in `[0..size.x, 0..size.y]`; fragment recovers
/// `(lx, ly) = local_uvw.xy / local_uvw.z` for SDF evaluation.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct QuadSdfVertex {
    pub pos: [f32; 2],
    pub local_uvw: [f32; 3],
}

/// 48-byte uniform layout for `QuadSdf` dynamic uniform bindings.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct QuadSdfUniform {
    pub size: [f32; 2],
    pub _pad0: [f32; 2],
    pub color: [f32; 4],
    /// `.x` = corner radius, `.y` = stroke width (0 = fill); `.zw` unused.
    pub radius_stroke: [f32; 4],
}

/// `cache_size = 1` so `Count(PIPELINE_CACHE_LIMIT)` admits every entry
/// without ever picking a victim (`ShaderKind` × `TextureFormat` stays
/// well under the cap).
pub struct CachedPipeline(pub wgpu::RenderPipeline);

impl HasSize for CachedPipeline {
    fn cache_size(&self) -> usize {
        1
    }
}

/// Comfortably above `ShaderKind::COUNT × number-of-swapchain-formats`
/// so eviction never triggers; the cache effectively becomes a
/// `(key) -> pipeline` map with `mirui::core::cache` plumbing for stats.
const PIPELINE_CACHE_LIMIT: usize = 64;

pub struct PipelineCache {
    pub rect_bgl: wgpu::BindGroupLayout,
    pub quad_sdf_bgl: wgpu::BindGroupLayout,
    pub blit_bgl: wgpu::BindGroupLayout,
    pub blit_quad_bgl: wgpu::BindGroupLayout,
    pub glyph_bgl: wgpu::BindGroupLayout,
    pub path_bgl: wgpu::BindGroupLayout,
    pipelines: Cache<PipelineKey, CachedPipeline, Lru, HashLookup<PipelineKey>>,
}

impl PipelineCache {
    pub fn new(device: &wgpu::Device) -> Self {
        // Instanced fill/border only binds the frame viewport uniform;
        // per-rect attributes live in the instanced vertex buffer.
        let rect_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mirui-rect-bgl"),
            entries: &[uniform_entry(0)],
        });

        // binding 0 = viewport (frame-shared, offset 0); binding 1 =
        // per-draw uniform packed into the frame's dynamic uniform arena.
        let quad_sdf_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mirui-quad-sdf-bgl"),
            entries: &[uniform_entry(0), dynamic_uniform_entry(1)],
        });

        let path_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mirui-path-bgl"),
            entries: &[uniform_entry(0), dynamic_uniform_entry(1)],
        });

        let texture_entries = [
            uniform_entry(0),
            dynamic_uniform_entry(1),
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ];
        let blit_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mirui-blit-bgl"),
            entries: &texture_entries,
        });
        let blit_quad_entries = [
            uniform_entry(0),
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ];
        let blit_quad_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mirui-blit-quad-bgl"),
            entries: &blit_quad_entries,
        });
        let glyph_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mirui-glyph-bgl"),
            entries: &texture_entries,
        });

        Self {
            rect_bgl,
            quad_sdf_bgl,
            blit_bgl,
            blit_quad_bgl,
            glyph_bgl,
            path_bgl,
            pipelines: Cache::builder()
                .max_size(MaxSize::Count(PIPELINE_CACHE_LIMIT))
                .build(),
        }
    }

    pub fn get_or_build(
        &mut self,
        device: &wgpu::Device,
        key: PipelineKey,
    ) -> wgpu::RenderPipeline {
        // Split-borrow `self` so `entry` and `bgl` borrow disjoint fields.
        let Self {
            rect_bgl,
            quad_sdf_bgl,
            blit_bgl,
            blit_quad_bgl,
            glyph_bgl,
            path_bgl,
            pipelines,
        } = self;
        let bgl = match key.shader {
            ShaderKind::Fill | ShaderKind::FillReplace => rect_bgl,
            ShaderKind::QuadSdf => quad_sdf_bgl,
            ShaderKind::Blit | ShaderKind::BlitReplace => blit_bgl,
            ShaderKind::BlitQuad => blit_quad_bgl,
            ShaderKind::GlyphCoverage | ShaderKind::GlyphSdf => glyph_bgl,
            ShaderKind::Path => path_bgl,
        };
        let handle = pipelines
            .entry(key)
            .or_insert_with(|| CachedPipeline(build_pipeline(device, bgl, key)));
        handle.0.clone()
    }
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn dynamic_uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: true,
            min_binding_size: None,
        },
        count: None,
    }
}

fn build_pipeline(
    device: &wgpu::Device,
    bgl: &wgpu::BindGroupLayout,
    key: PipelineKey,
) -> wgpu::RenderPipeline {
    let (label, src) = match key.shader {
        ShaderKind::Fill | ShaderKind::FillReplace => {
            ("mirui-fill", include_str!("shader/fill.wgsl"))
        }
        ShaderKind::Blit | ShaderKind::BlitReplace => {
            ("mirui-blit", include_str!("shader/blit.wgsl"))
        }
        ShaderKind::BlitQuad => ("mirui-blit-quad", include_str!("shader/blit_quad.wgsl")),
        ShaderKind::GlyphCoverage => (
            "mirui-glyph-coverage",
            include_str!("shader/glyph_coverage.wgsl"),
        ),
        ShaderKind::GlyphSdf => ("mirui-glyph-sdf", include_str!("shader/glyph_sdf.wgsl")),
        ShaderKind::QuadSdf => ("mirui-quad-sdf", include_str!("shader/quad_sdf.wgsl")),
        ShaderKind::Path => ("mirui-path", include_str!("shader/path.wgsl")),
    };

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(alloc::borrow::Cow::Borrowed(src)),
    });

    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("mirui-pipeline-layout"),
        bind_group_layouts: &[Some(bgl)],
        immediate_size: 0,
    });

    let rect_instance_layout = wgpu::VertexBufferLayout {
        array_stride: core::mem::size_of::<RectInstance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &[
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: core::mem::offset_of!(RectInstance, pos) as u64,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: core::mem::offset_of!(RectInstance, size) as u64,
                shader_location: 1,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: core::mem::offset_of!(RectInstance, color) as u64,
                shader_location: 2,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: core::mem::offset_of!(RectInstance, radius_stroke) as u64,
                shader_location: 3,
            },
        ],
    };
    let path_vertex_layout = wgpu::VertexBufferLayout {
        array_stride: 8,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 0,
            shader_location: 0,
        }],
    };
    let blit_quad_vertex_layout = wgpu::VertexBufferLayout {
        array_stride: core::mem::size_of::<BlitQuadVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: core::mem::offset_of!(BlitQuadVertex, pos) as u64,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: core::mem::offset_of!(BlitQuadVertex, uvw) as u64,
                shader_location: 1,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: core::mem::offset_of!(BlitQuadVertex, params) as u64,
                shader_location: 2,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32,
                offset: core::mem::offset_of!(BlitQuadVertex, premultiplied) as u64,
                shader_location: 3,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: core::mem::offset_of!(BlitQuadVertex, uv_rect) as u64,
                shader_location: 4,
            },
        ],
    };
    let quad_sdf_vertex_layout = wgpu::VertexBufferLayout {
        array_stride: core::mem::size_of::<QuadSdfVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: core::mem::offset_of!(QuadSdfVertex, pos) as u64,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: core::mem::offset_of!(QuadSdfVertex, local_uvw) as u64,
                shader_location: 1,
            },
        ],
    };
    let glyph_instance_layout = wgpu::VertexBufferLayout {
        array_stride: core::mem::size_of::<GlyphInstance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &[
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 8,
                shader_location: 1,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 16,
                shader_location: 2,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 24,
                shader_location: 3,
            },
        ],
    };

    let (vertex_buffers, topology): (&[wgpu::VertexBufferLayout], _) = match key.shader {
        ShaderKind::Fill | ShaderKind::FillReplace => (
            core::slice::from_ref(&rect_instance_layout),
            wgpu::PrimitiveTopology::TriangleStrip,
        ),
        ShaderKind::Blit | ShaderKind::BlitReplace => (&[], wgpu::PrimitiveTopology::TriangleStrip),
        ShaderKind::BlitQuad => (
            core::slice::from_ref(&blit_quad_vertex_layout),
            wgpu::PrimitiveTopology::TriangleList,
        ),
        ShaderKind::QuadSdf => (
            core::slice::from_ref(&quad_sdf_vertex_layout),
            wgpu::PrimitiveTopology::TriangleList,
        ),
        ShaderKind::GlyphCoverage | ShaderKind::GlyphSdf => (
            core::slice::from_ref(&glyph_instance_layout),
            wgpu::PrimitiveTopology::TriangleList,
        ),
        ShaderKind::Path => (
            core::slice::from_ref(&path_vertex_layout),
            wgpu::PrimitiveTopology::TriangleList,
        ),
    };

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: vertex_buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(if key.shader == ShaderKind::FillReplace {
                "fs_replace"
            } else {
                "fs_main"
            }),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: key.format,
                blend: Some(blend_state_for(key.shader, key.composite)),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState {
            count: key.samples,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        multiview_mask: None,
        cache: None,
    })
}

/// Pick a `BlendState` for a given shader + composite mode. Blit-family
/// shaders honour every supported mode; everything else stays on
/// `ALPHA_BLENDING` regardless of the composite argument because they
/// have no alpha-bearing texture sample to fold.
///
/// The fragment shader emits **premultiplied** RGBA, so SourceOver / Add
/// / Screen / Multiply all reduce to standard hardware blend factors and
/// stay bit-exact against the algebraic formula. Darken / Lighten use
/// `BlendOperation::Min` / `Max` with One/One factors: this is exact at
/// `src.a == 1.0` and diverges from `SwRenderer`'s fold-back at lower
/// alpha (notably, `src.a == 0` writes `0` instead of preserving `dst`).
/// Callers that need bit-exact Darken / Lighten at partial alpha should
/// stick to `SwRenderer`. `Difference` panics — WebGPU has no fragment
/// access to `dst`, so the formula needs a separate readback path that
/// the wgpu backend does not host yet.
pub fn blend_state_for(
    shader: ShaderKind,
    composite: crate::render::command::CompositeMode,
) -> wgpu::BlendState {
    use crate::render::command::CompositeMode;
    use wgpu::{BlendComponent, BlendFactor, BlendOperation, BlendState};

    if matches!(shader, ShaderKind::BlitReplace | ShaderKind::FillReplace) {
        return BlendState::REPLACE;
    }
    if !matches!(shader, ShaderKind::Blit | ShaderKind::BlitQuad) {
        return BlendState::ALPHA_BLENDING;
    }

    let color = match composite {
        CompositeMode::SourceOver => BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::OneMinusSrcAlpha,
            operation: BlendOperation::Add,
        },
        CompositeMode::Add => BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        },
        CompositeMode::Screen => BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::OneMinusSrc,
            operation: BlendOperation::Add,
        },
        CompositeMode::Multiply => BlendComponent {
            src_factor: BlendFactor::Dst,
            dst_factor: BlendFactor::OneMinusSrcAlpha,
            operation: BlendOperation::Add,
        },
        CompositeMode::Darken => BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Min,
        },
        CompositeMode::Lighten => BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Max,
        },
        CompositeMode::Difference => panic!(
            "wgpu backend: Difference needs fragment-fetch-dst; use SwRenderer for this composite mode"
        ),
    };

    BlendState {
        color,
        alpha: BlendComponent::OVER,
    }
}

#[allow(dead_code)]
const _: () = {
    // Keep Rust uniform layouts in sync with WGSL structs.
    assert!(core::mem::size_of::<ViewportUniform>() == 16);
    assert!(core::mem::size_of::<RectInstance>() == 48);
    assert!(core::mem::size_of::<BlitUniform>() == 48);
    // Must match `PathPaint` in shader/path.wgsl and one dynamic-uniform slot.
    assert!(core::mem::size_of::<PathPaintUniform>() == 256);
    assert!(core::mem::size_of::<GlyphUniform>() == 80);
    assert!(core::mem::size_of::<GlyphInstance>() == 40);
    // Must match `VertexIn` in shader/blit_quad.wgsl
    // (vec2 + vec3 + vec4 + float + vec4 = 56).
    assert!(core::mem::size_of::<BlitQuadVertex>() == 56);
    assert!(core::mem::size_of::<QuadSdfVertex>() == 20);
    // Must match `QuadSdf` in shader/quad_sdf.wgsl and stay 48 bytes
    // so the fill bind group's binding-1 binding-size covers it.
    assert!(core::mem::size_of::<QuadSdfUniform>() == 48);
};
