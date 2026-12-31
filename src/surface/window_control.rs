//! Unified runtime desktop window controller and reactive window state.
//!
//! Systems, events, and `#[compose]` views can read `res!(WindowControl)` (or
//! `model!(WindowControl)`) to update the window title, minimize, toggle
//! maximize/zoom, close, initiate native window dragging/resizing, or react
//! to focus/maximized/fullscreen/chrome-inset changes without touching raw
//! platform handles or `World`.

use alloc::rc::Rc;
use alloc::string::String;
use core::cell::{Cell, RefCell};

use super::{WindowChrome, WindowChromeInsets};
use crate::core::model::{BindType, BindingOwner, SharedValue};
use crate::core::reactive::Signal;

/// Window border or corner edge used for [`WindowControl::start_resize`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeEdge {
    North,
    South,
    East,
    West,
    NorthWest,
    NorthEast,
    SouthWest,
    SouthEast,
}

/// Requested maximize/zoom or titlebar double-click operation drained by the
/// owning surface host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaximizeRequest {
    Set(bool),
    Toggle,
    TitlebarDoubleClick,
}

/// Live window state observed reactively via [`WindowControl::state`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowState {
    pub focused: bool,
    pub maximized: bool,
    pub minimized: bool,
    pub fullscreen: bool,
    pub chrome: WindowChrome,
    pub chrome_insets: WindowChromeInsets,
    pub available: bool,
}

struct Shared {
    state: Signal<WindowState>,
    pending_title: RefCell<Option<String>>,
    pending_minimize: Cell<bool>,
    pending_maximize: Cell<Option<MaximizeRequest>>,
    pending_close: Cell<bool>,
    pending_drag: Cell<bool>,
    pending_resize: Cell<Option<ResizeEdge>>,
    alive: Cell<bool>,
}

impl Shared {
    fn publish(&self, state: WindowState) {
        if self.state.get_untracked() != state {
            self.state.set(state);
        }
    }
}

/// Cloneable high-level desktop window controller installed as a World resource
/// by [`crate::app::App::builder`] when supported by the active [`super::Surface`].
#[derive(Clone)]
pub struct WindowControl(Rc<Shared>);

impl WindowControl {
    /// Update the native window title (coalesced: the latest title wins).
    pub fn set_title(&self, title: impl Into<String>) {
        if !self.0.alive.get() {
            return;
        }
        *self.0.pending_title.borrow_mut() = Some(title.into());
    }

    /// Minimize / iconify the native window.
    pub fn minimize(&self) {
        if !self.0.alive.get() {
            return;
        }
        self.0.pending_minimize.set(true);
    }

    /// Explicitly maximize or restore the native window.
    pub fn set_maximized(&self, maximized: bool) {
        if !self.0.alive.get() {
            return;
        }
        self.0
            .pending_maximize
            .set(Some(MaximizeRequest::Set(maximized)));
    }

    /// Toggle between maximized/zoomed and restored window geometry.
    pub fn toggle_maximize(&self) {
        if !self.0.alive.get() {
            return;
        }
        self.0.pending_maximize.set(Some(MaximizeRequest::Toggle));
    }

    /// Execute the platform's native titlebar double-click action
    /// (respects macOS `AppleActionOnDoubleClick` — zoom, minimize, or no-op —
    /// and toggles maximize on other desktop platforms).
    pub fn titlebar_double_click(&self) {
        if !self.0.alive.get() {
            return;
        }
        self.0
            .pending_maximize
            .set(Some(MaximizeRequest::TitlebarDoubleClick));
    }

    /// Request closing the native window cleanly.
    pub fn request_close(&self) {
        if !self.0.alive.get() {
            return;
        }
        self.0.pending_close.set(true);
    }

    /// Start a native OS window drag (intended to be called during a primary pointer press).
    pub fn start_drag(&self) {
        if !self.0.alive.get() {
            return;
        }
        self.0.pending_drag.set(true);
    }

