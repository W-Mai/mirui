use alloc::rc::Weak;
use core::cell::RefCell;

use super::{
    PersistenceCore, PersistenceError, PersistenceStatus, SaveTarget,
    target::{SaveKind, SaveRequest, Source},
};
use crate::{
    core::{
        model::{BindType, BindingOwner, ModelHandle, SharedValue, try_registered_owner},
        reactive::Signal,
    },
    ecs::world::WorldId,
};

/// Shared handle to an application's installed [`super::PersistencePlugin`].
///
/// Installed as a World resource by [`super::PersistencePlugin`] so `#[system]`,
/// `#[event]`, and `#[compose]` callbacks can synchronously save Models,
/// Signals, and byte registrations, inspect [`PersistenceStatus`], and observe
/// save failures via [`Self::last_error_signal`] without borrowing `&mut World`.
#[derive(Clone)]
pub struct PersistenceHandle {
    core: Weak<RefCell<PersistenceCore>>,
    owner: WorldId,
}

impl PersistenceHandle {
    pub(super) fn new(core: Weak<RefCell<PersistenceCore>>, owner: WorldId) -> Self {
        Self { core, owner }
    }

    /// Read registration, pending-save, and failure state without accessing storage.
    pub fn status<H: ModelHandle>(&self, model: &H) -> PersistenceStatus {
        let Some(core) = self.core.upgrade() else {
            return PersistenceStatus::Unavailable;
        };
        let Ok(core) = core.try_borrow() else {
            return PersistenceStatus::Failed {
                error: PersistenceError::ModelBusy,
                protected: false,
            };
        };
        let Some(owner) = try_registered_owner(model) else {
            return PersistenceStatus::Unregistered;
        };
        let error = if owner != self.owner {
            Some(PersistenceError::WrongOwner)
        } else {
            model
                .access()
                .upgrade()
                .and_then(|access| access.persistence_registration_error())
        };
        if let Some(error) = error {
            return PersistenceStatus::Failed {
                error,
                protected: false,
            };
        }
        let Some(target) = model.access().persistence_target() else {
            return PersistenceStatus::Unregistered;
        };
        let Some(entry) = core
            .models
            .iter()
            .find(|entry| entry.endpoint.matches(&target))
        else {
            return PersistenceStatus::Unregistered;
        };
        if !core.enabled {
            return PersistenceStatus::Disabled;
        }
        entry.status(self.owner)
    }

    /// Synchronously save a registered Model, Signal, or non-resource key.
    ///
    /// Returns the immediate storage/codec outcome and updates
    /// [`Self::last_error_signal`]. Resource targets require `&World` and return
    /// [`PersistenceError::Unavailable`] here; use
    /// [`super::PersistenceCommands::save`] or [`super::Persistence::save`] for
    /// resources.
    pub fn save(&self, target: impl SaveTarget) -> Result<(), PersistenceError> {
        self.save_request(target.into_request())
    }

    fn save_request(&self, request: SaveRequest) -> Result<(), PersistenceError> {
        let core = self.core.upgrade().ok_or(PersistenceError::Unavailable)?;
        let mut core = core
            .try_borrow_mut()
            .map_err(|_| PersistenceError::ModelBusy)?;
        let result = match request.0 {
            SaveKind::Model(target) => core.save_model_target(self.owner, None, target),
            SaveKind::Resource { owner, .. } => {
                if owner != self.owner {
                    Err(PersistenceError::WrongOwner)
                } else {
                    Err(PersistenceError::Unavailable)
                }
            }
            SaveKind::Signal(id) => core.save_source(None, Source::Signal(id)),
            SaveKind::Key(key) => core.save_key(None, &key),
        };
        core.record_save_result(result)
    }

    /// Synchronously save every pending registered Model, Signal, and byte entry
    /// without overriding failed-restore protection.
    ///
    /// If any `Source::Resource` or dynamic-module Model entries require `&World`,
    /// all other entries are still saved and [`PersistenceError::Unavailable`] is
    /// returned as the first unresolved error.
    pub fn save_all(&self) -> Result<(), PersistenceError> {
        let core = self.core.upgrade().ok_or(PersistenceError::Unavailable)?;
        let mut core = core
            .try_borrow_mut()
            .map_err(|_| PersistenceError::ModelBusy)?;
        let result = core.save_all_inner(self.owner, None);
        core.record_save_result(result)
    }

    /// Synchronously restore a registered Model root from storage.
    pub fn restore<H: ModelHandle>(&self, model: &H) -> Result<(), PersistenceError> {
        let core = self.core.upgrade().ok_or(PersistenceError::Unavailable)?;
        let mut core = core
            .try_borrow_mut()
            .map_err(|_| PersistenceError::ModelBusy)?;
        core.restore_model_target(self.owner, model.access().persistence_target())
    }

    /// Remove stored bytes for `key` without unregistering its source.
    pub fn remove(&self, key: &str) -> Result<(), PersistenceError> {
        let core = self.core.upgrade().ok_or(PersistenceError::Unavailable)?;
        let mut core = core
            .try_borrow_mut()
            .map_err(|_| PersistenceError::ModelBusy)?;
        core.remove(key)
    }

    /// Enable or suspend persistence IO.
    pub fn set_enabled(&self, enabled: bool) -> Result<(), PersistenceError> {
        let core = self.core.upgrade().ok_or(PersistenceError::Unavailable)?;
        let mut core = core
            .try_borrow_mut()
            .map_err(|_| PersistenceError::ModelBusy)?;
        core.set_enabled(enabled);
        Ok(())
    }

    /// Returns the error from the most recent save attempt, or `None` if the
    /// last save succeeded or persistence is unavailable.
    pub fn last_error(&self) -> Option<PersistenceError> {
        self.last_error_signal()
            .and_then(|signal| signal.get_untracked())
    }

    /// Reactive signal carrying the error of the most recent save attempt
    /// (`None` when clean/succeeded, `Some(error)` when a save failed).
    ///
    /// Returns `None` after the owning app is dropped.
    pub fn last_error_signal(&self) -> Option<Signal<Option<PersistenceError>>> {
        let core = self.core.upgrade()?;
        let core = core.try_borrow().ok()?;
        Some(core.last_error.clone())
    }
}

impl BindType for PersistenceHandle {
    type Shared = Self;
}

impl SharedValue for PersistenceHandle {
    fn binding_owner(&self) -> BindingOwner {
        BindingOwner::unbound()
    }
}
