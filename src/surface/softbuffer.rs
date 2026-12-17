//! Lightweight CPU-rasterized desktop surface powered by `winit` + `softbuffer`.
//!
//! Requires zero external C libraries (no SDL2, no GPU drivers) while sharing
//! keyboard, pointer, wheel, touch, and IME translation with [`super::wgpu_surface`].

use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::num::NonZeroU32;
use core::time::Duration;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{CursorIcon, Window, WindowId};

use super::winit_input::WinitInputState;
use super::{
    DisplayInfo, FramebufferAccess, InputEvent, RedrawStrategy, Surface, logical_from_physical,
    saturating_u16_from_u32,
};
use crate::app::{App, StepOutcome};
use crate::core::cache::InspectCaches;
use crate::render::RenderError;
use crate::render::texture::{ColorFormat, Texture};
use crate::types::{Fixed, PhysicalRect};

/// Window and pacing configuration for [`SoftbufferHost`] / [`SoftbufferSurface`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoftbufferConfig {
    /// Allow the user to resize the desktop window freely. Defaults to `true`.
    pub resizable: bool,
    /// Optional minimum logical window size `(width, height)`.
    pub min_size: Option<(u16, u16)>,
    /// Optional maximum logical window size `(width, height)`.
    pub max_size: Option<(u16, u16)>,
    /// How dirty regions are grouped before CPU rasterization.
    pub redraw_strategy: RedrawStrategy,
    /// Active frame-pacing cadence (frames per second) while animations are running.
    pub target_fps: u32,
}

impl Default for SoftbufferConfig {
    fn default() -> Self {
        Self {
            resizable: true,
            min_size: None,
            max_size: None,
            redraw_strategy: RedrawStrategy::Adaptive,
            target_fps: 60,
        }
    }
}

impl SoftbufferConfig {
    /// Enable or disable user window resizing.
    pub const fn with_resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    /// Set a minimum logical window size `(width, height)`.
    pub const fn with_min_size(mut self, width: u16, height: u16) -> Self {
        self.min_size = Some((width, height));
        self
    }

    /// Set a maximum logical window size `(width, height)`.
    pub const fn with_max_size(mut self, width: u16, height: u16) -> Self {
        self.max_size = Some((width, height));
        self
    }

    /// Select how dirty regions are grouped before painting.
    pub const fn with_redraw_strategy(mut self, strategy: RedrawStrategy) -> Self {
        self.redraw_strategy = strategy;
        self
    }

    /// Configure active animation pacing cadence (clamped to `>= 1`).
    pub const fn with_target_fps(mut self, fps: u32) -> Self {
        self.target_fps = if fps == 0 { 1 } else { fps };
        self
    }

    pub(crate) fn frame_interval(self) -> Duration {
        let fps = self.target_fps.max(1);
        Duration::from_nanos(1_000_000_000 / u64::from(fps))
    }
}

/// Errors produced when creating or running a [`SoftbufferSurface`] / [`SoftbufferHost`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoftbufferError {
    /// Initial window width or height was zero.
    InvalidSize,
    /// Failed to create or run the platform event loop.
    EventLoop(String),
    /// Failed to create the desktop window.
    Window(String),
    /// Failed to create or present the `softbuffer` backing surface.
    Surface(String),
}

impl core::fmt::Display for SoftbufferError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidSize => f.write_str("softbuffer window dimensions must be nonzero"),
            Self::EventLoop(msg) => write!(f, "event loop error: {msg}"),
            Self::Window(msg) => write!(f, "window creation failed: {msg}"),
            Self::Surface(msg) => write!(f, "softbuffer surface error: {msg}"),
        }
    }
}

impl std::error::Error for SoftbufferError {}

#[derive(Clone, Copy, Debug)]
struct HostWake;

/// Thread-safe handle that wakes a sleeping [`SoftbufferHost`] event loop
/// (e.g. from a background file watcher or async resource loader).
#[derive(Clone, Debug)]
pub struct HostWaker {
    proxy: EventLoopProxy<HostWake>,
}

impl HostWaker {
    /// Request an immediate wakeup of the host event loop.
    /// Returns `false` if the event loop has already exited.
    pub fn wake(&self) -> bool {
        self.proxy.send_event(HostWake).is_ok()
    }
}

