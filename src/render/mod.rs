pub mod backends;
pub mod band;
pub(crate) mod budget;
pub mod canvas;
pub mod command;
pub mod engine;
pub mod factory;
pub mod font;
pub mod frames;
pub mod glyph_run;
pub(crate) mod math;
pub mod membrane;
pub mod mirx;
pub mod mirx_convert;
pub mod paint;
pub mod painter;
pub mod partial;
pub mod path;
mod prepared;
mod projective_fallback;
pub mod raster;
pub mod renderer;
mod sampling;
pub mod scene;
pub mod scratch;
pub mod target;
pub mod text_style;
pub mod texture;

#[cfg(feature = "sdl-gpu")]
pub use backends::sdl_gpu;
pub use backends::sw;
#[cfg(feature = "tui")]
pub use backends::tui;
#[cfg(all(feature = "web-canvas", target_arch = "wasm32"))]
pub use backends::web_canvas;
#[cfg(feature = "wgpu")]
pub use backends::wgpu;
pub use band::BandStripIter;
pub use canvas::Canvas;
pub use command::{CompositeMode, DrawCommand, ImageMode, NineSlice};
pub use engine::RenderEngine;
pub use factory::{
    ActiveFlush, BandRendererMaker, DefaultRenderer, FramePaintContext, FullFrameFactory,
    PresentError, PresentPhase, PresentTimings, ProjectiveFallbackSurface, RendererFactory,
    SoftwareFactory, SwBandRendererFactory, SwRendererFactory, present_band_frame,
    present_full_frame, snapshot_full_frame,
};
pub use glyph_run::PosedGlyphs;
pub use paint::{GradientStop, GradientUnits, LinearGradient, Paint, RadialGradient, SpreadMode};
pub use prepared::PreparedDraw;
pub use projective_fallback::ProjectiveFallback;
pub use raster::{FillRule, LineCap, LineJoin};
pub use renderer::{
    DrawRequest, FallbackRegion, OverlayKind, ProjectiveDrawError, RenderError, RenderFeature,
    RenderResource, RenderRoute, Renderer, TextRunIdentity,
};
pub use scratch::{AlignedPlane, PlaneError, PlaneLayout, PlaneRequirements};
pub use sw::{NoopBlitter, PixelBlitter, SwBandRenderer, SwQuality, SwRasterizer, SwRenderer};
#[cfg(feature = "perf")]
pub use sw::{PerfCtx, quad_perf};
pub use target::{BackendTarget, TargetAlpha, TargetDescriptor, TargetPlan, TargetUpdate};
pub use text_style::{GlyphStyle, GlyphUnderline, UnderlineStyle};
