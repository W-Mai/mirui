//! Model archives whose fields are known only at run time, such as Models
//! declared by dynamic modules. They share the storage registry, key scheme,
//! save candidates and failure handling of generated Models.

use alloc::{borrow::Cow, boxed::Box, rc::Rc, vec::Vec};

use super::{PersistenceError, PersistenceRegistry, models::ModelEndpoint};
use crate::{
    core::{
        model::{Candidate, PersistenceState, PersistenceTarget},
        storage::{Storage, WriteOutcome},
    },
    ecs::World,
};

/// One registered root whose archive another runtime encodes.
#[doc(hidden)]
pub trait DynamicModel: 'static {
    /// The save candidate shared with the runtime that mutates the Model.
    fn candidate(&self) -> Option<Rc<Candidate>>;

    /// Encode the complete record into `output`, which the caller cleared.
    fn encode(&self, world: &World, output: &mut Vec<u8>) -> Result<(), PersistenceError>;
}

/// Applies a stored record to a dynamic root. The complete record must
/// validate before the Model changes.
#[doc(hidden)]
pub type DynamicRestore<'a> = dyn FnMut(&[u8]) -> Result<(), PersistenceError> + 'a;

struct DynamicEndpoint(Box<dyn DynamicModel>);

impl DynamicEndpoint {
    fn live(&self) -> Result<Rc<Candidate>, PersistenceError> {
        self.0.candidate().ok_or(PersistenceError::Unregistered)
    }
}

impl ModelEndpoint for DynamicEndpoint {
    fn matches(&self, _: &PersistenceTarget) -> bool {
        false
    }

    fn requires_world(&self) -> bool {
        true
    }

    fn restore(
        &self,
        _: crate::ecs::world::WorldId,
        _: &str,
        _: &dyn Storage,
    ) -> Result<bool, PersistenceError> {
        // Dynamic roots have no handle to select them; they restore on registration.
        Err(PersistenceError::Unregistered)
    }

    fn is_alive(&self) -> bool {
        self.0.candidate().is_some()
    }

    fn pending(&self, _: crate::ecs::world::WorldId) -> Result<bool, PersistenceError> {
        Ok(self.live()?.pending())
    }

    fn mark_pending(&self) {
        if let Ok(candidate) = self.live() {
            candidate.changed();
        }
    }

    fn save(
        &self,
        _: crate::ecs::world::WorldId,
        world: Option<&World>,
        key: &str,
        storage: &mut dyn Storage,
        output: &mut Vec<u8>,
        force: bool,
    ) -> Result<Option<WriteOutcome>, PersistenceError> {
        let world = world.ok_or(PersistenceError::Unavailable)?;
        output.clear();
        let candidate = self.live()?;
        if force {
            candidate.changed();
        } else if !candidate.pending() {
            return Ok(None);
        }
        let stamp = candidate.stamp();
        if let Err(error) = self.0.encode(world, output) {
            output.clear();
            return Err(error);
        }
        let outcome = storage.write(key, output)?;
        if self.0.candidate().is_some() {
            candidate.confirm(stamp);
        }
        Ok(Some(outcome))
    }
}

/// Register a dynamic root under `key`, restoring a stored record through
/// `restore` first, as [`App::add_model`](crate::app::App) does for
/// generated Models. Registration ends when
/// [`DynamicModel::candidate`] returns `None`.
///
/// A rejected key, a failed read or an invalid record is returned and logged;
/// a failed restore still registers the root, protected from automatic
/// overwrite as a generated Model is.
#[doc(hidden)]
pub fn register_dynamic_model(
    world: &mut World,
    key: Cow<'static, str>,
    model: Box<dyn DynamicModel>,
    restore: &mut DynamicRestore<'_>,
) -> Result<(), PersistenceError> {
    world
        .with_resource_box::<PersistenceRegistry, _>(|registry, _| {
            registry.register_dynamic(key, model, restore)
        })
        .ok_or(PersistenceError::Unavailable)?
}

impl PersistenceRegistry {
    fn register_dynamic(
        &mut self,
        key: Cow<'static, str>,
        model: Box<dyn DynamicModel>,
        restore: &mut DynamicRestore<'_>,
    ) -> Result<(), PersistenceError> {
        let (candidate, read_result) = {
            let core = self
                .shared
                .core
                .try_borrow()
                .map_err(|_| PersistenceError::ModelBusy)?;
            if let Err(error) = core.check_key(&key) {
                crate::warn!(target: "mirui::persistence", "model persistence registration failed: {error}");
                return Err(error);
            }
            let candidate = model.candidate().ok_or(PersistenceError::Unregistered)?;
            let read_result = if core.enabled {
                core.storage.read(&key).map_err(PersistenceError::from)
            } else {
                Ok(None)
            };
            (candidate, read_result)
        };
        let restored = read_result.and_then(|bytes| match bytes {
            Some(bytes) => restore(&bytes).map(|()| true),
            None => Ok(false),
        });
        let protected = restored.as_ref().err().copied();
        if let Some(error) = protected {
            crate::warn!(target: "mirui::persistence", "model persistence restore failed: {error}");
        }
        if restored == Ok(true) {
            candidate.confirm(candidate.stamp());
        }
        let mut core = self
            .shared
            .core
            .try_borrow_mut()
            .map_err(|_| PersistenceError::ModelBusy)?;
        if let Err(error) = core.check_key(&key) {
            crate::warn!(target: "mirui::persistence", "model persistence registration failed: {error}");
            return Err(error);
        }
        core.models.retain(|item| item.endpoint.is_alive());
        core.models.push(super::models::ModelEntry::new(
            key,
            Box::new(DynamicEndpoint(model)),
            protected,
        ));
        protected.map_or(Ok(()), Err)
    }
}