/// Per-iteration context passed to [`SoftbufferHost::run_with_hooks`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostTick {
    /// `true` when this iteration was triggered by [`HostWaker::wake`].
    pub woken: bool,
    /// Elapsed milliseconds since the previous tick (capped at 100 ms).
    pub delta_ms: u32,
}

/// Desktop CPU-rasterized [`Surface`] backed by `winit` + `softbuffer`.
///
/// Renders into a long-lived physical `RGBA8888` byte buffer (zero per-frame
/// allocations) and packs pixels into `softbuffer`'s `0x00RRGGBB` presentation
/// buffer once per frame in [`Surface::end_flush`].
pub struct SoftbufferSurface {
    window: Arc<Window>,
    surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
    buf: Vec<u8>,
    phys_w: u16,
    phys_h: u16,
    surface_w: u32,
    surface_h: u32,
    scale: Fixed,
    redraw_strategy: RedrawStrategy,
    input: WinitInputState,
    needs_redraw: bool,
    dirty_since_present: bool,
    cursor_pointer: bool,
}

impl SoftbufferSurface {
    fn from_window(window: Arc<Window>, config: SoftbufferConfig) -> Result<Self, SoftbufferError> {
        let context = softbuffer::Context::new(window.clone())
            .map_err(|err| SoftbufferError::Surface(err.to_string()))?;
        let surface = softbuffer::Surface::new(&context, window.clone())
            .map_err(|err| SoftbufferError::Surface(err.to_string()))?;

        let inner = window.inner_size();
        let phys_w = saturating_u16_from_u32(inner.width.max(1));
        let phys_h = saturating_u16_from_u32(inner.height.max(1));
        let scale = scale_from_f64(window.scale_factor());
        let buf = alloc::vec![0u8; usize::from(phys_w) * usize::from(phys_h) * 4];

        let mut this = Self {
            window,
            surface,
            buf,
            phys_w,
            phys_h,
            surface_w: 0,
            surface_h: 0,
            scale,
            redraw_strategy: config.redraw_strategy,
            input: WinitInputState::new(),
            needs_redraw: true,
            dirty_since_present: false,
            cursor_pointer: false,
        };
        this.resize_backing(inner.width, inner.height, this.window.scale_factor());
        Ok(this)
    }

    /// Update the native window title.
    pub fn set_title(&self, title: &str) {
        self.window.set_title(title);
    }

    /// Switch the native mouse cursor between pointing hand and default arrow.
    pub fn set_cursor_pointer(&mut self, pointer: bool) {
        if self.cursor_pointer != pointer {
            self.cursor_pointer = pointer;
            self.window.set_cursor(if pointer {
                CursorIcon::Pointer
            } else {
                CursorIcon::Default
            });
        }
    }

    /// Current logical window dimensions `(width, height)`.
    pub fn logical_size(&self) -> (u16, u16) {
        logical_from_physical(self.phys_w, self.phys_h, self.scale)
    }

    /// Current HiDPI scale factor.
    pub fn scale_factor(&self) -> Fixed {
        self.scale
    }

    /// Request a full repaint on the next tick.
    pub fn request_redraw(&mut self) {
        self.needs_redraw = true;
        self.window.request_redraw();
    }

    fn resize_backing(&mut self, width: u32, height: u32, scale_factor: f64) {
        let new_scale = scale_from_f64(scale_factor);
        let new_w = saturating_u16_from_u32(width.max(1));
        let new_h = saturating_u16_from_u32(height.max(1));
        if self.phys_w != new_w || self.phys_h != new_h {
            let byte_len = usize::from(new_w) * usize::from(new_h) * 4;
            self.buf.clear();
            self.buf.resize(byte_len, 0);
            self.phys_w = new_w;
            self.phys_h = new_h;
        }
        self.scale = new_scale;
        self.needs_redraw = true;
    }

    fn ensure_surface_size(&mut self) -> Result<(u32, u32), RenderError> {
        let width = u32::from(self.phys_w);
        let height = u32::from(self.phys_h);
        if width == 0 || height == 0 {
            return Err(RenderError::SurfaceUnavailable);
        }
        if self.surface_w != width || self.surface_h != height {
            let Some(nz_w) = NonZeroU32::new(width) else {
                return Err(RenderError::SurfaceUnavailable);
            };
            let Some(nz_h) = NonZeroU32::new(height) else {
                return Err(RenderError::SurfaceUnavailable);
            };
            self.surface
                .resize(nz_w, nz_h)
                .map_err(|_| RenderError::BackendFailure)?;
            self.surface_w = width;
            self.surface_h = height;
        }
        Ok((width, height))
    }

