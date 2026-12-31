//! Lightweight CPU-rasterized desktop surface powered by `winit` + `softbuffer`
//! (with a zero-copy `IOSurface` + `CALayer` partial-damage ring on macOS).
//!
//! Shares keyboard, pointer, wheel, touch, IME, clipboard, macOS Edit menu,
//! `WindowChrome`, `WindowControl`, `SurfaceSizeControl`, and `HostWaker`
//! infrastructure with [`super::wgpu_surface`].

#[cfg(not(target_os = "macos"))]
mod crate_presenter;
#[cfg(target_os = "macos")]
mod macos_iosurface;
mod presenter;

use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::time::Duration;
use std::time::Instant;

use presenter::{DAMAGE_RECT_CAPACITY, DamageRects, DesktopPresenter};

#[cfg(target_os = "macos")]
type PlatformPresenter = macos_iosurface::MacIoSurfacePresenter;
#[cfg(not(target_os = "macos"))]
type PlatformPresenter = crate_presenter::SoftbufferCratePresenter;

use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
#[cfg(target_os = "macos")]
use winit::event_loop::EventLoopProxy;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

#[cfg(test)]
use super::WindowMode;
#[cfg(test)]
use super::winit_host::refresh_period_from_millihertz;
pub use super::winit_host::{HostTick, HostWaker};
use super::winit_host::{
    HostWake, MAX_TICK_DELTA_NS, WinitWindowController, apply_post_create_chrome,
    build_window_attributes, monitor_frame_period, next_phase_deadline, scale_from_f64,
};
use super::winit_input::WinitInputState;
use super::{
    CursorIcon, DisplayInfo, FramebufferAccess, InputEvent, RedrawStrategy, SafeAreaInsets,
    Surface, SurfaceSizeControl, WindowChromeInsets, WindowControl, WindowModeControl,
    WindowOptions, WindowSurfaceBuilder, logical_from_physical, saturating_u16_from_u32,
};
use crate::app::{App, StepOutcome};
use crate::render::RenderError;
use crate::render::factory::RendererFactory;
use crate::render::texture::{ColorFormat, Texture};
use crate::types::{Fixed, PhysicalRect};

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

/// Desktop CPU-rasterized [`Surface`] backed by `winit` + `softbuffer`
/// (with a zero-copy `IOSurface` + `CALayer` ring on macOS).
///
/// Renders into a long-lived physical `RGBA8888` byte buffer (zero per-frame
/// allocations) and packs only damaged regions into the platform presentation
/// surface in [`Surface::end_flush`].
pub struct SoftbufferSurface {
    #[cfg(target_os = "macos")]
    // Detach native menu responder before `window` is released.
    menu: Option<super::native_menu::Registration>,
    #[cfg(target_os = "macos")]
    menu_generation: u64,
    #[cfg(target_os = "linux")]
    // Drop Linux clipboard handle before `window` is released.
    clipboard: super::host_clipboard::linux::Clipboard,
    presenter: PlatformPresenter,
    window: Arc<Window>,
    controller: WinitWindowController,
    buf: Vec<u8>,
    phys_w: u16,
    phys_h: u16,
    scale: Fixed,
    redraw_strategy: RedrawStrategy,
    input: WinitInputState,
    needs_redraw: bool,
    frame_damage: DamageRects<DAMAGE_RECT_CAPACITY>,
}

