use super::{Model, ModelRef};
#[cfg(feature = "diagnostics")]
use super::{ModelList, ModelMap};

/// Inline data and pending changes for a statically owned model field.
#[doc(hidden)]
pub struct OwnedStorage<M: Model> {
    pub(super) value: M,
    pub(super) pending: M::PendingWatches,
    pub(super) identity: Option<ModelRef<M>>,
}

impl<M: Model> OwnedStorage<M> {
    pub fn new(value: M) -> Self {
        Self {
            value,
            pending: M::pending_watches(),
            identity: None,
        }
    }

    pub fn into_data(self) -> M {
        self.value
    }

    #[cfg(feature = "persistence")]
    pub fn apply_persisted(&mut self, prepared: M::Prepared)
    where
        M: crate::core::persistence::value::PersistValue,
    {
        self.value.apply(prepared);
    }

    pub fn read<R>(&self, read: impl FnOnce(&M) -> R) -> R {
        read(&self.value)
    }

    pub fn update(&mut self, update: impl FnOnce(&mut M) -> M::Change) -> M::Change {
        let change = update(&mut self.value);
        M::record_change(&mut self.pending, change);
        change
    }

    pub fn try_update<E>(
        &mut self,
        update: impl FnOnce(&mut M) -> Result<M::Change, E>,
    ) -> Result<M::Change, E> {
        let change = update(&mut self.value)?;
        M::record_change(&mut self.pending, change);
        Ok(change)
    }
}

#[cfg(feature = "diagnostics")]
impl<M: Model> OwnedStorage<ModelList<M>> {
    /// Bytes retained by the inner model list at current capacity.
    pub fn capacity_bytes(&self) -> usize {
        self.value.capacity_bytes()
    }

    /// Bytes occupied by the inner model list.
    pub fn live_bytes(&self) -> usize {
        self.value.live_bytes()
    }
}

#[cfg(feature = "diagnostics")]
impl<K: Ord + 'static, M: Model> OwnedStorage<ModelMap<K, M>> {
    /// Bytes retained by the inner model map at current capacity.
    pub fn capacity_bytes(&self) -> usize {
        self.value.capacity_bytes()
    }

    /// Bytes occupied by the inner model map.
    pub fn live_bytes(&self) -> usize {
        self.value.live_bytes()
    }
}

/// Access implemented by each model's generated inline representation.
#[doc(hidden)]
pub trait OwnedModel {
    type Data: Model;

    fn storage(&self) -> &OwnedStorage<Self::Data>;
    fn storage_mut(&mut self) -> &mut OwnedStorage<Self::Data>;
    fn into_data(self) -> Self::Data;

    fn read<R>(&self, read: impl FnOnce(&Self::Data) -> R) -> R {
        self.storage().read(read)
    }

    fn update(
        &mut self,
        update: impl FnOnce(&mut Self::Data) -> <Self::Data as Model>::Change,
    ) -> <Self::Data as Model>::Change {
        self.storage_mut().update(update)
    }

    fn try_update<E>(
        &mut self,
        update: impl FnOnce(&mut Self::Data) -> Result<<Self::Data as Model>::Change, E>,
    ) -> Result<<Self::Data as Model>::Change, E> {
        self.storage_mut().try_update(update)
    }
}
