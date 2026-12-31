//! Callback-driven `wgpu` desktop host (`WgpuHost`) powered by `winit 0.30`
//! with zero-CPU `ControlFlow::Wait` idle sleep and phase-locked frame pacing,
//! symmetric with [`crate::surface::softbuffer::SoftbufferHost`].

use alloc::string::{String, ToString};
use alloc::sync::Arc;
use core::time::Duration;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
#[cfg(target_os = "macos")]
use winit::event_loop::EventLoopProxy;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::WindowId;

use super::{
    PresentMode, WgpuDeviceOptions, WgpuRendererFactory, WgpuRuntime, WgpuState, WgpuSurfaceError,
    WgpuTarget, mobile_window_drawable_size,
};
use crate::app::{App, StepOutcome};
use crate::render::RenderError;
use crate::render::factory::{DefaultRenderer, RendererFactory};
use crate::render::texture::ColorFormat;
use crate::surface::winit_host::{
    HostTick, HostWake, HostWaker, MAX_TICK_DELTA_NS, WinitWindowController,
    apply_post_create_chrome, build_window_attributes, monitor_frame_period, next_phase_deadline,
    scale_from_f64,
};
use crate::surface::{
    BackbufferPersistence, CursorIcon, DisplayInfo, InputEvent, Msaa, MsaaSurfaceBuilder,
    SafeAreaInsets, Surface, SurfaceSizeControl, VsyncSurfaceBuilder, WindowChromeInsets,
    WindowControl, WindowModeControl, WindowOptions, WindowSurfaceBuilder, logical_from_physical,
};
use crate::types::Fixed;

/// Desktop GPU [`Surface`] owned by [`WgpuHost`].
///
/// Shares the exact same `wgpu` renderer (`WgpuRendererFactory`), `WgpuTarget`
/// contract, clipboard, macOS edit menu, IME, and `WindowChrome`/`WindowControl`
/// capabilities as [`super::WgpuSurface`], while running inside a native
/// `winit` `ApplicationHandler` loop with zero-CPU idle sleep and zero
/// `pump_app_events` overhead.
pub struct WgpuHostSurface {
    #[cfg(target_os = "macos")]
    // Detach native menu responder before `runtime` releases the window.
    menu: Option<crate::surface::native_menu::Registration>,
    #[cfg(target_os = "macos")]
    menu_generation: u64,
    runtime: WgpuRuntime,
    controller: WinitWindowController,
    texture_cache_budget: Option<usize>,
    target_edit_budget: Option<usize>,
}

impl WgpuHostSurface {
    fn from_window(
        window: Arc<winit::window::Window>,
        options: &WindowOptions,
        device: WgpuDeviceOptions,
        texture_cache_budget: Option<usize>,
        target_edit_budget: Option<usize>,
        #[cfg(target_os = "macos")] proxy: EventLoopProxy<HostWake>,
    ) -> Result<Self, WgpuSurfaceError> {
        apply_post_create_chrome(window.as_ref(), options.chrome);
        let mut runtime = WgpuRuntime::new(device);
        runtime.resume(window)?;
        #[cfg(target_os = "macos")]
        let (menu, menu_generation) = {
            let generation = 1u64;
            let reg = runtime.state.as_ref().and_then(|s| {
                crate::surface::winit_host::attach_macos_menu(&s.window, proxy, generation)
            });
            (reg, generation)
        };
        let mut controller = WinitWindowController::new(options.chrome);
        if let Some(state) = runtime.state.as_ref() {
            controller.sync_state(&state.window);
        }
        Ok(Self {
            #[cfg(target_os = "macos")]
            menu,
            #[cfg(target_os = "macos")]
            menu_generation,
            runtime,
            controller,
            texture_cache_budget,
            target_edit_budget,
        })
    }

    /// Current live GPU device and window state.
    pub fn state(&self) -> Option<&WgpuState> {
        self.runtime.state.as_ref()
    }

    pub fn state_mut(&mut self) -> Option<&mut WgpuState> {
        self.runtime.state.as_mut()
    }

