//! Single-file storage that writes a temporary file and renames it over the
//! store. The rename is synchronous, so a returned success means the next
//! open reads the new bytes and a failure leaves the store untouched. Syncing
//! the file to the device runs on a background thread, because an `fsync` can
//! stall a frame for tens or hundreds of milliseconds; dropping the storage
//! waits for that sync. Successful writes do not guarantee durability across
//! power loss.

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, mpsc};
use std::thread;

use super::{Reader, Storage, StorageError, StreamingStorage, WriteOutcome, Writer};

/// One file for all keys. Read cursors hold the original file open while a
/// replacement is prepared in a sibling `.tmp` file. Writers to the same store
/// are exclusive. An existing candidate, including one left by a crashed
/// process, blocks publication until its owner or the operator removes it.
pub struct FileStorage {
    path: PathBuf,
    syncer: Arc<OnceLock<Syncer>>,
}

/// Background thread that syncs the renamed store to the device. Requests
/// that arrive while a sync runs are folded into the next one.
struct Syncer {
    requests: Option<mpsc::Sender<()>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Syncer {
    fn spawn(path: PathBuf) -> Option<Self> {
        let (requests, pending) = mpsc::channel::<()>();
        let worker = thread::Builder::new()
            .name("mirui-file-storage".into())
            .spawn(move || {
                while pending.recv().is_ok() {
                    while pending.try_recv().is_ok() {}
                    let _ = sync_path(&path);
                }
            })
            .ok()?;
        Some(Self {
            requests: Some(requests),
            worker: Some(worker),
        })
    }

    fn request(&self) -> bool {
        self.requests
            .as_ref()
            .is_some_and(|requests| requests.send(()).is_ok())
    }
}

impl Drop for Syncer {
    fn drop(&mut self) {
        drop(self.requests.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// Sync the store and, on Unix, the directory entry that names it.
fn sync_path(path: &Path) -> std::io::Result<()> {
    fs::File::open(path)?.sync_all()?;
    #[cfg(unix)]
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::File::open(parent)?.sync_all()?;
    }
    Ok(())
}

// Index offsets only. A snapshot keeps its original descriptor across renames.
struct Directory {
    file: fs::File,
    entries: BTreeMap<String, (u64, u32)>,
}

fn io_error(error: std::io::Error) -> StorageError {
    match error.kind() {
        std::io::ErrorKind::UnexpectedEof => StorageError::InvalidData,
        _ => StorageError::Io,
    }
}

impl Directory {
    fn open(path: &Path) -> Result<Option<Self>, StorageError> {
        let mut file = match fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(StorageError::Io),
        };
        let len = file.metadata().map_err(io_error)?.len();
        let mut entries = BTreeMap::new();
        let mut word = [0; 4];
        file.read_exact(&mut word).map_err(io_error)?;
        for _ in 0..u32::from_le_bytes(word) {
            let mut key_len = [0; 2];
            file.read_exact(&mut key_len).map_err(io_error)?;
            let mut key = alloc::vec![0; usize::from(u16::from_le_bytes(key_len))];
            file.read_exact(&mut key).map_err(io_error)?;
            let key = String::from_utf8(key).map_err(|_| StorageError::InvalidData)?;
            file.read_exact(&mut word).map_err(io_error)?;
            let size = u32::from_le_bytes(word);
            let start = file.stream_position().map_err(io_error)?;
            if u64::from(size) > len.saturating_sub(start)
                || entries.insert(key, (start, size)).is_some()
            {
                return Err(StorageError::InvalidData);
            }
            file.seek(SeekFrom::Current(i64::from(size)))
                .map_err(io_error)?;
        }
        if file.stream_position().map_err(io_error)? != len {
            return Err(StorageError::InvalidData);
        }
        Ok(Some(Self { file, entries }))
    }
}

const QUARANTINE_LIMIT: usize = 16;

/// Configuration for opening a [`FileStorage`] store.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FileStorageOptions {
    quarantine_corrupt: bool,
}

impl FileStorageOptions {
    /// Default options: fail with [`StorageError::InvalidData`] if the store is corrupt.
    pub const fn new() -> Self {
        Self {
            quarantine_corrupt: false,
        }
    }

