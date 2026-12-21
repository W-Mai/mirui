use ::core::cell::RefCell;
use alloc::rc::Rc;
use alloc::vec::Vec;

use super::{Storage, StorageError, StorageHandle, WriteOutcome};

/// Reference-counted, clonable handle sharing one [`Storage`] backend.
///
/// All clones access the same underlying store, avoiding duplicate handles or
/// `.tmp` writer contention when both [`crate::core::persistence::PersistencePlugin`]
/// and auxiliary key-value code write to one store.
#[derive(Clone)]
pub struct SharedStorage(Rc<RefCell<dyn Storage>>);

impl SharedStorage {
    /// Wrap a concrete [`Storage`] backend in a clonable shared handle.
    pub fn new(storage: impl Storage + 'static) -> Self {
        let inner: Rc<RefCell<dyn Storage>> = Rc::new(RefCell::new(storage));
        Self(inner)
    }

    /// Wrap a type-erased [`StorageHandle`] in a clonable shared handle.
    pub fn from_handle(handle: StorageHandle) -> Self {
        Self::new(handle)
    }
}

impl Storage for SharedStorage {
    fn read(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
        self.0
            .try_borrow()
            .map_err(|_| StorageError::Unavailable)?
            .read(key)
    }

    fn write(&mut self, key: &str, value: &[u8]) -> Result<WriteOutcome, StorageError> {
        self.0
            .try_borrow_mut()
            .map_err(|_| StorageError::Unavailable)?
            .write(key, value)
    }

    fn remove(&mut self, key: &str) -> Result<(), StorageError> {
        self.0
            .try_borrow_mut()
            .map_err(|_| StorageError::Unavailable)?
            .remove(key)
    }
}
