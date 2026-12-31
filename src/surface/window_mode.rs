//! Optional runtime window-mode requests (windowed / borderless fullscreen)
//! with reactive state feedback.

use ::core::cell::Cell;
use alloc::rc::Rc;

use super::WindowMode;
use crate::core::model::{BindType, BindingOwner, SharedValue};
use crate::core::reactive::Signal;

/// A runtime window-mode request could not be applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowModeError {
    Unavailable,
    Backend,
}

/// Actual window mode and the latest runtime request status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowModeState {
    pub actual: WindowMode,
    pub requested: Option<WindowMode>,
    pub error: Option<WindowModeError>,
    pub available: bool,
}

/// Opaque request returned to the owning surface host for execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowModeRequest {
    generation: u64,
    mode: WindowMode,
}

impl WindowModeRequest {
    pub const fn mode(self) -> WindowMode {
        self.mode
    }
}

struct Shared {
    state: Signal<WindowModeState>,
    pending: Cell<Option<WindowModeRequest>>,
    generation: Cell<u64>,
    alive: Cell<bool>,
}

impl Shared {
    fn publish(&self, state: WindowModeState) {
        if self.state.get_untracked() != state {
            self.state.set(state);
        }
    }
}

/// Cloneable runtime window-mode controller installed as a World resource by
/// [`crate::app::App::builder`] when supported by the active [`super::Surface`].
///
/// Systems, events, and views can read `res!(WindowModeControl)` or
/// `model!(WindowModeControl)` to switch between windowed and borderless
/// fullscreen without touching raw platform window handles.
#[derive(Clone)]
pub struct WindowModeControl(Rc<Shared>);

impl WindowModeControl {
    /// Record the latest desired window mode. Acceptance schedules execution on
    /// the owning surface host (or synchronously inside a Web user gesture).
    pub fn request_mode(&self, mode: WindowMode) -> Result<(), WindowModeError> {
        if !self.0.alive.get() {
            return Err(WindowModeError::Unavailable);
        }
        let mut state = self.0.state.get_untracked();
        if state.requested == Some(mode) {
            return Ok(());
        }
        let generation = self.0.generation.get().wrapping_add(1);
        self.0.generation.set(generation);
        state.error = None;
        if state.actual == mode && state.requested.is_none() {
            self.0.pending.set(None);
            state.requested = None;
        } else {
            self.0
                .pending
                .set(Some(WindowModeRequest { generation, mode }));
            state.requested = Some(mode);
        }
        self.0.publish(state);
        Ok(())
    }

    /// Flip between [`WindowMode::Windowed`] and [`WindowMode::FullscreenDesktop`],
    /// returning the newly requested target mode.
    pub fn toggle_fullscreen(&self) -> Result<WindowMode, WindowModeError> {
        let state = self.state_untracked();
        if !state.available {
            return Err(WindowModeError::Unavailable);
        }
        let current = state.requested.unwrap_or(state.actual);
        let next = match current {
            WindowMode::Windowed => WindowMode::FullscreenDesktop,
            WindowMode::FullscreenDesktop => WindowMode::Windowed,
        };
        self.request_mode(next)?;
        Ok(next)
    }

    /// Reactively observe actual window mode, pending transition, and host errors.
    pub fn state(&self) -> WindowModeState {
        let mut state = self.0.state.get();
        if !self.0.alive.get() {
            state.available = false;
            state.requested = None;
            state.error = Some(WindowModeError::Unavailable);
        }
        state
    }

    /// Non-subscribing snapshot of the current window-mode state.
    pub fn state_untracked(&self) -> WindowModeState {
        let mut state = self.0.state.get_untracked();
        if !self.0.alive.get() {
            state.available = false;
            state.requested = None;
            state.error = Some(WindowModeError::Unavailable);
        }
        state
    }

    /// Reactively reports whether the host window is currently fullscreen.
    pub fn is_fullscreen(&self) -> bool {
        self.state().actual == WindowMode::FullscreenDesktop
    }
}

impl BindType for WindowModeControl {
    type Shared = Self;
}

impl SharedValue for WindowModeControl {
    fn binding_owner(&self) -> BindingOwner {
        BindingOwner::unbound()
    }
}

/// Owner-thread endpoint for a surface supporting runtime window-mode changes.
pub struct WindowModeHost(Rc<Shared>);