    /// Start a native OS interactive window resize along `edge`.
    pub fn start_resize(&self, edge: ResizeEdge) {
        if !self.0.alive.get() {
            return;
        }
        self.0.pending_resize.set(Some(edge));
    }

    /// Reactively observe the live [`WindowState`].
    pub fn state(&self) -> WindowState {
        let mut state = self.0.state.get();
        if !self.0.alive.get() {
            state.available = false;
        }
        state
    }

    /// Non-subscribing snapshot of the current [`WindowState`].
    pub fn state_untracked(&self) -> WindowState {
        let mut state = self.0.state.get_untracked();
        if !self.0.alive.get() {
            state.available = false;
        }
        state
    }

    /// Reactively reports whether the host window currently has OS focus.
    pub fn is_focused(&self) -> bool {
        self.state().focused
    }

    /// Reactively reports whether the host window is maximized.
    pub fn is_maximized(&self) -> bool {
        self.state().maximized
    }

    /// Reactively reports whether the host window is fullscreen.
    pub fn is_fullscreen(&self) -> bool {
        self.state().fullscreen
    }

    /// Reactively read the current integrated titlebar insets.
    pub fn chrome_insets(&self) -> WindowChromeInsets {
        self.state().chrome_insets
    }
}

impl BindType for WindowControl {
    type Shared = Self;
}

impl SharedValue for WindowControl {
    fn binding_owner(&self) -> BindingOwner {
        BindingOwner::unbound()
    }
}

/// Owner-thread endpoint paired with [`WindowControl`] inside desktop surfaces.
pub struct WindowControlHost(Rc<Shared>);

impl WindowControlHost {
    pub fn new(mut initial: WindowState) -> Self {
        initial.available = true;
        Self(Rc::new(Shared {
            state: Signal::new(initial),
            pending_title: RefCell::new(None),
            pending_minimize: Cell::new(false),
            pending_maximize: Cell::new(None),
            pending_close: Cell::new(false),
            pending_drag: Cell::new(false),
            pending_resize: Cell::new(None),
            alive: Cell::new(true),
        }))
    }

    pub fn control(&self) -> WindowControl {
        WindowControl(self.0.clone())
    }

    /// Mutate and publish observed OS window state when changed.
    pub fn observe_state(&self, update: impl FnOnce(&mut WindowState)) {
        let mut state = self.0.state.get_untracked();
        update(&mut state);
        state.available = true;
        self.0.publish(state);
    }

    /// Returns `true` when any pending window action awaits execution.
    pub fn has_pending(&self) -> bool {
        self.0.pending_minimize.get()
            || self.0.pending_maximize.get().is_some()
            || self.0.pending_close.get()
            || self.0.pending_drag.get()
            || self.0.pending_resize.get().is_some()
            || self.0.pending_title.borrow().is_some()
    }

    pub fn take_title(&self) -> Option<String> {
        self.0.pending_title.borrow_mut().take()
    }

    pub fn take_minimize(&self) -> bool {
        self.0.pending_minimize.replace(false)
    }

    pub fn take_maximize(&self) -> Option<MaximizeRequest> {
        self.0.pending_maximize.take()
    }

    pub fn take_close(&self) -> bool {
        self.0.pending_close.replace(false)
    }

    pub fn take_drag(&self) -> bool {
        self.0.pending_drag.replace(false)
    }

    pub fn take_resize(&self) -> Option<ResizeEdge> {
        self.0.pending_resize.take()
    }
}

impl Drop for WindowControlHost {
    fn drop(&mut self) {
        self.0.alive.set(false);
        self.0.pending_title.borrow_mut().take();
        self.0.pending_minimize.set(false);
        self.0.pending_maximize.set(None);
        self.0.pending_close.set(false);
        self.0.pending_drag.set(false);
        self.0.pending_resize.set(None);
        if Rc::strong_count(&self.0) <= 1 {
            return;
        }
        let Some(state) = self.0.state.try_get_untracked() else {
            return;
        };
        let mut next = state;
        next.available = false;
        if state != next {
            let _ = self.0.state.try_set(next);
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/surface/window_control.rs"]
mod tests;
