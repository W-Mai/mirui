//! Lightweight CPU-rasterized desktop surface powered by `winit` + `softbuffer`
//! (with a zero-copy `IOSurface` + `CALayer` partial-damage ring on macOS).
//!
//! Requires zero external C libraries (no SDL2, no GPU drivers) while sharing
//! keyboard, pointer, wheel, touch, and IME translation with [`super::wgpu_surface`].

#[cfg(target_os = "macos")]
mod macos_iosurface;

use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
#[cfg(not(target_os = "macos"))]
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

/// Maximum per-tick `delta_ns` (100 ms), aligned with `mirui::anim::MAX_FRAME_DT_MS`.
const MAX_TICK_DELTA_NS: u64 = 100_000_000;

/// Fallback monitor refresh rate in millihertz (60 Hz) when the OS reports none.
const DEFAULT_REFRESH_MILLIHERTZ: u32 = 60_000;

/// Window geometry and dirty-region configuration for [`SoftbufferHost`] / [`SoftbufferSurface`].
///
/// Active animations automatically pace to the window's live monitor refresh rate
/// (e.g. 120 Hz ProMotion / 144 Hz / 240 Hz, falling back to 60 Hz when unreported).
/// Install [`crate::app::plugins::FrameRateCapPlugin`] on the [`App`] to impose an
/// explicit frame-rate cap.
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
}