impl WindowModeHost {
    pub fn new(initial: WindowMode) -> Self {
        Self(Rc::new(Shared {
            state: Signal::new(WindowModeState {
                actual: initial,
                requested: None,
                error: None,
                available: true,
            }),
            pending: Cell::new(None),
            generation: Cell::new(0),
            alive: Cell::new(true),
        }))
    }

    pub fn control(&self) -> WindowModeControl {
        WindowModeControl(self.0.clone())
    }

    /// Take the latest pending request once; superseded requests are skipped.
    pub fn take_request(&self) -> Option<WindowModeRequest> {
        self.0.pending.take()
    }

    #[cfg(any(
        feature = "softbuffer",
        all(feature = "wgpu", not(any(target_os = "android", target_os = "ios")))
    ))]
    pub(crate) fn has_pending(&self) -> bool {
        self.0.pending.get().is_some()
    }

    /// Take the latest pending request only when `predicate` accepts its target
    /// mode, leaving non-matching requests queued for a later boundary (such as
    /// a browser user-gesture callback).
    pub fn take_request_if(
        &self,
        predicate: impl FnOnce(WindowMode) -> bool,
    ) -> Option<WindowModeRequest> {
        let request = self.0.pending.get()?;
        if predicate(request.mode) {
            self.0.pending.set(None);
            Some(request)
        } else {
            None
        }
    }

    /// Publish an externally observed mode change (e.g. pressing Esc in browser
    /// fullscreen or clicking the OS window green button).
    pub fn observe_mode(&self, mode: WindowMode) {
        let mut state = self.0.state.get_untracked();
        state.actual = mode;
        // Preserve any queued request that has not yet been taken and submitted
        // to the host (e.g. cancelling an in-flight fullscreen transition back
        // to Windowed while actual is still Windowed).
        if self.0.pending.get().is_none() && state.requested == Some(mode) {
            state.requested = None;
        }
        self.0.publish(state);
    }

    /// Complete an executed request. Outdated completions are ignored.
    pub fn complete(
        &self,
        request: WindowModeRequest,
        result: Result<WindowMode, WindowModeError>,
    ) {
        if request.generation != self.0.generation.get() {
            return;
        }
        let mut state = self.0.state.get_untracked();
        if state.requested != Some(request.mode) {
            return;
        }
        self.0.pending.set(None);
        state.requested = None;
        state.error = match result {
            Ok(actual) => {
                state.actual = actual;
                None
            }
            Err(error) => Some(error),
        };
        self.0.publish(state);
    }
}

impl Drop for WindowModeHost {
    fn drop(&mut self) {
        self.0.alive.set(false);
        self.0.pending.set(None);
        if Rc::strong_count(&self.0) <= 1 {
            return;
        }
        let Some(state) = self.0.state.try_get_untracked() else {
            return;
        };
        let mut next = state;
        next.available = false;
        next.requested = None;
        next.error = Some(WindowModeError::Unavailable);
        if state != next {
            let _ = self.0.state.try_set(next);
        }
    }
}

/// Bounded timeout for asynchronous desktop window-mode transitions (such as
/// macOS Spaces or Wayland compositor fullscreen animations) before reporting
/// an OS-ignored/rejected request as [`WindowModeError::Backend`].
#[cfg(any(
    test,
    feature = "softbuffer",
    all(feature = "wgpu", not(any(target_os = "android", target_os = "ios")))
))]
pub(crate) const ASYNC_WINDOW_MODE_TIMEOUT: ::core::time::Duration =
    ::core::time::Duration::from_secs(2);

/// Tracks an in-flight asynchronous desktop window-mode request so OS-ignored
/// or rejected transitions time out cleanly instead of wedging forever.
#[cfg(any(
    test,
    feature = "softbuffer",
    all(feature = "wgpu", not(any(target_os = "android", target_os = "ios")))
))]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct WinitWindowModeTracker {
    in_flight: Option<(WindowModeRequest, web_time::Instant)>,
}

#[cfg(any(
    test,
    feature = "softbuffer",
    all(feature = "wgpu", not(any(target_os = "android", target_os = "ios")))
))]
impl WinitWindowModeTracker {
    pub(crate) fn observe(&mut self, host: &WindowModeHost, observed: WindowMode) {
        if let Some((request, _)) = self.in_flight
            && request.mode() == observed
        {
            self.in_flight = None;
            host.complete(request, Ok(observed));
        }
        host.observe_mode(observed);
    }