impl SoftbufferSurface {
    fn from_window(
        window: Arc<Window>,
        options: &WindowOptions,
        redraw_strategy: RedrawStrategy,
        #[cfg(target_os = "macos")] proxy: EventLoopProxy<HostWake>,
    ) -> Result<Self, SoftbufferError> {
        apply_post_create_chrome(window.as_ref(), options.chrome);
        let presenter = PlatformPresenter::new(&window)?;

        let inner = window.inner_size();
        let phys_w = saturating_u16_from_u32(inner.width.max(1));
        let phys_h = saturating_u16_from_u32(inner.height.max(1));
        let scale = scale_from_f64(window.scale_factor());
        let buf = alloc::vec![0u8; usize::from(phys_w) * usize::from(phys_h) * 4];

        let mut input = WinitInputState::new();
        input.attach_window(window.as_ref());

        #[cfg(target_os = "macos")]
        let (menu, menu_generation) = {
            let generation = 1u64;
            let reg = super::winit_host::attach_macos_menu(window.as_ref(), proxy, generation);
            (reg, generation)
        };

        #[cfg(target_os = "linux")]
        let clipboard = {
            let mut clipboard = super::host_clipboard::linux::Clipboard::default();
            // SAFETY: `clipboard` is declared before `window` so it drops and detaches
            // before the native window handle is destroyed.
            unsafe {
                clipboard.attach(window.as_ref());
            }
            clipboard
        };

        let mut controller = WinitWindowController::new(options.chrome);
        controller.sync_state(window.as_ref());

        let mut this = Self {
            #[cfg(target_os = "macos")]
            menu,
            #[cfg(target_os = "macos")]
            menu_generation,
            #[cfg(target_os = "linux")]
            clipboard,
            presenter,
            window,
            controller,
            buf,
            phys_w,
            phys_h,
            scale,
            redraw_strategy,
            input,
            needs_redraw: true,
            frame_damage: DamageRects::new(),
        };
        this.resize_backing(inner.width, inner.height, this.window.scale_factor());
        Ok(this)
    }