    /// Update the native window title directly.
    pub fn set_title(&self, title: &str) {
        if let Some(state) = self.runtime.state.as_ref() {
            state.window.set_title(title);
        }
    }

    /// Current logical window dimensions `(width, height)`.
    pub fn logical_size(&self) -> (u16, u16) {
        let info = self.display_info();
        (info.width, info.height)
    }

    /// Current HiDPI scale factor (preserving fractional scales such as 1.25x / 1.5x).
    pub fn scale_factor(&self) -> Fixed {
        self.display_info().scale
    }

    /// Request a full repaint on the next tick.
    pub fn request_redraw(&mut self) {
        self.runtime.needs_redraw = true;
        if let Some(state) = self.runtime.state.as_ref() {
            state.window.request_redraw();
        }
    }

    fn monitor_frame_period(&self) -> Duration {
        self.runtime
            .state
            .as_ref()
            .map_or(Duration::from_nanos(16_666_667), |s| {
                monitor_frame_period(&s.window)
            })
    }

    fn has_pending_work(&self) -> bool {
        self.runtime.needs_redraw
            || self.runtime.has_pending_input()
            || self.controller.has_pending()
    }

    fn is_close_requested(&self) -> bool {
        self.controller.is_close_requested()
    }

    fn handle_window_event(&mut self, event: WindowEvent) -> bool {
        if let Some(state) = self.runtime.state.as_ref() {
            self.controller.on_window_event(&state.window, &event);
        }
        let quit = self.runtime.window_event(event);
        if let Some(state) = self.runtime.state.as_ref() {
            let logical = self.display_info_from_state(state);
            self.controller
                .observe_size_feedback(&state.window, (logical.width, logical.height));
        }
        quit
    }

    #[cfg(target_os = "macos")]
    fn handle_menu_action(&mut self, generation: u64, action: crate::surface::native_menu::Action) {
        if self.menu.is_some() && generation == self.menu_generation {
            self.runtime.push_clipboard_input(action.input());
        }
    }

    fn finish_input_batch(&mut self) {
        self.runtime.finish_input_batch();
    }

    fn display_info_from_state(&self, state: &WgpuState) -> DisplayInfo {
        let size = mobile_window_drawable_size(&state.window);
        let scale = scale_from_f64(state.window.scale_factor());
        let physical_width = u16::try_from(size.width).unwrap_or(u16::MAX);
        let physical_height = u16::try_from(size.height).unwrap_or(u16::MAX);
        let (lw, lh) = logical_from_physical(physical_width, physical_height, scale);
        DisplayInfo::new(lw, lh, scale, ColorFormat::RGBA8888)
    }

    fn service_controls(&mut self) {
        let Some(window) = self.runtime.state.as_ref().map(|s| s.window.clone()) else {
            self.controller.service_window_mode(None);
            return;
        };
        self.controller.service_window_control(&window);
        self.controller.service_window_mode(Some(&window));
        let max_dim = self
            .runtime
            .state
            .as_ref()
            .map_or(u32::from(u16::MAX), |s| {
                s.device.limits().max_texture_dimension_2d
            });
        let runtime = &mut self.runtime;
        self.controller
            .service_size_request(&window, max_dim, |actual| {
                runtime.window_event(WindowEvent::Resized(actual));
                let size = mobile_window_drawable_size(&window);
                let scale = scale_from_f64(window.scale_factor());
                logical_from_physical(
                    u16::try_from(size.width).unwrap_or(u16::MAX),
                    u16::try_from(size.height).unwrap_or(u16::MAX),
                    scale,
                )
            });
    }
}

impl DefaultRenderer for WgpuHostSurface {
    type Factory = WgpuRendererFactory;

    fn default_renderer(&self) -> Self::Factory {
        let mut factory = WgpuRendererFactory::new();
        if let Some(bytes) = self.texture_cache_budget {
            factory = factory.texture_cache_budget(bytes);
        }
        if let Some(bytes) = self.target_edit_budget {
            factory = factory.target_edit_budget(bytes);
        }
        factory
    }
}

