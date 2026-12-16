//! A Live upload owns one private writer and then one immutable mapping.
//! Only the storage adapter is boxed. Each chunk borrows the wire payload.

use crate::wire::StatusCode;
use mirui::core::resource::SharedBytes;
use mirui::core::storage::{Storage, StorageError, StreamingStorage, Writer};
use mirui::core::threading::Share;

// Always a host-owned key. Never allow a remote token to name a storage key.
const INCOMING: &str = "mirui-live.incoming";

pub(super) trait Staging {
    fn open(&mut self) -> Result<(), StatusCode>;
    fn write(&mut self, bytes: &[u8]) -> Result<(), StatusCode>;
    fn finish(&mut self) -> Result<SharedBytes, StatusCode>;
    fn abort(&mut self);
}

pub(super) struct MappedStorage<S: StreamingStorage> {
    store: S,
    pending: Option<Writer<S>>,
}

impl<S: StreamingStorage> MappedStorage<S> {
    pub(super) fn new(store: S) -> Self {
        Self {
            store,
            pending: None,
        }
    }
}

fn status(error: StorageError) -> StatusCode {
    match error {
        StorageError::Capacity => StatusCode::TooLarge,
        StorageError::Unavailable => StatusCode::Busy,
        _ => StatusCode::StorageError,
    }
}

impl<S> Staging for MappedStorage<S>
where
    S: Storage + StreamingStorage + 'static,
    S::Snapshot: AsRef<[u8]> + Share,
{
    fn open(&mut self) -> Result<(), StatusCode> {
        self.pending = None;
        // Clean up a private name left by a reset after commit. A previous
        // application has its own snapshot and never needs this name again.
        self.store.remove(INCOMING).map_err(status)?;
        self.pending = Some(self.store.writer(INCOMING).map_err(status)?);
        Ok(())
    }
    fn write(&mut self, bytes: &[u8]) -> Result<(), StatusCode> {
        self.pending
            .as_mut()
            .ok_or(StatusCode::NotFound)?
            .write_all(bytes)
            .map_err(status)
    }
    fn finish(&mut self) -> Result<SharedBytes, StatusCode> {
        self.pending
            .take()
            .ok_or(StatusCode::NotFound)?
            .commit()
            .map_err(status)?;
        let snapshot = self.store.reader(INCOMING).map_err(status);
        self.store.remove(INCOMING).map_err(status)?;
        let reader = snapshot?.ok_or(StatusCode::StorageError)?;
        SharedBytes::from_mapped(reader).map_err(|_| StatusCode::StorageError)
    }
    fn abort(&mut self) {
        self.pending = None;
    }
}