    fn handle_window_event(&mut self, event: WindowEvent) -> bool {
        match event {
            WindowEvent::Resized(new_size) => {
                if new_size.width > 0 && new_size.height > 0 {
                    let scale = self.window.scale_factor();
                    self.resize_backing(new_size.width, new_size.height, scale);
                }
                false
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let inner = self.window.inner_size();
                if inner.width > 0 && inner.height > 0 {
                    self.resize_backing(inner.width, inner.height, scale_factor);
                }
                false
            }
            other => {
                let scale = self.window.scale_factor();
                let outcome = self.input.handle_window_event(other, scale);
                if outcome.needs_redraw {
                    self.needs_redraw = true;
                }
                outcome.quit
            }
        }
    }

    fn finish_input_batch(&mut self) {
        self.input.finish_input_batch();
    }

    fn has_pending_work(&self) -> bool {
        self.needs_redraw || self.input.has_pending()
    }
}

impl InspectCaches for SoftbufferSurface {}

impl Surface for SoftbufferSurface {
    fn display_info(&self) -> DisplayInfo {
        let (lw, lh) = logical_from_physical(self.phys_w, self.phys_h, self.scale);
        DisplayInfo {
            width: lw,
            height: lh,
            scale: self.scale,
            format: ColorFormat::RGBA8888,
        }
    }

    fn physical_size(&self) -> (u32, u32) {
        (u32::from(self.phys_w), u32::from(self.phys_h))
    }

    fn flush(&mut self, _area: PhysicalRect) -> Result<(), RenderError> {
        self.dirty_since_present = true;
        Ok(())
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        if !self.dirty_since_present && !self.needs_redraw {
            return Ok(());
        }
        let (width, height) = self.ensure_surface_size()?;
        let mut buffer = self
            .surface
            .buffer_mut()
            .map_err(|_| RenderError::BackendFailure)?;
        let expected = width as usize * height as usize;
        if buffer.len() >= expected && self.buf.len() >= expected * 4 {
            pack_rgba8888_to_xrgb8888(&self.buf[..expected * 4], &mut buffer[..expected]);
        }
        buffer.present().map_err(|_| RenderError::BackendFailure)?;
        self.dirty_since_present = false;
        self.needs_redraw = false;
        Ok(())
    }

    fn abort_flush(&mut self) {
        self.dirty_since_present = false;
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        self.input.poll_event()
    }

    fn set_text_input(&mut self, state: Option<crate::ui::text_input::TextInputState>) {
        self.input.set_text_input(state, Some(&self.window));
    }

    fn redraw_strategy(&self) -> RedrawStrategy {
        self.redraw_strategy
    }

    fn needs_redraw(&self) -> bool {
        self.needs_redraw
    }
}

impl FramebufferAccess for SoftbufferSurface {
    fn framebuffer(&mut self) -> Texture<'_> {
        Texture::new(
            &mut self.buf,
            self.phys_w,
            self.phys_h,
            ColorFormat::RGBA8888,
        )
        .expect("valid RGBA8888 framebuffer storage")
    }
}

/// Pack RGBA8888 byte pixels (`[R, G, B, A]`) into `softbuffer`'s native
/// `0x00RRGGBB` `u32` buffer without allocating.
#[inline]
pub(crate) fn pack_rgba8888_to_xrgb8888(src: &[u8], dst: &mut [u32]) {
    for (rgba, out) in src.chunks_exact(4).zip(dst.iter_mut()) {
        *out = (u32::from(rgba[0]) << 16) | (u32::from(rgba[1]) << 8) | u32::from(rgba[2]);
    }
}

#[inline]
fn scale_from_f64(scale: f64) -> Fixed {
    if scale.is_finite() && scale > 0.0 {
        Fixed::from_f32(scale as f32).max(Fixed::from_ratio(1, 4))
    } else {
        Fixed::ONE
    }
}

/// Callback-driven desktop window host powered by `winit 0.30` + `softbuffer`.
///
/// Mirrors [`crate::app::mobile_host::MobileHost`] for desktop platforms without
/// leaking any `winit` types in its public API.
pub struct SoftbufferHost {
    title: String,
    width: u16,
    height: u16,
    config: SoftbufferConfig,
}