impl WgpuTarget for WgpuHostSurface {
    fn state(&self) -> Option<&WgpuState> {
        self.state()
    }

    fn state_mut(&mut self) -> Option<&mut WgpuState> {
        self.state_mut()
    }

    fn frame_texture(&self) -> Option<&wgpu::SurfaceTexture> {
        self.runtime.frame_texture.as_ref()
    }
}

impl Surface for WgpuHostSurface {
    fn size_control(&mut self) -> Option<SurfaceSizeControl> {
        let state = self.runtime.state.as_ref()?;
        let info = self.display_info_from_state(state);
        self.controller
            .size_control(&state.window, (info.width, info.height))
    }

    fn window_mode_control(&mut self) -> Option<WindowModeControl> {
        let state = self.runtime.state.as_ref()?;
        Some(self.controller.window_mode_control(&state.window))
    }

    fn window_control(&mut self) -> Option<WindowControl> {
        let state = self.runtime.state.as_ref()?;
        Some(self.controller.window_control(&state.window))
    }

    fn window_chrome_insets(&self) -> WindowChromeInsets {
        self.controller.chrome_insets()
    }

    fn screen_radius(&self) -> Fixed {
        self.controller.screen_radius()
    }

    fn color_scheme(&self) -> Option<crate::ui::ColorScheme> {
        self.runtime
            .state
            .as_ref()
            .and_then(|state| state.window.theme())
            .map(super::super::winit_input::color_scheme_from_winit)
    }

    fn set_window_theme(&mut self, scheme: Option<crate::ui::ColorScheme>) {
        if let Some(state) = self.runtime.state.as_ref() {
            self.controller.set_window_theme(&state.window, scheme);
        }
    }

    fn safe_area_insets(&self) -> SafeAreaInsets {
        SafeAreaInsets::ZERO
    }

    fn service_user_gesture(&mut self) {
        self.service_controls();
    }

    fn needs_redraw(&self) -> bool {
        self.runtime.needs_redraw
    }

    fn display_info(&self) -> DisplayInfo {
        let state = self
            .runtime
            .state
            .as_ref()
            .expect("WgpuHostSurface state initialized by WgpuHost");
        self.display_info_from_state(state)
    }

    fn physical_size(&self) -> (u32, u32) {
        let state = self
            .runtime
            .state
            .as_ref()
            .expect("WgpuHostSurface state initialized by WgpuHost");
        let size = mobile_window_drawable_size(&state.window);
        (size.width, size.height)
    }

    fn flush(&mut self, _area: crate::types::PhysicalRect) -> Result<(), RenderError> {
        Ok(())
    }

    fn begin_flush(&mut self) -> Result<(), RenderError> {
        self.runtime.begin_frame()
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        self.runtime.present_frame()
    }

    fn abort_flush(&mut self) {
        self.runtime.frame_texture = None;
    }

    fn frame_end(&mut self) -> Result<(), RenderError> {
        self.service_controls();
        Ok(())
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        self.service_controls();
        if self.controller.take_close_requested() {
            return Some(InputEvent::Quit);
        }
        self.runtime.poll_event()
    }

    fn set_text_input(&mut self, state: Option<crate::ui::text_input::TextInputState>) {
        self.runtime.set_text_input(state);
    }