    /// When `true`, move a corrupt store aside to the first unused
    /// `<path>.corrupt-<n>` (`0..16`) beside it and open a fresh store instead
    /// of failing with [`StorageError::InvalidData`].
    pub const fn with_quarantine_corrupt(mut self, enabled: bool) -> Self {
        self.quarantine_corrupt = enabled;
        self
    }

    /// Returns whether corrupt stores are quarantined on open.
    pub const fn quarantine_corrupt(&self) -> bool {
        self.quarantine_corrupt
    }
}

/// Metadata for a corrupt store preserved beside the live store path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QuarantinedStore {
    pub path: PathBuf,
}

impl QuarantinedStore {
    /// Returns the filesystem path where the corrupt store was moved.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for QuarantinedStore {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

/// Outcome of opening a [`FileStorage`] with [`FileStorageOptions`].
pub struct FileStorageOpen {
    pub storage: FileStorage,
    pub quarantined: Option<QuarantinedStore>,
}

fn is_single_path_component(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':', '\0'])
}

fn app_data_file_path(app_name: &str, file_name: &str) -> Result<PathBuf, StorageError> {
    if !is_single_path_component(file_name) {
        return Err(StorageError::Unavailable);
    }
    let dir = FileStorage::app_data_dir(app_name).ok_or(StorageError::Unavailable)?;
    Ok(dir.join(file_name))
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn quarantine_corrupt_file(path: &Path) -> Result<PathBuf, StorageError> {
    for index in 0..QUARANTINE_LIMIT {
        let mut name = path.as_os_str().to_owned();
        name.push(alloc::format!(".corrupt-{index}"));
        let aside = PathBuf::from(name);
        if aside.try_exists().map_err(io_error)? {
            continue;
        }
        fs::rename(path, &aside).map_err(io_error)?;
        return Ok(aside);
    }
    Err(StorageError::Capacity)
}

impl FileStorage {
    /// Returns the filesystem path backing this store.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Resolves the platform user data directory for `app_name`:
    /// - macOS / iOS: `$HOME/Library/Application Support/<app_name>`
    /// - Windows: `%APPDATA%\<app_name>`
    /// - Other Unix/Linux: `$XDG_DATA_HOME/<app_name>` (when absolute), else `$HOME/.local/share/<app_name>`
    ///
    /// Returns `None` if `app_name` is not a single safe path component or the
    /// required environment variable is unset.
    pub fn app_data_dir(app_name: &str) -> Option<PathBuf> {
        if !is_single_path_component(app_name) {
            return None;
        }
        let base = if cfg!(any(target_os = "macos", target_os = "ios")) {
            env_path("HOME")?
                .join("Library")
                .join("Application Support")
        } else if cfg!(target_os = "windows") {
            env_path("APPDATA")?
        } else {
            env_path("XDG_DATA_HOME")
                .filter(|path| path.is_absolute())
                .or_else(|| env_path("HOME").map(|home| home.join(".local").join("share")))?
        };
        Some(base.join(app_name))
    }

    /// Validate the index, leaving values on disk. Only a missing file starts empty.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, StorageError> {
        let path = path.into();
        Directory::open(&path)?;
        Ok(Self {
            path,
            syncer: Arc::default(),
        })
    }

    /// Open `path` using [`FileStorageOptions`], optionally quarantining a
    /// corrupt store instead of blocking startup.
    ///
    /// When [`FileStorageOptions::quarantine_corrupt`] is enabled and `path`
    /// fails index validation with [`StorageError::InvalidData`], the unreadable
    /// file is moved intact to the first unused `<path>.corrupt-<n>` (`0..16`)
    /// beside it and a fresh store is opened. Other errors (such as permission
    /// or I/O failures) propagate untouched.
    pub fn open_with(
        path: impl Into<PathBuf>,
        options: FileStorageOptions,
    ) -> Result<FileStorageOpen, StorageError> {
        let path = path.into();
        match Self::open(&path) {
            Ok(storage) => Ok(FileStorageOpen {
                storage,
                quarantined: None,
            }),
            Err(StorageError::InvalidData) if options.quarantine_corrupt => {
                let aside = quarantine_corrupt_file(&path)?;
                let storage = Self::open(path)?;
                Ok(FileStorageOpen {
                    storage,
                    quarantined: Some(QuarantinedStore { path: aside }),
                })
            }
            Err(error) => Err(error),
        }
    }

    /// Open a store at `<app_data_dir(app_name)>/<file_name>`.
    pub fn open_app_data(app_name: &str, file_name: &str) -> Result<Self, StorageError> {
        Self::open(app_data_file_path(app_name, file_name)?)
    }

    /// Open `<app_data_dir(app_name)>/<file_name>` using [`FileStorageOptions`].
    pub fn open_app_data_with(
        app_name: &str,
        file_name: &str,
        options: FileStorageOptions,
    ) -> Result<FileStorageOpen, StorageError> {
        Self::open_with(app_data_file_path(app_name, file_name)?, options)
    }

    fn replace(&self, key: &str, remove: bool) -> Result<Option<FileWrite>, StorageError> {
        let key_len = u16::try_from(key.len()).map_err(|_| StorageError::Capacity)?;
        if let Some(parent) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(io_error)?;
        }
        // One private file covers the entire store. Never truncate another writer.
        let tmp = temporary_path(&self.path);
        let file = fs::File::create_new(&tmp).map_err(|err| {
            if err.kind() == std::io::ErrorKind::AlreadyExists && tmp.is_file() {
                StorageError::Unavailable
            } else {
                StorageError::Io
            }
        })?;
        let mut pending = FileWrite {
            file,
            tmp,
            path: self.path.clone(),
            syncer: self.syncer.clone(),
            value_len: 0,
            published: false,
        };
        let mut source = Directory::open(&self.path)?;
        let old = source.as_mut().and_then(|dir| dir.entries.remove(key));
        if remove && old.is_none() {
            return Ok(None);
        }
        let count = source.as_ref().map_or(0, |s| s.entries.len()) + usize::from(!remove);
        let count = u32::try_from(count).map_err(|_| StorageError::Capacity)?;
        let out = &mut pending.file;
        out.write_all(&count.to_le_bytes()).map_err(io_error)?;
        if let Some(dir) = source {
            let mut src = dir.file;
            let len = src.metadata().map_err(io_error)?.len();
            let (before, after) = old.map_or((len, len), |(start, size)| {
                (start - 6 - u64::from(key_len), start + u64::from(size))
            });
            for (start, end) in [(4, before), (after, len)] {
                src.seek(SeekFrom::Start(start)).map_err(io_error)?;
                let mut slice = Read::by_ref(&mut src).take(end - start);
                if std::io::copy(&mut slice, out).map_err(io_error)? != end - start {
                    return Err(StorageError::InvalidData);
                }
            }
        }
        if !remove {
            out.write_all(&key_len.to_le_bytes()).map_err(io_error)?;
            out.write_all(key.as_bytes()).map_err(io_error)?;
            out.write_all(&[0; 4]).map_err(io_error)?;
        }
        Ok(Some(pending))
    }
}

fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".tmp");
    PathBuf::from(name)
}

/// Private candidate file. An unfinished replacement is removed on drop.
pub struct FileWrite {
    file: fs::File,
    path: PathBuf,
    tmp: PathBuf,
    syncer: Arc<OnceLock<Syncer>>,
    value_len: u32,
    published: bool,
}

impl Drop for FileWrite {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_file(&self.tmp);
        }
    }
}

impl FileWrite {
    fn publish(mut self) -> Result<(), StorageError> {
        self.file.flush().map_err(io_error)?;
        // A failed sync must not turn a completed rename into a reported failure.
        if self.syncer.get().is_none() {
            if let Some(worker) = Syncer::spawn(self.path.clone()) {
                let _ = self.syncer.set(worker);
            }
        }
        fs::rename(&self.tmp, &self.path).map_err(io_error)?;
        self.published = true;
        if !self.syncer.get().is_some_and(Syncer::request) {
            let _ = sync_path(&self.path);
        }
        Ok(())
    }
}

impl StreamingStorage for FileStorage {
    type Snapshot = std::io::Take<fs::File>;
    type Pending = FileWrite;

    fn reader(&self, key: &str) -> Result<Option<Reader<Self>>, StorageError> {
        let Some(mut source) = Directory::open(&self.path)? else {
            return Ok(None);
        };
        let Some(&(start, size)) = source.entries.get(key) else {
            return Ok(None);
        };
        source.file.seek(SeekFrom::Start(start)).map_err(io_error)?;
        Ok(Some(Reader::new(source.file.take(u64::from(size)))))
    }

