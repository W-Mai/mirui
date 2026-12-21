#![allow(dead_code, unused_imports)]

extern crate std;

mirui_test_support::install_tracking_allocator!();

pub(crate) use mirui_test_support::alloc_track::{
    failing_allocations_after, tracked_allocations, tracked_stats, tracked_storage,
};

#[cfg(not(feature = "sync"))]
pub(crate) use mirui_test_support::sync_cells::local as source_cells;
#[cfg(feature = "sync")]
pub(crate) use mirui_test_support::sync_cells::sync as source_cells;

#[cfg(feature = "gallery")]
pub(crate) fn physical_key(
    position: crate::input::event::input::PhysicalKey,
) -> crate::input::event::input::Key {
    crate::input::event::input::Key {
        physical: Some(position),
        code: crate::input::event::input::KEY_UNKNOWN,
        pressed: true,
        modifiers: Some(Default::default()),
        repeat: Some(false),
    }
}

/// Minimal no-op [`crate::render::renderer::Renderer`] for unit tests that only
/// verify scene construction, routing, or control flow without rasterizing.
pub(crate) struct StubRenderer {
    pub(crate) route: crate::render::renderer::RenderRoute,
    pub(crate) flushes: usize,
    pub(crate) submits: usize,
    pub(crate) fail_flush: Option<crate::render::renderer::RenderError>,
}

impl Default for StubRenderer {
    fn default() -> Self {
        Self::native()
    }
}

impl StubRenderer {
    pub(crate) fn native() -> Self {
        Self {
            route: crate::render::renderer::RenderRoute::Native,
            flushes: 0,
            submits: 0,
            fail_flush: None,
        }
    }
}

impl crate::render::renderer::Renderer for StubRenderer {
    type TargetState = ();

    fn route(
        &self,
        _req: &crate::render::renderer::DrawRequest<'_, '_>,
    ) -> Result<crate::render::renderer::RenderRoute, crate::render::renderer::RenderError> {
        Ok(self.route)
    }

    fn submit(
        &mut self,
        _draw: &crate::render::PreparedDraw<'_>,
    ) -> Result<(), crate::render::renderer::RenderError> {
        self.submits += 1;
        Ok(())
    }

    fn flush(&mut self) -> Result<(), crate::render::renderer::RenderError> {
        self.flushes += 1;
        if let Some(err) = self.fail_flush {
            return Err(err);
        }
        Ok(())
    }
}

/// Lightweight command summary recorded by [`RecordingRenderer`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RecordedDraw {
    pub(crate) kind: &'static str,
    pub(crate) clip: crate::types::Rect,
    pub(crate) physical_clip: Option<crate::types::PhysicalRect>,
    pub(crate) color: Option<crate::types::Color>,
}

/// Recording [`crate::render::renderer::Renderer`] that captures high-level
/// draw metadata across unit tests without allocating a framebuffer.
#[derive(Default)]
pub(crate) struct RecordingRenderer {
    pub(crate) draws: alloc::vec::Vec<RecordedDraw>,
    pub(crate) flushes: usize,
}

impl RecordingRenderer {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn clear_records(&mut self) {
        self.draws.clear();
        self.flushes = 0;
    }
}

impl crate::render::renderer::Renderer for RecordingRenderer {
    type TargetState = ();

    fn route(
        &self,
        _req: &crate::render::renderer::DrawRequest<'_, '_>,
    ) -> Result<crate::render::renderer::RenderRoute, crate::render::renderer::RenderError> {
        Ok(crate::render::renderer::RenderRoute::Native)
    }