    #[cfg(any(
        feature = "softbuffer",
        all(feature = "wgpu", not(any(target_os = "android", target_os = "ios")))
    ))]
    pub(crate) fn fail_in_flight(&mut self, host: &WindowModeHost, error: WindowModeError) {
        if let Some((request, _)) = self.in_flight.take() {
            host.complete(request, Err(error));
        }
    }

    #[cfg(any(
        feature = "softbuffer",
        all(feature = "wgpu", not(any(target_os = "android", target_os = "ios")))
    ))]
    pub(crate) fn has_in_flight(&self) -> bool {
        self.in_flight.is_some()
    }
}

/// Service a pending window-mode request through an asynchronous host actuator
/// without immediately reading back or claiming completion; settlement occurs
/// when `observe` later sees the target mode or once `timeout` elapses without
/// the host transitioning.
#[cfg(any(
    test,
    feature = "softbuffer",
    all(feature = "wgpu", not(any(target_os = "android", target_os = "ios")))
))]
pub(crate) fn service_async_window_mode(
    tracker: &mut WinitWindowModeTracker,
    host: &mut WindowModeHost,
    observed: WindowMode,
    now: web_time::Instant,
    timeout: ::core::time::Duration,
    apply: impl FnOnce(WindowMode) -> Result<(), WindowModeError>,
) {
    if let Some(request) = host.take_request() {
        match apply(request.mode()) {
            Ok(()) => {
                tracker.in_flight = Some((request, now));
            }
            Err(error) => {
                tracker.in_flight = None;
                host.complete(request, Err(error));
            }
        }
        return;
    }
    if let Some((request, started)) = tracker.in_flight {
        if observed == request.mode() {
            tracker.in_flight = None;
            host.complete(request, Ok(observed));
            host.observe_mode(observed);
            return;
        }
        if now.saturating_duration_since(started) >= timeout {
            tracker.in_flight = None;
            host.observe_mode(observed);
            host.complete(request, Err(WindowModeError::Backend));
            return;
        }
    }
    host.observe_mode(observed);
}

#[cfg(any(
    feature = "softbuffer",
    all(feature = "wgpu", not(any(target_os = "android", target_os = "ios")))
))]
pub(crate) fn winit_window_mode(window: &winit::window::Window) -> WindowMode {
    if window.fullscreen().is_some() {
        WindowMode::FullscreenDesktop
    } else {
        WindowMode::Windowed
    }
}

#[cfg(any(
    feature = "softbuffer",
    all(feature = "wgpu", not(any(target_os = "android", target_os = "ios")))
))]
pub(crate) fn service_winit_window_mode(
    window: &winit::window::Window,
    host: &mut WindowModeHost,
    tracker: &mut WinitWindowModeTracker,
) {
    let observed = winit_window_mode(window);
    service_async_window_mode(
        tracker,
        host,
        observed,
        web_time::Instant::now(),
        ASYNC_WINDOW_MODE_TIMEOUT,
        |mode| {
            let target = match mode {
                WindowMode::Windowed => None,
                WindowMode::FullscreenDesktop => Some(winit::window::Fullscreen::Borderless(None)),
            };
            window.set_fullscreen(target);
            Ok(())
        },
    );
}

#[cfg(any(feature = "sdl", feature = "sdl-gpu"))]
pub(crate) fn sdl_window_mode(window: &sdl2::video::Window) -> WindowMode {
    match window.fullscreen_state() {
        sdl2::video::FullscreenType::Off => WindowMode::Windowed,
        _ => WindowMode::FullscreenDesktop,
    }
}

#[cfg(any(feature = "sdl", feature = "sdl-gpu"))]
pub(crate) fn apply_sdl_window_mode(
    window: &mut sdl2::video::Window,
    mode: WindowMode,
) -> Result<WindowMode, WindowModeError> {
    let target = match mode {
        WindowMode::Windowed => sdl2::video::FullscreenType::Off,
        WindowMode::FullscreenDesktop => sdl2::video::FullscreenType::Desktop,
    };
    window
        .set_fullscreen(target)
        .map_err(|_| WindowModeError::Backend)?;
    Ok(sdl_window_mode(window))
}

#[cfg(test)]
#[path = "../../tests/unit/surface/window_mode.rs"]
mod tests;