    fn writer(&mut self, key: &str) -> Result<Writer<Self>, StorageError> {
        self.replace(key, false)?
            .map(Writer::new)
            .ok_or(StorageError::Io)
    }

    fn read_chunk(snapshot: &mut Self::Snapshot, dst: &mut [u8]) -> Result<usize, StorageError> {
        let n = snapshot.read(dst).map_err(io_error)?;
        if n == 0 && snapshot.limit() != 0 {
            return Err(StorageError::UnexpectedEof);
        }
        Ok(n)
    }

    fn write_chunk(pending: &mut Self::Pending, src: &[u8]) -> Result<usize, StorageError> {
        let len = u32::try_from(src.len()).map_err(|_| StorageError::Capacity)?;
        pending
            .value_len
            .checked_add(len)
            .ok_or(StorageError::Capacity)?;
        let n = pending.file.write(src).map_err(io_error)?;
        pending.value_len += n as u32;
        Ok(n)
    }

    fn flush(pending: &mut Self::Pending) -> Result<(), StorageError> {
        pending.file.flush().map_err(io_error)
    }

    fn commit(mut pending: Self::Pending) -> Result<WriteOutcome, StorageError> {
        pending
            .file
            .seek(SeekFrom::End(-4 - i64::from(pending.value_len)))
            .map_err(io_error)?;
        pending
            .file
            .write_all(&pending.value_len.to_le_bytes())
            .map_err(io_error)?;
        pending.publish()?;
        Ok(WriteOutcome::Written)
    }
}

impl Storage for FileStorage {
    fn read(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
        let Some(mut reader) = self.reader(key)? else {
            return Ok(None);
        };
        let mut buf = Vec::new();
        let mut chunk = [0; 4096];
        loop {
            let n = reader.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            buf.try_reserve(n).map_err(|_| StorageError::Capacity)?;
            buf.extend_from_slice(&chunk[..n]);
        }
        Ok(Some(buf))
    }

    fn write(&mut self, key: &str, value: &[u8]) -> Result<WriteOutcome, StorageError> {
        if temporary_path(&self.path).is_file() {
            return Err(StorageError::Unavailable);
        }
        if let Some(mut reader) = self.reader(key)? {
            let mut chunk = [0; 4096];
            let mut remaining = value;
            loop {
                let n = reader.read(&mut chunk)?;
                if n == 0 {
                    if remaining.is_empty() {
                        return Ok(WriteOutcome::Unchanged);
                    }
                    break;
                }
                let Some(rest) = remaining.strip_prefix(&chunk[..n]) else {
                    break;
                };
                remaining = rest;
            }
        }
        let mut writer = self.writer(key)?;
        writer.write_all(value)?;
        writer.commit()
    }

    fn remove(&mut self, key: &str) -> Result<(), StorageError> {
        if !self.path.try_exists().map_err(io_error)? && !temporary_path(&self.path).is_file() {
            return Ok(());
        }
        if let Some(pending) = self.replace(key, true)? {
            pending.publish()?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/core/storage/file.rs"]
mod tests;