    fn set_cursor(&mut self, cursor: CursorIcon) {
        if let Some(state) = self.runtime.state.as_ref() {
            self.controller.set_cursor(&state.window, cursor);
        }
    }

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    fn write_clipboard(
        &mut self,
        request: crate::ui::clipboard::ClipboardWrite,
    ) -> crate::ui::clipboard::ClipboardDispatch {
        #[cfg(target_os = "macos")]
        {
            crate::surface::host_clipboard::write(request)
        }
        #[cfg(target_os = "windows")]
        {
            let Some(state) = self.runtime.state.as_ref() else {
                return crate::ui::clipboard::ClipboardDispatch::Complete(
                    request.complete(Err(crate::ui::clipboard::ClipboardError::Unavailable)),
                );
            };
            crate::surface::host_clipboard::write(state.window.as_ref(), request)
        }
        #[cfg(target_os = "linux")]
        {
            let Some(state) = self.runtime.state.as_ref() else {
                return crate::ui::clipboard::ClipboardDispatch::Complete(
                    request.complete(Err(crate::ui::clipboard::ClipboardError::Unavailable)),
                );
            };
            self.runtime.clipboard.write(state.window.as_ref(), request)
        }
    }

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    fn read_clipboard(
        &mut self,
        request: crate::ui::clipboard::ClipboardRead,
    ) -> crate::ui::clipboard::ClipboardDispatch {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            crate::surface::host_clipboard::read(request)
        }
        #[cfg(target_os = "linux")]
        {
            let Some(state) = self.runtime.state.as_ref() else {
                return crate::ui::clipboard::ClipboardDispatch::Complete(
                    request.complete(Err(crate::ui::clipboard::ClipboardError::Unavailable)),
                );
            };
            self.runtime.clipboard.read(state.window.as_ref(), request)
        }
    }

    fn persistence(&self) -> BackbufferPersistence {
        BackbufferPersistence::Transient
    }
}

/// Callback-driven GPU desktop host powered by `winit 0.30` + `wgpu`.
///
/// Mirrors [`crate::surface::softbuffer::SoftbufferHost`] for GPU-accelerated
/// desktop applications: sleeps at 0% CPU via `ControlFlow::Wait` when idle,
/// wakes immediately on OS events or [`HostWaker::wake`], and paces active
/// animations cleanly to the monitor refresh rate without `pump_app_events`
/// polling overhead.
#[derive(Clone, Debug, Default)]
#[must_use]
pub struct WgpuHost {
    window: WindowOptions,
    device: WgpuDeviceOptions,
    texture_cache_budget: Option<usize>,
    target_edit_budget: Option<usize>,
}

impl WindowSurfaceBuilder for WgpuHost {
    fn window_options_mut(&mut self) -> &mut WindowOptions {
        &mut self.window
    }
}

impl VsyncSurfaceBuilder for WgpuHost {
    fn vsync(mut self, enabled: bool) -> Self {
        self.device.present_mode = Some(if enabled {
            PresentMode::AutoVsync
        } else {
            PresentMode::AutoNoVsync
        });
        self
    }
}

impl MsaaSurfaceBuilder for WgpuHost {
    fn msaa(mut self, msaa: Msaa) -> Self {
        self.device.msaa = msaa;
        self
    }
}

impl WgpuHost {
    /// Create a GPU desktop host with the given window title and initial logical size.
    pub fn new(title: impl Into<String>, width: u16, height: u16) -> Self {
        Self::builder().title(title).size(width, height)
    }

    /// Create a chainable GPU desktop host builder.
    pub fn builder() -> Self {
        Self::default()
    }

    /// Request an explicit swapchain present mode.
    pub fn present_mode(mut self, mode: PresentMode) -> Self {
        self.device.present_mode = Some(mode);
        self
    }

    /// Select the GPU adapter power preference.
    pub fn power_preference(mut self, preference: super::PowerPreference) -> Self {
        self.device.power_preference = preference;
        self
    }

    /// Set the desired maximum swapchain frame latency (must be nonzero).
    pub fn maximum_frame_latency(mut self, latency: u32) -> Self {
        self.device.maximum_frame_latency = latency;
        self
    }

    /// Forward an explicit GPU texture cache budget to the default renderer.
    pub fn texture_cache_budget(mut self, bytes: usize) -> Self {
        self.texture_cache_budget = Some(bytes);
        self
    }

    /// Forward an explicit GPU target-edit staging budget to the default renderer.
    pub fn target_edit_budget(mut self, bytes: usize) -> Self {
        self.target_edit_budget = Some(bytes);
        self
    }