impl Default for SoftbufferConfig {
    fn default() -> Self {
        Self {
            resizable: true,
            min_size: None,
            max_size: None,
            redraw_strategy: RedrawStrategy::Adaptive,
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
}

#[inline]
pub(crate) fn refresh_period_from_millihertz(millihertz: Option<u32>) -> Duration {
    let mhz = millihertz
        .filter(|&mhz| (1_000..=1_000_000).contains(&mhz))
        .unwrap_or(DEFAULT_REFRESH_MILLIHERTZ);
    Duration::from_nanos((1_000_000_000_000 / u64::from(mhz)).max(1))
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
    /// Elapsed nanoseconds since the previous tick (capped at 100 ms).
    pub delta_ns: u64,
}

/// Desktop CPU-rasterized [`Surface`] backed by `winit` + `softbuffer`
/// (with a zero-copy `IOSurface` + `CALayer` ring on macOS).
///
/// Renders into a long-lived physical `RGBA8888` byte buffer (zero per-frame
/// allocations) and packs only damaged regions into the platform presentation
/// surface in [`Surface::end_flush`].
pub struct SoftbufferSurface {
    window: Arc<Window>,
    #[cfg(target_os = "macos")]
    presenter: macos_iosurface::MacIoSurfacePresenter,
    #[cfg(not(target_os = "macos"))]
    surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
    buf: Vec<u8>,
    phys_w: u16,
    phys_h: u16,
    #[cfg(not(target_os = "macos"))]
    surface_w: u32,
    #[cfg(not(target_os = "macos"))]
    surface_h: u32,
    scale: Fixed,
    redraw_strategy: RedrawStrategy,
    input: WinitInputState,
    needs_redraw: bool,
    frame_damage: PhysicalRect,
    #[cfg(not(target_os = "macos"))]
    prev_damage: PhysicalRect,
    cursor_pointer: bool,
}

impl SoftbufferSurface {
    fn from_window(window: Arc<Window>, config: SoftbufferConfig) -> Result<Self, SoftbufferError> {
        #[cfg(target_os = "macos")]
        let presenter = macos_iosurface::MacIoSurfacePresenter::new(&window)?;
        #[cfg(not(target_os = "macos"))]
        let surface = {
            let context = softbuffer::Context::new(window.clone())
                .map_err(|err| SoftbufferError::Surface(err.to_string()))?;
            softbuffer::Surface::new(&context, window.clone())
                .map_err(|err| SoftbufferError::Surface(err.to_string()))?
        };

        let inner = window.inner_size();
        let phys_w = saturating_u16_from_u32(inner.width.max(1));
        let phys_h = saturating_u16_from_u32(inner.height.max(1));
        let scale = scale_from_f64(window.scale_factor());
        let buf = alloc::vec![0u8; usize::from(phys_w) * usize::from(phys_h) * 4];

        let mut this = Self {
            window,
            #[cfg(target_os = "macos")]
            presenter,
            #[cfg(not(target_os = "macos"))]
            surface,
            buf,
            phys_w,
            phys_h,
            #[cfg(not(target_os = "macos"))]
            surface_w: 0,
            #[cfg(not(target_os = "macos"))]
            surface_h: 0,
            scale,
            redraw_strategy: config.redraw_strategy,
            input: WinitInputState::new(),
            needs_redraw: true,
            frame_damage: PhysicalRect::EMPTY,
            #[cfg(not(target_os = "macos"))]
            prev_damage: PhysicalRect::EMPTY,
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

    /// Query the live monitor's native frame period (e.g. 8.33 ms on 120 Hz ProMotion).
    pub(crate) fn monitor_frame_period(&self) -> Duration {
        let mhz = self
            .window
            .current_monitor()
            .or_else(|| self.window.primary_monitor())
            .and_then(|monitor| monitor.refresh_rate_millihertz());
        refresh_period_from_millihertz(mhz)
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
            #[cfg(not(target_os = "macos"))]
            {
                self.prev_damage = PhysicalRect::EMPTY;
            }
        }
        self.scale = new_scale;
        self.needs_redraw = true;
    }

    #[cfg(not(target_os = "macos"))]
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
            self.prev_damage = PhysicalRect::EMPTY;
        }
        Ok((width, height))
    }

    fn handle_window_event(&mut self, event: WindowEvent) -> bool {
        match event {
            WindowEvent::Resized(new_size) => {
                if new_size.width > 0 && new_size.height > 0 {
                    let scale = self.window.scale_factor();
                    self.resize_backing(new_size.width, new_size.height, scale);
                    self.window.request_redraw();
                }
                false
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let inner = self.window.inner_size();
                if inner.width > 0 && inner.height > 0 {
                    self.resize_backing(inner.width, inner.height, scale_factor);
                    self.window.request_redraw();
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

    fn flush(&mut self, area: PhysicalRect) -> Result<(), RenderError> {
        self.frame_damage = self.frame_damage.union(area);
        Ok(())
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        let full = PhysicalRect::from_size(self.phys_w, self.phys_h);
        let raw_damage = if self.needs_redraw {
            full
        } else {
            self.frame_damage
        };
        let Some(cur_damage) = raw_damage.intersection(full) else {
            self.frame_damage = PhysicalRect::EMPTY;
            self.needs_redraw = false;
            return Ok(());
        };

        #[cfg(target_os = "macos")]
        {
            self.presenter
                .present(&self.buf, self.phys_w, self.phys_h, cur_damage)?;
            self.frame_damage = PhysicalRect::EMPTY;
            self.needs_redraw = false;
            Ok(())
        }

        #[cfg(not(target_os = "macos"))]
        {
            let (width, height) = self.ensure_surface_size()?;
            let mut buffer = self
                .surface
                .buffer_mut()
                .map_err(|_| RenderError::BackendFailure)?;
            let age = buffer.age();
            let pack_rect = match age {
                1 => cur_damage,
                2 if !self.prev_damage.is_empty() => cur_damage
                    .union(self.prev_damage)
                    .intersection(full)
                    .unwrap_or(full),
                _ => full,
            };

            let expected = width as usize * height as usize;
            if buffer.len() >= expected && self.buf.len() >= expected * 4 {
                pack_rgba8888_rect_to_xrgb8888(
                    &self.buf[..expected * 4],
                    &mut buffer[..expected],
                    width as usize,
                    pack_rect,
                );
            }

            if let (Some(dw), Some(dh)) = (
                NonZeroU32::new(u32::from(cur_damage.width())),
                NonZeroU32::new(u32::from(cur_damage.height())),
            ) {
                let rect = softbuffer::Rect {
                    x: u32::from(cur_damage.x()),
                    y: u32::from(cur_damage.y()),
                    width: dw,
                    height: dh,
                };
                buffer
                    .present_with_damage(&[rect])
                    .map_err(|_| RenderError::BackendFailure)?;
            } else {
                buffer.present().map_err(|_| RenderError::BackendFailure)?;
            }

            self.prev_damage = cur_damage;
            self.frame_damage = PhysicalRect::EMPTY;
            self.needs_redraw = false;
            Ok(())
        }
    }

    fn abort_flush(&mut self) {
        self.frame_damage = PhysicalRect::EMPTY;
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

/// Pack RGBA8888 byte pixels (`[R, G, B, A]`) inside `rect` into `softbuffer`'s
/// native `0x00RRGGBB` `u32` buffer without allocating.
#[cfg(any(test, not(target_os = "macos")))]
#[inline]
pub(crate) fn pack_rgba8888_rect_to_xrgb8888(
    src: &[u8],
    dst: &mut [u32],
    stride_px: usize,
    rect: PhysicalRect,
) {
    if rect.is_empty() || stride_px == 0 {
        return;
    }
    let x0 = usize::from(rect.x());
    let y0 = usize::from(rect.y());
    let x1 = usize::from(rect.right());
    let y1 = usize::from(rect.bottom());
    if x0 == 0 && x1 == stride_px {
        let px_start = y0 * stride_px;
        let px_end = y1 * stride_px;
        pack_rgba8888_to_xrgb8888(&src[px_start * 4..px_end * 4], &mut dst[px_start..px_end]);
        return;
    }
    for row in y0..y1 {
        let px_start = row * stride_px + x0;
        let px_end = row * stride_px + x1;
        pack_rgba8888_to_xrgb8888(&src[px_start * 4..px_end * 4], &mut dst[px_start..px_end]);
    }
}

#[cfg(any(test, not(target_os = "macos")))]
#[inline]
pub(crate) fn pack_rgba8888_to_xrgb8888(src: &[u8], dst: &mut [u32]) {
    let mut src_chunks = src.chunks_exact(16);
    let mut dst_chunks = dst.chunks_exact_mut(4);
    for (s, d) in (&mut src_chunks).zip(&mut dst_chunks) {
        d[0] = u32::from_be_bytes([s[0], s[1], s[2], s[3]]) >> 8;
        d[1] = u32::from_be_bytes([s[4], s[5], s[6], s[7]]) >> 8;
        d[2] = u32::from_be_bytes([s[8], s[9], s[10], s[11]]) >> 8;
        d[3] = u32::from_be_bytes([s[12], s[13], s[14], s[15]]) >> 8;
    }
    for (rgba, out) in src_chunks
        .remainder()
        .chunks_exact(4)
        .zip(dst_chunks.into_remainder().iter_mut())
    {
        *out = u32::from_be_bytes([rgba[0], rgba[1], rgba[2], rgba[3]]) >> 8;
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

    /// Override default window geometry and redraw configuration.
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
    /// `on_tick` runs on every frame before `app.try_step()`. Return `true`
    /// while continuous pacing is needed (for example, a running Guest clock);
    /// return `false` to let the event loop sleep once native animations settle
    /// until the next OS event or [`HostWaker::wake`] call.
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
            next_frame_at: None,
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

/// Compute the next phase-locked frame deadline without accumulating render or timer jitter.
#[inline]
fn next_phase_deadline(
    prev_deadline: Option<Instant>,
    frame_start: Instant,
    period: Duration,
) -> Instant {
    let anchor = prev_deadline.unwrap_or(frame_start);
    if frame_start.saturating_duration_since(anchor) >= period {
        frame_start + period
    } else {
        anchor + period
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
    next_frame_at: Option<Instant>,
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
        let frame_start = Instant::now();
        let raw_ns = frame_start
            .saturating_duration_since(self.last_tick)
            .as_nanos();
        let delta_ns = u64::try_from(raw_ns)
            .unwrap_or(MAX_TICK_DELTA_NS)
            .min(MAX_TICK_DELTA_NS);
        self.last_tick = frame_start;

        let woken = core::mem::take(&mut self.woken);
        let keep_pacing = (self.on_tick)(app, HostTick { woken, delta_ns });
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
            let deadline = match app.tick_wait_ns() {
                Some(wait_ns) => Instant::now() + Duration::from_nanos(wait_ns),
                None => next_phase_deadline(
                    self.next_frame_at,
                    frame_start,
                    app.backend.monitor_frame_period(),
                ),
            };
            self.next_frame_at = Some(deadline);
            event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
        } else {
            self.next_frame_at = None;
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
            let now = Instant::now();
            let period = app.backend.monitor_frame_period();
            let first_deadline = now + period;
            self.last_tick = now;
            self.next_frame_at = Some(first_deadline);
            self.app = Some(app);
            event_loop.set_control_flow(ControlFlow::WaitUntil(first_deadline));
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
        // Coalesce high-frequency pointer/key events inside the active vsync interval
        // instead of burning sub-millisecond full-frame CPU passes and truncating dt.
        if let Some(deadline) = self.next_frame_at
            && !self.woken
            && Instant::now() < deadline
        {
            event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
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
    fn config_builders_and_monitor_refresh_periods() {
        let cfg = SoftbufferConfig::default()
            .with_resizable(false)
            .with_min_size(160, 120)
            .with_max_size(1920, 1080)
            .with_redraw_strategy(RedrawStrategy::BoundingBox);
        assert!(!cfg.resizable);
        assert_eq!(cfg.min_size, Some((160, 120)));
        assert_eq!(cfg.max_size, Some((1920, 1080)));
        assert_eq!(cfg.redraw_strategy, RedrawStrategy::BoundingBox);

        // 120 Hz ProMotion -> 8_333_333 ns; 144 Hz -> 6_944_444 ns; unreported -> 60 Hz.
        assert_eq!(
            refresh_period_from_millihertz(Some(120_000)),
            Duration::from_nanos(8_333_333)
        );
        assert_eq!(
            refresh_period_from_millihertz(Some(144_000)),
            Duration::from_nanos(6_944_444)
        );
        assert_eq!(
            refresh_period_from_millihertz(None),
            Duration::from_nanos(16_666_666)
        );
    }

    #[test]
    fn phase_deadline_eliminates_jitter_drift_and_reanchors_after_stall() {
        let t0 = Instant::now();
        let period = Duration::from_nanos(8_333_333); // 120 Hz

        // First frame anchors to t0 + period even if render took time after t0.
        let d1 = next_phase_deadline(None, t0, period);
        assert_eq!(d1, t0 + period);

        // OS wakes 300 us late: next deadline still steps cleanly from d1 (zero drift!).
        let late_wake = d1 + Duration::from_micros(300);
        let d2 = next_phase_deadline(Some(d1), late_wake, period);
        assert_eq!(d2, t0 + period * 2);

        // Multi-frame stall (>= 1 period late) re-anchors to stall_end + period.
        let stall_wake = d2 + Duration::from_millis(40);
        let d3 = next_phase_deadline(Some(d2), stall_wake, period);
        assert_eq!(d3, stall_wake + period);
    }

    #[test]
    fn pack_rgba8888_subrect_updates_only_damaged_region() {
        // 4x2 framebuffer; update only a 2x1 sub-rect at (1, 1).
        let mut src = [0u8; 4 * 2 * 4];
        // Pixel (1, 1) = index 5, Pixel (2, 1) = index 6
        src[5 * 4..5 * 4 + 4].copy_from_slice(&[0x12, 0x34, 0x56, 0xFF]);
        src[6 * 4..6 * 4 + 4].copy_from_slice(&[0xAB, 0xCD, 0xEF, 0x40]);

        let mut dst = [0xDEAD_BEEFu32; 8];
        let damage = PhysicalRect::new(1, 1, 2, 1).unwrap();
        pack_rgba8888_rect_to_xrgb8888(&src, &mut dst, 4, damage);

        assert_eq!(dst[4], 0xDEAD_BEEF);
        assert_eq!(dst[5], 0x0012_3456);
        assert_eq!(dst[6], 0x00AB_CDEF);
        assert_eq!(dst[7], 0xDEAD_BEEF);
    }

    #[test]
    fn zero_window_size_returns_invalid_size() {
        let err = softbuffer_host("test", 0, 100)
            .run(|surface| App::new(surface))
            .unwrap_err();
        assert_eq!(err, SoftbufferError::InvalidSize);
    }
}
