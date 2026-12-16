use crate::core::threading::Shared;
use alloc::{collections::BTreeMap, rc::Rc, vec::Vec};
use core::cell::RefCell;

use super::{Reader, Storage, StorageError, StreamingStorage, WriteOutcome, Writer};

#[derive(Default)]
struct Entry {
    value: Option<Shared<Vec<u8>>>,
    writing: bool,
}

type Entries = Rc<RefCell<BTreeMap<Rc<str>, Entry>>>;

/// In-memory values. Snapshots share the published buffer until the last reader drops.
#[derive(Default)]
pub struct MemoryStorage {
    entries: Entries,
}

impl MemoryStorage {
    pub fn new() -> Self {
        Self::default()
    }

    fn snapshot(&self, key: &str) -> Option<Shared<Vec<u8>>> {
        self.entries.borrow().get(key)?.value.clone()
    }
}

impl Storage for MemoryStorage {
    fn read(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
        let Some(value) = self.snapshot(key) else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(value.len())
            .map_err(|_| StorageError::Capacity)?;
        bytes.extend_from_slice(&value);
        Ok(Some(bytes))
    }

    fn write(&mut self, key: &str, value: &[u8]) -> Result<WriteOutcome, StorageError> {
        if let Some(entry) = self.entries.borrow().get(key) {
            if entry.writing {
                return Err(StorageError::Unavailable);
            }
            if entry.value.as_ref().is_some_and(|v| v.as_slice() == value) {
                return Ok(WriteOutcome::Unchanged);
            }
        }
        let mut writer = self.writer(key)?;
        writer.write_all(value)?;
        writer.commit()
    }

    fn remove(&mut self, key: &str) -> Result<(), StorageError> {
        let mut entries = self.entries.borrow_mut();
        if entries.get(key).is_some_and(|entry| entry.writing) {
            return Err(StorageError::Unavailable);
        }
        entries.remove(key);
        Ok(())
    }
}

pub struct MemoryWrite {
    entries: Entries,
    key: Rc<str>,
    bytes: Vec<u8>,
}

impl Drop for MemoryWrite {
    fn drop(&mut self) {
        let mut entries = self.entries.borrow_mut();
        if let Some(entry) = entries.get_mut(&self.key) {
            entry.writing = false;
            if entry.value.is_none() {
                entries.remove(&self.key);
            }
        }
    }
}

pub struct MemorySnapshot {
    bytes: Shared<Vec<u8>>,
    position: usize,
}

impl AsRef<[u8]> for MemorySnapshot {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

impl StreamingStorage for MemoryStorage {
    type Snapshot = MemorySnapshot;
    type Pending = MemoryWrite;

    fn reader(&self, key: &str) -> Result<Option<Reader<Self>>, StorageError> {
        Ok(self
            .snapshot(key)
            .map(|bytes| Reader::new(MemorySnapshot { bytes, position: 0 })))
    }

    fn writer(&mut self, key: &str) -> Result<Writer<Self>, StorageError> {
        let mut entries = self.entries.borrow_mut();
        let key = entries
            .get_key_value(key)
            .map_or_else(|| Rc::from(key), |(k, _)| k.clone());
        let entry = entries.entry(key.clone()).or_default();
        if entry.writing {
            return Err(StorageError::Unavailable);
        }
        entry.writing = true;
        Ok(Writer::new(MemoryWrite {
            entries: self.entries.clone(),
            key,
            bytes: Vec::new(),
        }))
    }

    fn read_chunk(snapshot: &mut Self::Snapshot, dst: &mut [u8]) -> Result<usize, StorageError> {
        let remaining = snapshot
            .bytes
            .get(snapshot.position..)
            .ok_or(StorageError::InvalidData)?;
        let n = remaining.len().min(dst.len());
        dst[..n].copy_from_slice(&remaining[..n]);
        snapshot.position += n;
        Ok(n)
    }

    fn write_chunk(pending: &mut Self::Pending, src: &[u8]) -> Result<usize, StorageError> {
        pending
            .bytes
            .try_reserve(src.len())
            .map_err(|_| StorageError::Capacity)?;
        pending.bytes.extend_from_slice(src);
        Ok(src.len())
    }

    fn commit(mut pending: Self::Pending) -> Result<WriteOutcome, StorageError> {
        let mut entries = pending.entries.borrow_mut();
        let entry = entries
            .get_mut(&pending.key)
            .ok_or(StorageError::Unavailable)?;
        if entry
            .value
            .as_ref()
            .is_some_and(|v| v.as_slice() == pending.bytes)
        {
            return Ok(WriteOutcome::Unchanged);
        }
        entry.value = Some(Shared::new(core::mem::take(&mut pending.bytes)));
        Ok(WriteOutcome::Written)
    }
}
