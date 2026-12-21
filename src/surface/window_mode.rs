//! Optional runtime window-mode requests (windowed / borderless fullscreen)
//! with reactive state feedback.

use alloc::rc::Rc;
use core::cell::Cell;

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

    /// Publish an externally observed mode change (e.g. pressing Esc in browser
    /// fullscreen or clicking the OS window green button).
    pub fn observe_mode(&self, mode: WindowMode) {
        let mut state = self.0.state.get_untracked();
        state.actual = mode;
        if state.requested == Some(mode) {
            state.requested = None;
            self.0.pending.set(None);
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
    }
}

#[cfg(test)]
#[path = "../../tests/unit/surface/window_mode.rs"]
mod tests;
