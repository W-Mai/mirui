use alloc::rc::Weak;

use super::{HandleSaveTarget, PersistenceError, PersistenceShared, PersistenceStatus};
use crate::{
    core::{
        model::{BindType, BindingOwner, ModelHandle, SharedValue},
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
    shared: Weak<PersistenceShared>,
    owner: WorldId,
}

impl PersistenceHandle {
    pub(super) fn new(shared: Weak<PersistenceShared>, owner: WorldId) -> Self {
        Self { shared, owner }
    }

    /// Read registration, pending-save, and failure state without accessing storage.
    pub fn status<H: ModelHandle>(&self, model: &H) -> PersistenceStatus {
        let Some(shared) = self.shared.upgrade() else {
            return PersistenceStatus::Unavailable;
        };
        shared.status(self.owner, model)
    }

    /// Synchronously save a registered Model, Signal, or non-resource key.
    ///
    /// Returns the immediate storage/codec outcome and updates
    /// [`Self::last_error_signal`]. World-only resource borrows are rejected at
    /// compile time; use [`super::PersistenceCommands::save`] or
    /// [`super::Persistence::save`] for resources.
    ///
    /// ```compile_fail,E0277
    /// use mirui::core::persistence::PersistenceHandle;
    /// use mirui::ecs::resource::ResourceRef;
    ///
    /// fn rejects_resource(handle: &PersistenceHandle, res: &ResourceRef<'_, u32>) {
    ///     let _ = handle.save(res);
    /// }
    /// ```
    pub fn save(&self, target: impl HandleSaveTarget) -> Result<(), PersistenceError> {
        let shared = self.shared.upgrade().ok_or(PersistenceError::Unavailable)?;
        shared.save_request(self.owner, None, target.into_request())
    }

    /// Synchronously save every pending World-independent entry (registered
    /// Models, Signals, and byte registrations) without overriding
    /// failed-restore protection.
    ///
    /// World-only resources and dynamic-module Models require `&World`, so they
    /// are cleanly skipped here without recording a spurious
    /// [`PersistenceError::Unavailable`]; flush those via
    /// [`super::Persistence::save_all`], [`super::PersistenceCommands::save_all`],
    /// autosave, suspend, or quit.
    pub fn save_all(&self) -> Result<(), PersistenceError> {
        let shared = self.shared.upgrade().ok_or(PersistenceError::Unavailable)?;
        shared.save_all(self.owner, None)
    }

    /// Synchronously restore a registered Model root from storage.
    pub fn restore<H: ModelHandle>(&self, model: &H) -> Result<(), PersistenceError> {
        let shared = self.shared.upgrade().ok_or(PersistenceError::Unavailable)?;
        shared.restore_model_target(self.owner, model.access().persistence_target())
    }

    /// Remove stored bytes for `key` without unregistering its source.
    pub fn remove(&self, key: &str) -> Result<(), PersistenceError> {
        let shared = self.shared.upgrade().ok_or(PersistenceError::Unavailable)?;
        shared.remove(key)
    }

    /// Enable or suspend persistence IO.
    pub fn set_enabled(&self, enabled: bool) -> Result<(), PersistenceError> {
        let shared = self.shared.upgrade().ok_or(PersistenceError::Unavailable)?;
        shared.set_enabled(enabled)
    }

    /// Returns the error from the most recent save attempt, or `None` if the
    /// last save succeeded or persistence is unavailable.
    pub fn last_error(&self) -> Option<PersistenceError> {
        self.shared.upgrade().and_then(|shared| shared.last_error())
    }

    /// Reactive signal carrying the error of the most recent save attempt
    /// (`None` when clean/succeeded, `Some(error)` when a save failed).
    ///
    /// Returns `None` after the owning app is dropped.
    pub fn last_error_signal(&self) -> Option<Signal<Option<PersistenceError>>> {
        self.shared
            .upgrade()
            .map(|shared| shared.last_error_signal())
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