    fn submit(
        &mut self,
        draw: &crate::render::PreparedDraw<'_>,
    ) -> Result<(), crate::render::renderer::RenderError> {
        use crate::render::command::DrawCommand;
        let req = draw.request();
        let (kind, color) = match req.command {
            DrawCommand::Fill { color, .. } => ("fill", Some(*color)),
            DrawCommand::Border { color, .. } => ("border", Some(*color)),
            DrawCommand::GlyphRun { color, .. } => ("glyph_run", Some(*color)),
            DrawCommand::PosedGlyphRun { color, .. } => ("posed_glyph_run", Some(*color)),
            DrawCommand::Line { color, .. } => ("line", Some(*color)),
            DrawCommand::Arc { color, .. } => ("arc", Some(*color)),
            DrawCommand::Blit { .. } => ("blit", None),
            DrawCommand::FillPath { .. } => ("fill_path", None),
            DrawCommand::StrokePath { .. } => ("stroke_path", None),
            DrawCommand::PushClip { .. } => ("push_clip", None),
            DrawCommand::PopClip => ("pop_clip", None),
            DrawCommand::ApplyBlur { .. } => ("apply_blur", None),
        };
        self.draws.push(RecordedDraw {
            kind,
            clip: req.clip,
            physical_clip: req.physical_clip,
            color,
        });
        Ok(())
    }

    fn flush(&mut self) -> Result<(), crate::render::renderer::RenderError> {
        self.flushes += 1;
        Ok(())
    }
}

/// Owned software rasterizer fixture eliminating repeated `SwRenderer::new(Texture::owned(..))`
/// boilerplate in unit tests.
pub(crate) struct SwCanvasFixture {
    pub(crate) renderer: crate::render::backends::sw::SwRenderer<'static>,
}

impl SwCanvasFixture {
    pub(crate) fn rgba(width: u16, height: u16) -> Self {
        Self::new(width, height, crate::render::texture::ColorFormat::RGBA8888)
    }

    pub(crate) fn new(
        width: u16,
        height: u16,
        format: crate::render::texture::ColorFormat,
    ) -> Self {
        let texture = crate::render::texture::Texture::owned(width, height, format)
            .expect("valid test texture");
        Self {
            renderer: crate::render::backends::sw::SwRenderer::new(texture),
        }
    }

    pub(crate) fn pixel(&self, x: u16, y: u16) -> crate::types::Color {
        self.renderer
            .target
            .pixels()
            .expect("readable target")
            .expect("host pixel access")
            .get_pixel(i32::from(x), i32::from(y))
    }
}

/// Shared headless `wgpu` adapter + device fixture for GPU unit tests.
#[cfg(feature = "wgpu")]
pub(crate) struct WgpuTestContext {
    pub(crate) instance: wgpu::Instance,
    pub(crate) adapter: wgpu::Adapter,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
}

#[cfg(feature = "wgpu")]
impl WgpuTestContext {
    pub(crate) fn try_default(skip_label: &str) -> Option<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else {
            std::eprintln!("SKIP {skip_label}: no GPU adapter");
            return None;
        };
        let Ok((device, queue)) = pollster::block_on(adapter.request_device(&Default::default()))
        else {
            std::eprintln!("SKIP {skip_label}: device request failed");
            return None;
        };
        Some(Self {
            instance,
            adapter,
            device,
            queue,
        })
    }

    pub(crate) fn try_low_power(device_label: &'static str, skip_label: &str) -> Option<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Ok(adapter) =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: false,
            }))
        else {
            std::eprintln!("SKIP {skip_label}: no GPU adapter");
            return None;
        };
        let Ok((device, queue)) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some(device_label),
                required_features: wgpu::Features::empty(),
                required_limits:
                    wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
                ..Default::default()
            }))
        else {
            std::eprintln!("SKIP {skip_label}: device request failed");
            return None;
        };
        Some(Self {
            instance,
            adapter,
            device,
            queue,
        })
    }

    pub(crate) fn into_device_context(
        self,
    ) -> alloc::sync::Arc<crate::render::backends::wgpu::WgpuDeviceContext> {
        crate::render::backends::wgpu::WgpuDeviceContext::new(
            self.instance,
            self.adapter,
            self.device,
            self.queue,
        )
    }
}