    /// Update the native window title.
    pub fn set_title(&self, title: &str) {
        self.window.set_title(title);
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
        monitor_frame_period(&self.window)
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

    fn handle_window_event(&mut self, event: WindowEvent) -> bool {
        self.controller.on_window_event(&self.window, &event);
        match event {
            WindowEvent::Resized(new_size) => {
                if new_size.width > 0 && new_size.height > 0 {
                    let scale = self.window.scale_factor();
                    self.resize_backing(new_size.width, new_size.height, scale);
                    let logical = self.logical_size();
                    self.controller.observe_size_feedback(&self.window, logical);
                    self.window.request_redraw();
                }
                false
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let inner = self.window.inner_size();
                if inner.width > 0 && inner.height > 0 {
                    self.resize_backing(inner.width, inner.height, scale_factor);
                    let logical = self.logical_size();
                    self.controller.observe_size_feedback(&self.window, logical);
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

    #[cfg(target_os = "macos")]
    fn handle_menu_action(&mut self, generation: u64, action: super::native_menu::Action) {
        if self.menu.is_some() && generation == self.menu_generation {
            self.input
                .push_event(InputEvent::ClipboardInput(action.input()));
        }
    }

    fn finish_input_batch(&mut self) {
        self.input.finish_input_batch();
    }

    fn has_pending_work(&self) -> bool {
        self.needs_redraw || self.input.has_pending() || self.controller.has_pending()
    }

    fn is_close_requested(&self) -> bool {
        self.controller.is_close_requested()
    }

    fn service_controls(&mut self) {
        let window = self.window.clone();
        self.controller.service_window_control(&window);
        self.controller.service_window_mode(Some(&window));
        let buf = &mut self.buf;
        let phys_w = &mut self.phys_w;
        let phys_h = &mut self.phys_h;
        let scale_slot = &mut self.scale;
        let needs_redraw = &mut self.needs_redraw;
        self.controller
            .service_size_request(&window, u32::from(u16::MAX), |actual| {
                let new_scale = scale_from_f64(window.scale_factor());
                let new_w = saturating_u16_from_u32(actual.width.max(1));
                let new_h = saturating_u16_from_u32(actual.height.max(1));
                if *phys_w != new_w || *phys_h != new_h {
                    let byte_len = usize::from(new_w) * usize::from(new_h) * 4;
                    buf.clear();
                    buf.resize(byte_len, 0);
                    *phys_w = new_w;
                    *phys_h = new_h;
                }
                *scale_slot = new_scale;
                *needs_redraw = true;
                logical_from_physical(*phys_w, *phys_h, *scale_slot)
            });
    }
}

impl crate::render::factory::DefaultRenderer for SoftbufferSurface {
    type Factory = crate::render::factory::SwRendererFactory;

    fn default_renderer(&self) -> Self::Factory {
        crate::render::factory::SwRendererFactory::platform_default()
    }
}

impl Surface for SoftbufferSurface {
    fn size_control(&mut self) -> Option<SurfaceSizeControl> {
        let logical = self.logical_size();
        self.controller.size_control(&self.window, logical)
    }

    fn window_mode_control(&mut self) -> Option<WindowModeControl> {
        Some(self.controller.window_mode_control(&self.window))
    }

    fn window_control(&mut self) -> Option<WindowControl> {
        Some(self.controller.window_control(&self.window))
    }

    fn window_chrome_insets(&self) -> WindowChromeInsets {
        self.controller.chrome_insets()
    }

    fn screen_radius(&self) -> Fixed {
        self.controller.screen_radius()
    }

    fn color_scheme(&self) -> Option<crate::ui::ColorScheme> {
        self.window
            .theme()
            .map(super::winit_input::color_scheme_from_winit)
    }

    fn set_window_theme(&mut self, scheme: Option<crate::ui::ColorScheme>) {
        self.controller.set_window_theme(&self.window, scheme);
    }

    fn safe_area_insets(&self) -> SafeAreaInsets {
        SafeAreaInsets::ZERO
    }

    fn service_user_gesture(&mut self) {
        self.service_controls();
    }

    fn display_info(&self) -> DisplayInfo {
        let (lw, lh) = logical_from_physical(self.phys_w, self.phys_h, self.scale);
        DisplayInfo::new(lw, lh, self.scale, ColorFormat::RGBA8888)
    }

    fn physical_size(&self) -> (u32, u32) {
        (u32::from(self.phys_w), u32::from(self.phys_h))
    }

    fn flush(&mut self, area: PhysicalRect) -> Result<(), RenderError> {
        self.frame_damage.push(area);
        Ok(())
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        let full = PhysicalRect::from_size(self.phys_w, self.phys_h);
        let cur_damage = if self.needs_redraw {
            DamageRects::from_rect(full)
        } else {
            self.frame_damage.intersected(full)
        };
        if cur_damage.is_empty() {
            self.frame_damage.clear();
            self.needs_redraw = false;
            return Ok(());
        }

        self.presenter
            .present(&self.buf, self.phys_w, self.phys_h, &cur_damage)?;
        self.frame_damage.clear();
        self.needs_redraw = false;
        Ok(())
    }

    fn abort_flush(&mut self) {
        self.frame_damage.clear();
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        self.service_controls();
        if self.controller.take_close_requested() {
            return Some(InputEvent::Quit);
        }
        #[cfg(target_os = "linux")]
        if let Some(response) = self.clipboard.poll() {
            return Some(InputEvent::Clipboard(response));
        }
        self.input.poll_event()
    }

    fn frame_end(&mut self) -> Result<(), RenderError> {
        self.service_controls();
        Ok(())
    }

    fn set_text_input(&mut self, state: Option<crate::ui::text_input::TextInputState>) {
        self.input.set_text_input(state, Some(&self.window));
    }

    fn set_cursor(&mut self, cursor: CursorIcon) {
        self.controller.set_cursor(&self.window, cursor);
    }

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    fn write_clipboard(
        &mut self,
        request: crate::ui::clipboard::ClipboardWrite,
    ) -> crate::ui::clipboard::ClipboardDispatch {
        #[cfg(target_os = "macos")]
        {
            super::host_clipboard::write(request)
        }
        #[cfg(target_os = "windows")]
        {
            super::host_clipboard::write(self.window.as_ref(), request)
        }
        #[cfg(target_os = "linux")]
        {
            self.clipboard.write(self.window.as_ref(), request)
        }
    }

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    fn read_clipboard(
        &mut self,
        request: crate::ui::clipboard::ClipboardRead,
    ) -> crate::ui::clipboard::ClipboardDispatch {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            super::host_clipboard::read(request)
        }
        #[cfg(target_os = "linux")]
        {
            self.clipboard.read(self.window.as_ref(), request)
        }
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

/// Callback-driven desktop window host powered by `winit 0.30` + `softbuffer`.
///
/// Mirrors [`crate::surface::wgpu_surface::WgpuHost`] for CPU-rasterized
/// desktop platforms without leaking any `winit` types in its public API.
/// Implements [`WindowSurfaceBuilder`] for shared window options and exposes
/// [`SoftbufferHost::redraw_strategy`] for dirty-region batching.
#[derive(Clone, Debug)]
#[must_use]
pub struct SoftbufferHost {
    window: WindowOptions,
    redraw_strategy: RedrawStrategy,
}

impl Default for SoftbufferHost {
    fn default() -> Self {
        Self {
            window: WindowOptions::default(),
            redraw_strategy: RedrawStrategy::Adaptive,
        }
    }
}

impl WindowSurfaceBuilder for SoftbufferHost {
    fn window_options_mut(&mut self) -> &mut WindowOptions {
        &mut self.window
    }
}

impl SoftbufferHost {
    /// Create a desktop host with the given window title and initial logical size.
    pub fn new(title: impl Into<String>, width: u16, height: u16) -> Self {
        Self::builder().title(title).size(width, height)
    }

    /// Create a desktop host configured via [`WindowSurfaceBuilder`] and
    /// [`SoftbufferHost::redraw_strategy`].
    pub fn builder() -> Self {
        Self::default()
    }

    /// Select how dirty regions are grouped before CPU rasterization.
    pub const fn redraw_strategy(mut self, strategy: RedrawStrategy) -> Self {
        self.redraw_strategy = strategy;
        self
    }

    /// Run a mirui [`App`] inside the native desktop event loop.
    pub fn run<F, Build>(self, build: Build) -> Result<(), SoftbufferError>
    where
        F: RendererFactory<SoftbufferSurface> + 'static,
        Build: FnOnce(SoftbufferSurface) -> App<SoftbufferSurface, F> + 'static,
    {
        self.run_with_hooks(move |surface, _waker| build(surface), |_, _| false)
    }

    /// Run a mirui [`App`] with a [`HostWaker`] and per-tick callback.
    pub fn run_with_hooks<F, Build, OnTick>(
        self,
        build: Build,
        on_tick: OnTick,
    ) -> Result<(), SoftbufferError>
    where
        F: RendererFactory<SoftbufferSurface> + 'static,
        Build: FnOnce(SoftbufferSurface, HostWaker) -> App<SoftbufferSurface, F> + 'static,
        OnTick: FnMut(&mut App<SoftbufferSurface, F>, HostTick) -> bool + 'static,
    {
        if self.window.width == 0 || self.window.height == 0 {
            return Err(SoftbufferError::InvalidSize);
        }
        let event_loop = EventLoop::<HostWake>::with_user_event()
            .build()
            .map_err(|err| SoftbufferError::EventLoop(err.to_string()))?;
        let proxy = event_loop.create_proxy();
        let waker = HostWaker::new(proxy.clone());
        let mut runner = SoftbufferRunner {
            window: self.window,
            redraw_strategy: self.redraw_strategy,
            #[cfg(target_os = "macos")]
            proxy,
            waker,
            build: Some(build),
            on_tick,
            app: None,
            error: None,
            woken: false,
            urgent_input: false,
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

struct SoftbufferRunner<F, Build, OnTick>
where
    F: RendererFactory<SoftbufferSurface>,
{
    window: WindowOptions,
    redraw_strategy: RedrawStrategy,
    #[cfg(target_os = "macos")]
    proxy: EventLoopProxy<HostWake>,
    waker: HostWaker,
    build: Option<Build>,
    on_tick: OnTick,
    app: Option<App<SoftbufferSurface, F>>,
    error: Option<SoftbufferError>,
    woken: bool,
    urgent_input: bool,
    stepped_in_redraw: bool,
    last_tick: Instant,
    next_frame_at: Option<Instant>,
}

impl<F, Build, OnTick> SoftbufferRunner<F, Build, OnTick>
where
    F: RendererFactory<SoftbufferSurface>,
    Build: FnOnce(SoftbufferSurface, HostWaker) -> App<SoftbufferSurface, F>,
    OnTick: FnMut(&mut App<SoftbufferSurface, F>, HostTick) -> bool,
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
        self.urgent_input = false;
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

        if app.backend.is_close_requested() {
            let _ = app.try_step();
            event_loop.exit();
            return;
        }

        if keep_pacing || presented || app.backend.has_pending_work() {
            let base_deadline = match app.tick_wait_ns() {
                Some(wait_ns) => Instant::now() + Duration::from_nanos(wait_ns),
                None => next_phase_deadline(
                    self.next_frame_at,
                    frame_start,
                    app.backend.monitor_frame_period(),
                ),
            };
            let deadline = match app.idle_wait_ns() {
                Some(wait_ns) => base_deadline.min(Instant::now() + Duration::from_nanos(wait_ns)),
                None => base_deadline,
            };
            self.next_frame_at = Some(deadline);
            event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
        } else if let Some(wait_ns) = app.idle_wait_ns() {
            // Keep `next_frame_at = None` so incoming pointer/key events wake immediately
            // with 0ms latency while stationary hovers still wake at the tooltip deadline.
            self.next_frame_at = None;
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_nanos(wait_ns),
            ));
        } else {
            self.next_frame_at = None;
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

impl<F, Build, OnTick> ApplicationHandler<HostWake> for SoftbufferRunner<F, Build, OnTick>
where
    F: RendererFactory<SoftbufferSurface>,
    Build: FnOnce(SoftbufferSurface, HostWaker) -> App<SoftbufferSurface, F>,
    OnTick: FnMut(&mut App<SoftbufferSurface, F>, HostTick) -> bool,
{
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.app.is_some() {
            return;
        }
        let attrs = build_window_attributes(&self.window);
        let window = match event_loop.create_window(attrs) {
            Ok(window) => Arc::new(window),
            Err(err) => {
                self.error = Some(SoftbufferError::Window(err.to_string()));
                event_loop.exit();
                return;
            }
        };
        let surface = match SoftbufferSurface::from_window(
            window,
            &self.window,
            self.redraw_strategy,
            #[cfg(target_os = "macos")]
            self.proxy.clone(),
        ) {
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

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: HostWake) {
        match event {
            HostWake::Wake => {
                self.woken = true;
            }
            #[cfg(target_os = "macos")]
            HostWake::Menu { generation, action } => {
                if let Some(app) = self.app.as_mut() {
                    app.backend.handle_menu_action(generation, action);
                }
                self.woken = true;
            }
        }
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
        if matches!(
            event,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            }
        ) {
            // Deliver primary press immediately so native OS gestures such as
            // `performWindowDragWithEvent:` run while `currentEvent` is still mouse-down.
            self.urgent_input = true;
        }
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
        // instead of burning sub-millisecond full-frame CPU passes and truncating dt,
        // while delivering urgent mouse-down gestures immediately.
        if let Some(deadline) = self.next_frame_at
            && !self.woken
            && !self.urgent_input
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
#[path = "../../../tests/unit/surface/softbuffer/tests.rs"]
mod tests;