    /// Run a mirui [`App`] inside the native desktop event loop.
    pub fn run<F, Build>(self, build: Build) -> Result<(), WgpuSurfaceError>
    where
        F: RendererFactory<WgpuHostSurface> + 'static,
        Build: FnOnce(WgpuHostSurface) -> App<WgpuHostSurface, F> + 'static,
    {
        self.run_with_hooks(move |surface, _waker| build(surface), |_, _| false)
    }

    /// Run a mirui [`App`] with a [`HostWaker`] and per-tick callback.
    pub fn run_with_hooks<F, Build, OnTick>(
        self,
        build: Build,
        on_tick: OnTick,
    ) -> Result<(), WgpuSurfaceError>
    where
        F: RendererFactory<WgpuHostSurface> + 'static,
        Build: FnOnce(WgpuHostSurface, HostWaker) -> App<WgpuHostSurface, F> + 'static,
        OnTick: FnMut(&mut App<WgpuHostSurface, F>, HostTick) -> bool + 'static,
    {
        if self.window.width == 0 || self.window.height == 0 {
            return Err(WgpuSurfaceError::InvalidSize);
        }
        self.device.validate()?;
        let event_loop = EventLoop::<HostWake>::with_user_event()
            .build()
            .map_err(|err| WgpuSurfaceError::Backend(err.to_string()))?;
        let proxy = event_loop.create_proxy();
        let waker = HostWaker::new(proxy.clone());
        let mut runner = WgpuHostRunner {
            window: self.window,
            device: self.device,
            texture_cache_budget: self.texture_cache_budget,
            target_edit_budget: self.target_edit_budget,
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
            .map_err(|err| WgpuSurfaceError::Backend(err.to_string()))?;
        if let Some(error) = runner.error {
            return Err(error);
        }
        Ok(())
    }
}

struct WgpuHostRunner<F, Build, OnTick>
where
    F: RendererFactory<WgpuHostSurface>,
{
    window: WindowOptions,
    device: WgpuDeviceOptions,
    texture_cache_budget: Option<usize>,
    target_edit_budget: Option<usize>,
    #[cfg(target_os = "macos")]
    proxy: EventLoopProxy<HostWake>,
    waker: HostWaker,
    build: Option<Build>,
    on_tick: OnTick,
    app: Option<App<WgpuHostSurface, F>>,
    error: Option<WgpuSurfaceError>,
    woken: bool,
    urgent_input: bool,
    stepped_in_redraw: bool,
    last_tick: Instant,
    next_frame_at: Option<Instant>,
}

impl<F, Build, OnTick> WgpuHostRunner<F, Build, OnTick>
where
    F: RendererFactory<WgpuHostSurface>,
    Build: FnOnce(WgpuHostSurface, HostWaker) -> App<WgpuHostSurface, F>,
    OnTick: FnMut(&mut App<WgpuHostSurface, F>, HostTick) -> bool,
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
                    crate::warn!(target: "mirui::wgpu", "frame render failed: {:?}", error);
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

impl<F, Build, OnTick> ApplicationHandler<HostWake> for WgpuHostRunner<F, Build, OnTick>
where
    F: RendererFactory<WgpuHostSurface>,
    Build: FnOnce(WgpuHostSurface, HostWaker) -> App<WgpuHostSurface, F>,
    OnTick: FnMut(&mut App<WgpuHostSurface, F>, HostTick) -> bool,
{
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.app.is_some() {
            return;
        }
        let attrs = build_window_attributes(&self.window);
        let window = match event_loop.create_window(attrs) {
            Ok(window) => Arc::new(window),
            Err(err) => {
                self.error = Some(WgpuSurfaceError::Backend(err.to_string()));
                event_loop.exit();
                return;
            }
        };
        let surface = match WgpuHostSurface::from_window(
            window,
            &self.window,
            self.device,
            self.texture_cache_budget,
            self.target_edit_budget,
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
                crate::warn!(target: "mirui::wgpu", "initial frame render failed: {:?}", err);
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
