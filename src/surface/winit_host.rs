//! Shared `winit 0.30` desktop host, window chrome, cursor, size, mode, and
//! menu helpers reused by [`super::softbuffer`] and [`super::wgpu_surface`].

use core::time::Duration;
use std::time::Instant;

use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::EventLoopProxy;
use winit::window::{ResizeDirection, Window, WindowAttributes, WindowId};

use super::{
    CursorIcon, MaximizeRequest, ResizeEdge, SurfaceSizeControl, SurfaceSizeError, SurfaceSizeHost,
    SurfaceSizeRequest, WindowChrome, WindowChromeInsets, WindowControl, WindowControlHost,
    WindowMode, WindowModeControl, WindowModeHost, WindowOptions, WindowState,
    WinitWindowModeTracker, service_winit_window_mode, winit_window_mode,
};
use crate::types::Fixed;

/// Maximum per-tick `delta_ns` (100 ms), aligned with `mirui::anim::MAX_FRAME_DT_MS`.
pub(crate) const MAX_TICK_DELTA_NS: u64 = 100_000_000;

/// Fallback monitor refresh rate in millihertz (60 Hz) when the OS reports none.
const DEFAULT_REFRESH_MILLIHERTZ: u32 = 60_000;

#[derive(Clone, Copy, Debug)]
pub(crate) enum HostWake {
    Wake,
    #[cfg(target_os = "macos")]
    Menu {
        generation: u64,
        action: super::native_menu::Action,
    },
}

/// Thread-safe handle that wakes a sleeping desktop event loop
/// ([`super::softbuffer::SoftbufferHost`] or [`super::wgpu_surface::WgpuHost`])
/// from a background thread (file watcher, network task, timer, etc.).
#[derive(Clone, Debug)]
pub struct HostWaker {
    proxy: EventLoopProxy<HostWake>,
}

impl HostWaker {
    pub(crate) fn new(proxy: EventLoopProxy<HostWake>) -> Self {
        Self { proxy }
    }

    /// Request an immediate wakeup of the host event loop.
    /// Returns `false` if the event loop has already exited.
    pub fn wake(&self) -> bool {
        self.proxy.send_event(HostWake::Wake).is_ok()
    }
}

/// Per-iteration context passed to `run_with_hooks` on [`super::softbuffer::SoftbufferHost`]
/// and [`super::wgpu_surface::WgpuHost`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostTick {
    /// `true` when this iteration was triggered by [`HostWaker::wake`].
    pub woken: bool,
    /// Elapsed nanoseconds since the previous tick (capped at 100 ms).
    pub delta_ns: u64,
}

#[inline]
pub(crate) fn refresh_period_from_millihertz(millihertz: Option<u32>) -> Duration {
    let mhz = millihertz
        .filter(|&mhz| (1_000..=1_000_000).contains(&mhz))
        .unwrap_or(DEFAULT_REFRESH_MILLIHERTZ);
    Duration::from_nanos((1_000_000_000_000 / u64::from(mhz)).max(1))
}

#[inline]
pub(crate) fn monitor_frame_period(window: &Window) -> Duration {
    let mhz = window
        .current_monitor()
        .or_else(|| window.primary_monitor())
        .and_then(|monitor| monitor.refresh_rate_millihertz());
    refresh_period_from_millihertz(mhz)
}