/// Convenience constructor for [`SoftbufferHost`].
pub fn softbuffer_host(title: impl Into<String>, width: u16, height: u16) -> SoftbufferHost {
    SoftbufferHost::new(title, width, height)
}

impl SoftbufferHost {
    /// Create a desktop host with the given window title and initial logical size.
    pub fn new(title: impl Into<String>, width: u16, height: u16) -> Self {
        Self {
            title: title.into(),
            width,
            height,
            config: SoftbufferConfig::default(),
        }
    }

    /// Override default window and frame-pacing configuration.
    pub fn with_config(mut self, config: SoftbufferConfig) -> Self {
        self.config = config;
        self
    }

    /// Run a standard mirui [`App`] inside the native desktop event loop.
    pub fn run<Build>(self, build: Build) -> Result<(), SoftbufferError>
    where
        Build: FnOnce(SoftbufferSurface) -> App<SoftbufferSurface> + 'static,
    {
        self.run_with_hooks(move |surface, _waker| build(surface), |_, _| false)
    }

    /// Run a mirui [`App`] with a [`HostWaker`] and per-tick callback.
    ///
    /// `on_tick` runs on every wakeup before `app.try_step()`. Return `true`
    /// while continuous pacing is needed (for example, active animations or a
    /// running Guest clock); return `false` to let the event loop sleep until
    /// the next OS event or [`HostWaker::wake`] call.
    pub fn run_with_hooks<Build, OnTick>(
        self,
        build: Build,
        on_tick: OnTick,
    ) -> Result<(), SoftbufferError>
    where
        Build: FnOnce(SoftbufferSurface, HostWaker) -> App<SoftbufferSurface> + 'static,
        OnTick: FnMut(&mut App<SoftbufferSurface>, HostTick) -> bool + 'static,
    {
        if self.width == 0 || self.height == 0 {
            return Err(SoftbufferError::InvalidSize);
        }
        let event_loop = EventLoop::<HostWake>::with_user_event()
            .build()
            .map_err(|err| SoftbufferError::EventLoop(err.to_string()))?;
        let waker = HostWaker {
            proxy: event_loop.create_proxy(),
        };
        let mut runner = SoftbufferRunner {
            title: self.title,
            width: self.width,
            height: self.height,
            config: self.config,
            waker,
            build: Some(build),
            on_tick,
            app: None,
            error: None,
            woken: false,
            stepped_in_redraw: false,
            last_tick: Instant::now(),
        };
        event_loop
            .run_app(&mut runner)
            .map_err(|err| SoftbufferError::EventLoop(err.to_string()))?;
        if let Some(error) = runner.error {
            return Err(error);
        }
        Ok(())
    }
}

struct SoftbufferRunner<Build, OnTick> {
    title: String,
    width: u16,
    height: u16,
    config: SoftbufferConfig,
    waker: HostWaker,
    build: Option<Build>,
    on_tick: OnTick,
    app: Option<App<SoftbufferSurface>>,
    error: Option<SoftbufferError>,
    woken: bool,
    stepped_in_redraw: bool,
    last_tick: Instant,
}

