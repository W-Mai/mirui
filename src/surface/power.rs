//! Optional host power-level controller with reactive state feedback.

use alloc::rc::Rc;
use core::cell::Cell;

use crate::app::power::PowerLevel;
use crate::core::reactive::Signal;

/// Error reported when a host power-level request cannot be applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerError {
    Unavailable,
    UnsupportedLevel,
    Backend,
}

/// Actual platform power level and latest pending request status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerState {
    pub actual: PowerLevel,
    pub requested: Option<PowerLevel>,
    pub error: Option<PowerError>,
    pub available: bool,
}

/// Opaque power-level request handed to the owning display/board host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerRequest {
    generation: u64,
    level: PowerLevel,
}

impl PowerRequest {
    #[inline]
    pub const fn level(self) -> PowerLevel {
        self.level
    }
}

struct Shared {
    state: Signal<PowerState>,
    pending: Cell<Option<PowerRequest>>,
    generation: Cell<u64>,
    alive: Cell<bool>,
}

impl Shared {
    fn publish(&self, state: PowerState) {
        if self.state.get_untracked() != state {
            self.state.set(state);
        }
    }
}

/// Cloneable controller for coordinating runtime power-level transitions with a surface host.
#[derive(Clone)]
pub struct PowerControl(Rc<Shared>);

impl PowerControl {
    /// Request a platform power-level transition.
    pub fn request_level(&self, level: PowerLevel) -> Result<(), PowerError> {
        if !self.0.alive.get() {
            return Err(PowerError::Unavailable);
        }
        let mut state = self.0.state.get_untracked();
        if state.requested == Some(level) {
            return Ok(());
        }
        let generation = self.0.generation.get().wrapping_add(1);
        self.0.generation.set(generation);
        state.error = None;
        if state.actual == level && state.requested.is_none() {
            self.0.pending.set(None);
            state.requested = None;
        } else {
            self.0.pending.set(Some(PowerRequest { generation, level }));
            state.requested = Some(level);
        }
        self.0.publish(state);
        Ok(())
    }

    /// Observe actual platform power state reactively.
    pub fn state(&self) -> PowerState {
        let mut state = self.0.state.get();
        if !self.0.alive.get() {
            state.available = false;
            state.requested = None;
            state.error = Some(PowerError::Unavailable);
        }
        state
    }

    /// Observe actual platform power state without subscribing the active reactive owner.
    pub fn state_untracked(&self) -> PowerState {
        let mut state = self.0.state.get_untracked();
        if !self.0.alive.get() {
            state.available = false;
            state.requested = None;
            state.error = Some(PowerError::Unavailable);
        }
        state
    }
}

/// Owner-thread endpoint for a power-managed [`Surface`][super::Surface].
pub struct PowerHost(Rc<Shared>);

impl PowerHost {
    pub fn new(initial: PowerLevel) -> Self {
        Self(Rc::new(Shared {
            state: Signal::new(PowerState {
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

    pub fn control(&self) -> PowerControl {
        PowerControl(self.0.clone())
    }

    pub fn take_request(&self) -> Option<PowerRequest> {
        self.0.pending.take()
    }

    pub fn observe_level(&self, level: PowerLevel) {
        let mut state = self.0.state.get_untracked();
        state.actual = level;
        self.0.publish(state);
    }

    pub fn complete(&self, request: PowerRequest, result: Result<PowerLevel, PowerError>) {
        if request.generation != self.0.generation.get() {
            return;
        }
        let mut state = self.0.state.get_untracked();
        if state.requested != Some(request.level) {
            return;
        }
        self.0.pending.set(None);
        state.requested = None;
        state.error = match result {
            Ok(actual) => {
                state.actual = actual;
                (request.level != actual).then_some(PowerError::UnsupportedLevel)
            }
            Err(error) => Some(error),
        };
        self.0.publish(state);
    }
}

impl Drop for PowerHost {
    fn drop(&mut self) {
        self.0.alive.set(false);
        self.0.pending.set(None);
    }
}
