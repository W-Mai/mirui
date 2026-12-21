//! Synchronous access to a byte value in caller-sized chunks.

use super::{StorageError, WriteOutcome};

/// Opens independent snapshots and private, sequential replacements by key.
///
/// A backend may also implement [`super::Storage`]. In that case both APIs
/// share published values and the same exclusion for writers and removals.
/// A backend with only sequential access need not implement whole-value reads.
///
/// The driver owns each opened state. Dropping a snapshot releases its version.
/// Dropping a pending write without publication abandons it. Neither action
/// may invalidate a snapshot still in use.
pub trait StreamingStorage: Sized {
    /// A fixed version and its independent read position.
    /// If the snapshot implements `AsRef<[u8]>` it must expose the full
    /// immutable version at a stable address, independent of the cursor.
    /// Such readers can also be opened by the resource system.
    type Snapshot;
    /// A private replacement holding the write right for its key.
    type Pending;

    /// Open the published version. Only a missing key returns `Ok(None)`.
    fn reader(&self, key: &str) -> Result<Option<Reader<Self>>, StorageError>;

    /// Start replacing a value. The previous value stays visible until commit.
    fn writer(&mut self, key: &str) -> Result<Writer<Self>, StorageError>;

    /// Fill a prefix of a nonempty buffer. Zero means end of value.
    fn read_chunk(snapshot: &mut Self::Snapshot, dst: &mut [u8]) -> Result<usize, StorageError>;

    /// Accept a nonempty prefix of a nonempty slice, or fail.
    fn write_chunk(pending: &mut Self::Pending, src: &[u8]) -> Result<usize, StorageError>;

    /// Drain buffered writes without publishing or closing the value.
    fn flush(_pending: &mut Self::Pending) -> Result<(), StorageError> {
        Ok(())
    }

    /// Publish the drained replacement atomically for this key. An error
    /// keeps the old version visible. Durability depends on the backend.
    fn commit(pending: Self::Pending) -> Result<WriteOutcome, StorageError>;
}

/// Sequential cursor over one published value.
///
/// The cursor remains on that version across replacement or removal.
pub struct Reader<S: StreamingStorage>(S::Snapshot);

impl<S: StreamingStorage> AsRef<[u8]> for Reader<S>
where
    S::Snapshot: AsRef<[u8]>,
{
    fn as_ref(&self) -> &[u8] {
        self.0.as_ref()
    }
}

impl<S: StreamingStorage> Reader<S> {
    /// Wrap the state opened by a [`StreamingStorage`] implementation.
    pub fn new(snapshot: S::Snapshot) -> Self {
        Self(snapshot)
    }

    /// Transfer the opened version and cursor, for example to a mapped
    /// resource that must keep this exact snapshot alive.
    pub fn into_inner(self) -> S::Snapshot {
        self.0
    }

    /// Read into the start of `dst`. An empty destination does not advance.
    pub fn read(&mut self, dst: &mut [u8]) -> Result<usize, StorageError> {
        if dst.is_empty() {
            return Ok(0);
        }
        let n = S::read_chunk(&mut self.0, dst)?;
        if n > dst.len() {
            return Err(StorageError::Io);
        }
        Ok(n)
    }

    /// Fill the whole destination. An error may have consumed a prefix.
    pub fn read_exact(&mut self, mut dst: &mut [u8]) -> Result<(), StorageError> {
        while !dst.is_empty() {
            let n = self.read(dst)?;
            if n == 0 {
                return Err(StorageError::UnexpectedEof);
            }
            dst = &mut dst[n..];
        }
        Ok(())
    }
}

/// One unpublished value. Any write or flush failure abandons the candidate.
///
/// Drop discards unfinished writes. Call [`commit`](Self::commit) to publish.
#[must_use = "the replacement is discarded unless committed"]
pub struct Writer<S: StreamingStorage>(Option<S::Pending>);

impl<S: StreamingStorage> Writer<S> {
    /// Wrap the state opened by a [`StreamingStorage`] implementation.
    pub fn new(pending: S::Pending) -> Self {
        Self(Some(pending))
    }

    fn apply<T>(
        &mut self,
        operation: impl FnOnce(&mut S::Pending) -> Result<T, StorageError>,
    ) -> Result<T, StorageError> {
        let result = operation(self.0.as_mut().ok_or(StorageError::Unavailable)?);
        if result.is_err() {
            self.0 = None;
        }
        result
    }

    /// Accept a prefix. A nonempty slice must make progress.
    pub fn write(&mut self, src: &[u8]) -> Result<usize, StorageError> {
        self.apply(|pending| {
            if src.is_empty() {
                return Ok(0);
            }
            let n = S::write_chunk(pending, src)?;
            if n == 0 || n > src.len() {
                return Err(StorageError::Io);
            }
            Ok(n)
        })
    }

    /// Write every byte, advancing only by the accepted prefix.
    pub fn write_all(&mut self, mut src: &[u8]) -> Result<(), StorageError> {
        if self.0.is_none() {
            return Err(StorageError::Unavailable);
        }
        while !src.is_empty() {
            src = &src[self.write(src)?..];
        }
        Ok(())
    }

    /// Drain buffered writes while keeping the replacement private and writable.
    pub fn flush(&mut self) -> Result<(), StorageError> {
        self.apply(S::flush)
    }

    /// Drain and publish the completed value. No separate flush is required.
    pub fn commit(mut self) -> Result<WriteOutcome, StorageError> {
        self.flush()?;
        S::commit(self.0.take().ok_or(StorageError::Unavailable)?)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/core/storage/stream/tests.rs"]
mod tests;