/// Compute the next phase-locked frame deadline without accumulating render or timer jitter.
#[inline]
pub(crate) fn next_phase_deadline(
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

/// Convert a host `f64` HiDPI scale factor into `Fixed` preserving fractional
/// Windows/Linux scales (`1.25`, `1.5`, `1.75`, etc.).
#[inline]
pub(crate) fn scale_from_f64(scale: f64) -> Fixed {
    if scale.is_finite() && scale > 0.0 {
        Fixed::from_f32(scale as f32).max(Fixed::from_ratio(1, 4))
    } else {
        Fixed::ONE
    }
}

pub(crate) const fn winit_cursor_icon(cursor: CursorIcon) -> winit::window::CursorIcon {
    match cursor {
        CursorIcon::Default => winit::window::CursorIcon::Default,
        CursorIcon::Pointer => winit::window::CursorIcon::Pointer,
        CursorIcon::Text => winit::window::CursorIcon::Text,
        CursorIcon::ColResize => winit::window::CursorIcon::ColResize,
        CursorIcon::RowResize => winit::window::CursorIcon::RowResize,
        CursorIcon::NwseResize => winit::window::CursorIcon::NwseResize,
        CursorIcon::NeswResize => winit::window::CursorIcon::NeswResize,
        CursorIcon::Grab => winit::window::CursorIcon::Grab,
        CursorIcon::Grabbing => winit::window::CursorIcon::Grabbing,
        CursorIcon::Crosshair => winit::window::CursorIcon::Crosshair,
        CursorIcon::NotAllowed => winit::window::CursorIcon::NotAllowed,
    }
}

pub(crate) const fn winit_resize_direction(edge: ResizeEdge) -> ResizeDirection {
    match edge {
        ResizeEdge::North => ResizeDirection::North,
        ResizeEdge::South => ResizeDirection::South,
        ResizeEdge::East => ResizeDirection::East,
        ResizeEdge::West => ResizeDirection::West,
        ResizeEdge::NorthWest => ResizeDirection::NorthWest,
        ResizeEdge::NorthEast => ResizeDirection::NorthEast,
        ResizeEdge::SouthWest => ResizeDirection::SouthWest,
        ResizeEdge::SouthEast => ResizeDirection::SouthEast,
    }
}

/// Build `winit` [`WindowAttributes`] from [`WindowOptions`], applying
/// platform-appropriate [`WindowChrome`] flags on macOS, Windows, and Linux.
pub(crate) fn build_window_attributes(options: &WindowOptions) -> WindowAttributes {
    let mut attrs = Window::default_attributes()
        .with_title(options.title.clone())
        .with_inner_size(LogicalSize::new(
            f64::from(options.width),
            f64::from(options.height),
        ))
        .with_resizable(options.resizable);
    if let Some((min_w, min_h)) = options.min_size {
        attrs = attrs.with_min_inner_size(LogicalSize::new(f64::from(min_w), f64::from(min_h)));
    }
    if let Some((max_w, max_h)) = options.max_size {
        attrs = attrs.with_max_inner_size(LogicalSize::new(f64::from(max_w), f64::from(max_h)));
    }
    if options.mode == WindowMode::FullscreenDesktop {
        attrs = attrs.with_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
    }
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::WindowAttributesExtMacOS;
        match options.chrome {
            WindowChrome::Standard => {}
            WindowChrome::Integrated { .. } => {
                attrs = attrs
                    .with_titlebar_transparent(true)
                    .with_title_hidden(true)
                    .with_fullsize_content_view(true)
                    .with_movable_by_window_background(false);
            }
            WindowChrome::Borderless => {
                attrs = attrs
                    .with_decorations(false)
                    .with_movable_by_window_background(false);
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        match options.chrome {
            WindowChrome::Standard => {}
            WindowChrome::Integrated { .. } | WindowChrome::Borderless => {
                attrs = attrs.with_decorations(false);
            }
        }
    }
    attrs
}

/// Apply post-creation platform chrome adjustments (macOS traffic-light
/// positioning inside custom-height integrated titlebars).
pub(crate) fn apply_post_create_chrome(window: &Window, chrome: WindowChrome) {
    #[cfg(target_os = "macos")]
    if let Some(ns_window) = super::macos_chrome::ns_window_from_handle(window) {
        super::macos_chrome::apply_chrome(&ns_window, chrome);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (window, chrome);
}

/// Attach macOS native Edit menu responder (`Cmd+C/V/X/A`) routing through
/// `EventLoopProxy<HostWake>`.
#[cfg(target_os = "macos")]
pub(crate) fn attach_macos_menu(
    window: &Window,
    proxy: EventLoopProxy<HostWake>,
    generation: u64,
) -> Option<super::native_menu::Registration> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let mtm = objc2::MainThreadMarker::new()?;
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: `window` owns this live `NSView` on the main thread; `Registration`
    // retains it and detaches its responder link on drop before window teardown.
    let view = unsafe {
        objc2::rc::Retained::<objc2_app_kit::NSResponder>::retain(handle.ns_view.as_ptr().cast())
    }?;
    Some(super::native_menu::Registration::new(
        &view,
        move |action| {
            if proxy
                .send_event(HostWake::Menu { generation, action })
                .is_err()
            {
                crate::warn!(target: "mirui::clipboard", "native menu event loop unavailable");
            }
        },
        mtm,
    ))
}

/// Shared desktop `winit` controller managing chrome insets, glass corner radius,
/// deduplicated cursors, `WindowControl`, `WindowModeControl`, and `SurfaceSizeControl`.
pub(crate) struct WinitWindowController {
    chrome: WindowChrome,
    cursor: CursorIcon,
    focused: bool,
    cached_chrome_insets: WindowChromeInsets,
    cached_screen_radius: Fixed,
    window_control_host: Option<WindowControlHost>,
    window_mode_host: Option<WindowModeHost>,
    window_mode_tracker: WinitWindowModeTracker,
    size_host: Option<SurfaceSizeHost>,
    pending_size: Option<(SurfaceSizeRequest, u64, WindowId)>,
    resize_revision: u64,
    observed_size_revision: u64,
    close_requested: bool,
    last_window_theme: Option<Option<crate::ui::ColorScheme>>,
}

impl WinitWindowController {
    pub(crate) fn new(chrome: WindowChrome) -> Self {
        Self {
            chrome,
            cursor: CursorIcon::Default,
            focused: true,
            cached_chrome_insets: WindowChromeInsets::ZERO,
            cached_screen_radius: Fixed::ZERO,
            window_control_host: None,
            window_mode_host: None,
            window_mode_tracker: WinitWindowModeTracker::default(),
            size_host: None,
            pending_size: None,
            resize_revision: 0,
            observed_size_revision: 0,
            close_requested: false,
            last_window_theme: None,
        }
    }

    pub(crate) fn set_window_theme(
        &mut self,
        window: &Window,
        scheme: Option<crate::ui::ColorScheme>,
    ) {
        if self.last_window_theme == Some(scheme) {
            return;
        }
        self.last_window_theme = Some(scheme);
        window.set_theme(scheme.map(super::winit_input::winit_theme_from_color_scheme));
    }

    #[inline]
    pub(crate) fn bump_resize_revision(&mut self) {
        self.resize_revision = self.resize_revision.wrapping_add(1);
    }

    #[cfg(feature = "wgpu")]
    #[inline]
    pub(crate) fn needs_size_feedback(&self) -> bool {
        self.pending_size.is_some() || self.observed_size_revision != self.resize_revision
    }

    #[inline]
    pub(crate) fn is_close_requested(&self) -> bool {
        self.close_requested
    }

    #[inline]
    pub(crate) fn take_close_requested(&mut self) -> bool {
        core::mem::take(&mut self.close_requested)
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.close_requested
            || self.window_mode_tracker.has_in_flight()
            || self
                .window_mode_host
                .as_ref()
                .is_some_and(WindowModeHost::has_pending)
            || self
                .window_control_host
                .as_ref()
                .is_some_and(WindowControlHost::has_pending)
    }

    /// Re-query platform chrome insets and window corner radius on lifecycle
    /// changes (init, resize, scale change, fullscreen transition). Zero work
    /// in `Standard` or `Borderless` chrome modes.
    pub(crate) fn refresh_chrome_metrics(&mut self, window: &Window) {
        if !matches!(self.chrome, WindowChrome::Integrated { .. }) {
            self.cached_chrome_insets = WindowChromeInsets::ZERO;
            self.cached_screen_radius = Fixed::ZERO;
            return;
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(ns_window) = super::macos_chrome::ns_window_from_handle(window) {
                self.cached_chrome_insets =
                    super::macos_chrome::measure_chrome_insets(&ns_window, self.chrome);
                self.cached_screen_radius =
                    super::macos_chrome::window_corner_radius(&ns_window, self.chrome);
                return;
            }
            let is_fs = window.fullscreen().is_some();
            self.cached_chrome_insets = WindowChromeInsets {
                titlebar_height: Fixed::from_int(i32::from(
                    self.chrome.effective_titlebar_height(),
                )),
                leading: if is_fs {
                    Fixed::ZERO
                } else {
                    Fixed::from_int(super::macos_chrome::DEFAULT_MACOS_LEADING_INSET)
                },
                trailing: Fixed::ZERO,
            };
            self.cached_screen_radius = if is_fs {
                Fixed::ZERO
            } else {
                Fixed::from_int(super::macos_chrome::DEFAULT_MACOS_CORNER_RADIUS)
            };
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = window;
            self.cached_chrome_insets = WindowChromeInsets {
                titlebar_height: Fixed::from_int(i32::from(
                    self.chrome.effective_titlebar_height(),
                )),
                leading: Fixed::ZERO,
                trailing: Fixed::ZERO,
            };
            self.cached_screen_radius = Fixed::ZERO;
        }
    }

    #[inline]
    pub(crate) fn chrome_insets(&self) -> WindowChromeInsets {
        self.cached_chrome_insets
    }

    #[inline]
    pub(crate) fn screen_radius(&self) -> Fixed {
        self.cached_screen_radius
    }

    pub(crate) fn set_cursor(&mut self, window: &Window, cursor: CursorIcon) {
        if self.cursor != cursor {
            self.cursor = cursor;
            window.set_cursor(winit_cursor_icon(cursor));
        }
    }

    pub(crate) fn window_control(&mut self, window: &Window) -> WindowControl {
        let initial = self.snapshot_state(window);
        self.window_control_host
            .get_or_insert_with(|| WindowControlHost::new(initial))
            .control()
    }

    pub(crate) fn window_mode_control(&mut self, window: &Window) -> WindowModeControl {
        let initial = winit_window_mode(window);
        self.window_mode_host
            .get_or_insert_with(|| WindowModeHost::new(initial))
            .control()
    }

    pub(crate) fn size_control(
        &mut self,
        window: &Window,
        logical: (u16, u16),
    ) -> Option<SurfaceSizeControl> {
        if window.fullscreen().is_some() {
            return None;
        }
        Some(
            self.size_host
                .get_or_insert_with(|| SurfaceSizeHost::new(logical.0, logical.1))
                .control(),
        )
    }

    fn snapshot_state(&self, window: &Window) -> WindowState {
        let fullscreen = winit_window_mode(window) == WindowMode::FullscreenDesktop;
        WindowState {
            focused: self.focused,
            maximized: window.is_maximized(),
            minimized: window.is_minimized().unwrap_or(false),
            fullscreen,
            chrome: self.chrome,
            chrome_insets: self.cached_chrome_insets,
            available: true,
        }
    }

    pub(crate) fn sync_state(&mut self, window: &Window) {
        self.refresh_chrome_metrics(window);
        let snap = self.snapshot_state(window);
        if let Some(host) = self.window_control_host.as_ref() {
            host.observe_state(|state| *state = snap);
        }
        if let Some(host) = self.window_mode_host.as_ref() {
            self.window_mode_tracker
                .observe(host, winit_window_mode(window));
        }
    }

    pub(crate) fn on_window_event(&mut self, window: &Window, event: &WindowEvent) {
        match event {
            WindowEvent::Focused(focused) => {
                self.focused = *focused;
                if let Some(host) = self.window_control_host.as_ref() {
                    let focused = *focused;
                    host.observe_state(|state| state.focused = focused);
                }
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.bump_resize_revision();
                #[cfg(target_os = "macos")]
                if matches!(self.chrome, WindowChrome::Integrated { .. })
                    && let Some(ns_window) = super::macos_chrome::ns_window_from_handle(window)
                {
                    super::macos_chrome::layout_traffic_lights(&ns_window, self.chrome);
                }
                self.sync_state(window);
            }
            _ => {}
        }
    }

    /// Drain pending [`WindowControl`] commands synchronously (called on user
    /// gestures and frame boundaries). Returns `true` if close was requested.
    pub(crate) fn service_window_control(&mut self, window: &Window) -> bool {
        let Some(host) = self.window_control_host.as_ref() else {
            return false;
        };
        let mut state_dirty = false;
        if let Some(title) = host.take_title() {
            window.set_title(&title);
        }
        if host.take_minimize() {
            window.set_minimized(true);
            state_dirty = true;
        }
        if let Some(req) = host.take_maximize() {
            match req {
                MaximizeRequest::Set(val) => {
                    window.set_maximized(val);
                    state_dirty = true;
                }
                MaximizeRequest::Toggle => {
                    window.set_maximized(!window.is_maximized());
                    state_dirty = true;
                }
                MaximizeRequest::TitlebarDoubleClick => {
                    #[cfg(target_os = "macos")]
                    {
                        if let Some(ns_window) = super::macos_chrome::ns_window_from_handle(window)
                        {
                            if super::macos_chrome::perform_titlebar_double_click(&ns_window) {
                                state_dirty = true;
                            }
                        } else {
                            window.set_maximized(!window.is_maximized());
                            state_dirty = true;
                        }
                    }
                    #[cfg(not(target_os = "macos"))]
                    {
                        window.set_maximized(!window.is_maximized());
                        state_dirty = true;
                    }
                }
            }
        }
        if host.take_drag() {
            #[cfg(target_os = "macos")]
            {
                if let Some(ns_window) = super::macos_chrome::ns_window_from_handle(window) {
                    let _ = super::macos_chrome::perform_window_drag(&ns_window);
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = window.drag_window();
            }
        }
        if let Some(edge) = host.take_resize() {
            let _ = window.drag_resize_window(winit_resize_direction(edge));
        }
        if host.take_close() {
            self.close_requested = true;
            return true;
        }
        if state_dirty {
            self.sync_state(window);
        }
        false
    }

    pub(crate) fn service_window_mode(&mut self, window: Option<&Window>) {
        let Some(host) = self.window_mode_host.as_mut() else {
            return;
        };
        let Some(window) = window else {
            self.window_mode_tracker
                .fail_in_flight(host, super::WindowModeError::Unavailable);
            if let Some(request) = host.take_request() {
                host.complete(request, Err(super::WindowModeError::Unavailable));
            }
            return;
        };
        service_winit_window_mode(window, host, &mut self.window_mode_tracker);
    }

    pub(crate) fn observe_size_feedback(&mut self, window: &Window, logical: (u16, u16)) {
        if self.size_host.is_none() {
            return;
        }
        if self.pending_size.is_none() && self.observed_size_revision == self.resize_revision {
            return;
        }
        let window_id = window.id();
        self.observed_size_revision = self.resize_revision;
        let Some(host) = self.size_host.as_ref() else {
            return;
        };
        host.observe_size(logical.0, logical.1);
        if let Some((request, revision, original_window)) = self.pending_size {
            if original_window != window_id {
                self.pending_size = None;
                host.defer(request);
            } else if request.size() == logical || revision != self.resize_revision {
                self.pending_size = None;
                host.complete(request, Ok(logical));
            }
        }
    }

    pub(crate) fn service_size_request(
        &mut self,
        window: &Window,
        max_physical_dim: u32,
        on_immediate_resize: impl FnOnce(winit::dpi::PhysicalSize<u32>) -> (u16, u16),
    ) {
        if self.size_host.is_none() || self.pending_size.is_some() {
            return;
        }
        if window.is_minimized() == Some(true) {
            return;
        }
        let Some(host) = self.size_host.as_ref() else {
            return;
        };
        let Some(request) = host.take_request() else {
            return;
        };
        if window.fullscreen().is_some() || window.is_maximized() {
            host.complete(request, Err(SurfaceSizeError::Restricted));
            return;
        }
        let size = request.size();
        let scale = window.scale_factor();
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let est_w = (f64::from(size.0) * scale).round().max(1.0) as u32;
        let est_h = (f64::from(size.1) * scale).round().max(1.0) as u32;
        let limit = max_physical_dim.min(u32::from(u16::MAX));
        if est_w > limit || est_h > limit {
            host.complete(request, Err(SurfaceSizeError::Restricted));
            return;
        }
        let window_id = window.id();
        let logical = LogicalSize::new(f64::from(size.0), f64::from(size.1));
        if let Some(actual) = window.request_inner_size(logical) {
            let resolved = on_immediate_resize(actual);
            if let Some(host) = self.size_host.as_ref() {
                host.complete(request, Ok(resolved));
            }
        } else {
            self.pending_size = Some((request, self.resize_revision, window_id));
        }
    }
}