impl<Build, OnTick> SoftbufferRunner<Build, OnTick>
where
    Build: FnOnce(SoftbufferSurface, HostWaker) -> App<SoftbufferSurface>,
    OnTick: FnMut(&mut App<SoftbufferSurface>, HostTick) -> bool,
{
    fn drive_step(&mut self, event_loop: &ActiveEventLoop) {
        let Some(app) = self.app.as_mut() else {
            return;
        };
        let now = Instant::now();
        let elapsed_ms = now
            .saturating_duration_since(self.last_tick)
            .as_millis()
            .min(100) as u32;
        self.last_tick = now;

        let woken = core::mem::take(&mut self.woken);
        let keep_pacing = (self.on_tick)(
            app,
            HostTick {
                woken,
                delta_ms: elapsed_ms,
            },
        );
        let presented = match app.try_step() {
            Ok(StepOutcome::Quit) => {
                event_loop.exit();
                return;
            }
            Ok(StepOutcome::Presented) => true,
            Ok(StepOutcome::Idle) => false,
            Err(error) => {
                if !matches!(
                    error,
                    RenderError::SurfaceUnavailable | RenderError::ResourcePending
                ) {
                    crate::warn!(target: "mirui::softbuffer", "frame render failed: {:?}", error);
                }
                false
            }
        };
        if keep_pacing || presented || app.backend.has_pending_work() {
            let next = Instant::now() + self.config.frame_interval();
            event_loop.set_control_flow(ControlFlow::WaitUntil(next));
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

impl<Build, OnTick> ApplicationHandler<HostWake> for SoftbufferRunner<Build, OnTick>
where
    Build: FnOnce(SoftbufferSurface, HostWaker) -> App<SoftbufferSurface>,
    OnTick: FnMut(&mut App<SoftbufferSurface>, HostTick) -> bool,
{
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.app.is_some() {
            return;
        }
        let mut attrs = Window::default_attributes()
            .with_title(self.title.clone())
            .with_inner_size(LogicalSize::new(
                f64::from(self.width),
                f64::from(self.height),
            ))
            .with_resizable(self.config.resizable);
        if let Some((min_w, min_h)) = self.config.min_size {
            attrs = attrs.with_min_inner_size(LogicalSize::new(f64::from(min_w), f64::from(min_h)));
        }
        if let Some((max_w, max_h)) = self.config.max_size {
            attrs = attrs.with_max_inner_size(LogicalSize::new(f64::from(max_w), f64::from(max_h)));
        }
        let window = match event_loop.create_window(attrs) {
            Ok(window) => Arc::new(window),
            Err(err) => {
                self.error = Some(SoftbufferError::Window(err.to_string()));
                event_loop.exit();
                return;
            }
        };
        let surface = match SoftbufferSurface::from_window(window, self.config) {
            Ok(surface) => surface,
            Err(err) => {
                self.error = Some(err);
                event_loop.exit();
                return;
            }
        };
        if let Some(build) = self.build.take() {
            let mut app = build(surface, self.waker.clone());
            if let Err(err) = app.render() {
                crate::warn!(target: "mirui::softbuffer", "initial frame render failed: {:?}", err);
            }
            self.last_tick = Instant::now();
            self.app = Some(app);
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + self.config.frame_interval(),
            ));
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, _event: HostWake) {
        self.woken = true;
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(app) = self.app.as_mut() else {
            return;
        };
        let is_redraw = matches!(event, WindowEvent::RedrawRequested);
        let quit = app.backend.handle_window_event(event);
        if quit {
            let _ = app.try_step();
            event_loop.exit();
            return;
        }
        if is_redraw {
            app.backend.finish_input_batch();
            self.drive_step(event_loop);
            self.stepped_in_redraw = true;
        } else {
            self.stepped_in_redraw = false;
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.stepped_in_redraw {
            self.stepped_in_redraw = false;
            return;
        }
        if let Some(app) = self.app.as_mut() {
            app.backend.finish_input_batch();
        }
        self.drive_step(event_loop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_builders_and_frame_interval() {
        let cfg = SoftbufferConfig::default()
            .with_resizable(false)
            .with_min_size(160, 120)
            .with_max_size(1920, 1080)
            .with_redraw_strategy(RedrawStrategy::BoundingBox)
            .with_target_fps(30);
        assert!(!cfg.resizable);
        assert_eq!(cfg.min_size, Some((160, 120)));
        assert_eq!(cfg.max_size, Some((1920, 1080)));
        assert_eq!(cfg.redraw_strategy, RedrawStrategy::BoundingBox);
        assert_eq!(cfg.target_fps, 30);
        assert_eq!(
            cfg.frame_interval(),
            Duration::from_nanos(1_000_000_000 / 30)
        );

        // Zero FPS clamps to 1 rather than dividing by zero.
        assert_eq!(SoftbufferConfig::default().with_target_fps(0).target_fps, 1);
    }

    #[test]
    fn pack_rgba8888_to_xrgb8888_preserves_channels() {
        let src = [
            0x12, 0x34, 0x56, 0xFF, // pixel 0
            0xAB, 0xCD, 0xEF, 0x40, // pixel 1 (alpha ignored by 0x00RRGGBB)
        ];
        let mut dst = [0u32; 2];
        pack_rgba8888_to_xrgb8888(&src, &mut dst);
        assert_eq!(dst, [0x0012_3456, 0x00AB_CDEF]);
    }

    #[test]
    fn zero_window_size_returns_invalid_size() {
        let err = softbuffer_host("test", 0, 100)
            .run(|surface| App::new(surface))
            .unwrap_err();
        assert_eq!(err, SoftbufferError::InvalidSize);
    }
}
