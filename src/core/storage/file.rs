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

impl FileStorage {
    /// Validate the index, leaving values on disk. Only a missing file starts empty.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, StorageError> {
        let path = path.into();
        Directory::open(&path)?;
        Ok(Self {
            path,
            syncer: Arc::default(),
        })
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
mod tests {
    use super::*;

    fn tmp_path(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("mirui-test-{}-{}.bin", name, std::process::id()));
        let _ = fs::remove_file(&p);
        p
    }

    #[test]
    fn round_trip_persists_across_open() {
        let path = tmp_path("round_trip");
        {
            let mut s = FileStorage::open(&path).unwrap();
            s.write("k1", b"v1").unwrap();
            s.write("k2", b"v2").unwrap();
        }
        let s = FileStorage::open(&path).unwrap();
        assert_eq!(s.read("k1").unwrap().as_deref(), Some(b"v1".as_slice()));
        assert_eq!(s.read("k2").unwrap().as_deref(), Some(b"v2".as_slice()));
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn missing_file_starts_empty() {
        let path = tmp_path("missing");
        let s = FileStorage::open(&path).unwrap();
        assert_eq!(s.read("anything"), Ok(None));
    }

    #[test]
    fn corrupt_file_is_rejected_without_overwriting_it() {
        let path = tmp_path("corrupt");
        fs::write(&path, b"this is not valid kv bytes").unwrap();
        assert!(matches!(
            FileStorage::open(&path),
            Err(StorageError::InvalidData)
        ));
        assert_eq!(fs::read(&path).unwrap(), b"this is not valid kv bytes");
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn remove_drops_key_from_disk() {
        let path = tmp_path("remove");
        {
            let mut s = FileStorage::open(&path).unwrap();
            s.write("k", b"v").unwrap();
            s.remove("k").unwrap();
        }
        let s = FileStorage::open(&path).unwrap();
        assert_eq!(s.read("k"), Ok(None));
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn failed_writes_and_removals_leave_confirmed_value_retryable() {
        let path = tmp_path("retry");
        let mut storage = FileStorage::open(&path).unwrap();
        assert_eq!(storage.write("k", b"old"), Ok(WriteOutcome::Written));
        let temporary = temporary_path(&path);
        fs::create_dir(&temporary).unwrap();
        assert_eq!(storage.write("k", b"old"), Ok(WriteOutcome::Unchanged));
        assert_eq!(storage.write("k", b"new"), Err(StorageError::Io));
        assert_eq!(storage.write("new-key", b"new"), Err(StorageError::Io));
        assert_eq!(storage.remove("k"), Err(StorageError::Io));
        assert_eq!(
            storage.read("k").unwrap().as_deref(),
            Some(b"old".as_slice())
        );
        assert_eq!(storage.read("new-key"), Ok(None));
        fs::remove_dir(&temporary).unwrap();
        assert_eq!(storage.write("k", b"new"), Ok(WriteOutcome::Written));
        storage.remove("k").unwrap();
        assert_eq!(FileStorage::open(&path).unwrap().read("k"), Ok(None));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn writes_return_before_the_device_sync_and_drop_waits_for_it() {
        let path = tmp_path("background_sync");
        let mut storage = FileStorage::open(&path).unwrap();
        for round in 0..20_u8 {
            storage.write("k", &[round]).unwrap();
            // The rename already happened, so a fresh open sees the bytes.
            assert_eq!(
                FileStorage::open(&path).unwrap().read("k").unwrap(),
                Some(alloc::vec![round])
            );
        }
        assert!(
            storage.syncer.get().is_some(),
            "one worker serves every write"
        );
        drop(storage);
        assert_eq!(
            FileStorage::open(&path).unwrap().read("k").unwrap(),
            Some(alloc::vec![19])
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn streamed_payloads_do_not_allocate_per_chunk_or_replace_a_live_snapshot() {
        let path = tmp_path("snapshots");
        let mut store = FileStorage::open(&path).unwrap();
        store.write("a", b"before").unwrap();
        let payload: Vec<_> = (0..131_073).map(|n| (n % 251) as u8).collect();
        let mut writer = store.writer("blob").unwrap();
        let count = crate::test_support::tracked_allocations(|| {
            for chunk in payload.chunks(223) {
                writer.write_all(chunk).unwrap();
            }
            writer.flush().unwrap();
        });
        assert_eq!(count, 0);
        assert!(store.reader("blob").unwrap().is_none());
        assert_eq!(writer.commit(), Ok(WriteOutcome::Written));
        store.write("z", b"after").unwrap();
        let mut reader = store.reader("blob").unwrap().unwrap();
        let mut result = alloc::vec![0; payload.len()];
        reader.read_exact(&mut result[..1]).unwrap();
        store.write("blob", b"short").unwrap();
        assert_eq!(store.read("blob").unwrap().unwrap(), b"short");
        store.remove("blob").unwrap();
        let count = crate::test_support::tracked_allocations(|| {
            for chunk in result[1..].chunks_mut(4097) {
                reader.read_exact(chunk).unwrap();
            }
            assert_eq!(reader.read(&mut [0u8]), Ok(0));
        });
        assert_eq!(count, 0);
        assert_eq!(result, payload);
        let values = super::super::decode_kv(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(values.len(), 2);
        assert_eq!(values["a"], b"before");
        assert_eq!(values["z"], b"after");
        drop(store);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn dropping_a_candidate_releases_the_store_for_another_handle() {
        let path = tmp_path("abandon");
        let mut store = FileStorage::open(&path).unwrap();
        store.write("k", b"old").unwrap();
        let mut second = FileStorage::open(&path).unwrap();
        let mut writer = store.writer("k").unwrap();
        writer.write_all(b"unfinished").unwrap();
        writer.flush().unwrap();
        assert_eq!(second.read("k").unwrap().unwrap(), b"old");
        assert!(matches!(second.writer("k"), Err(StorageError::Unavailable)));
        assert_eq!(store.write("k", b"old"), Err(StorageError::Unavailable));
        assert_eq!(second.remove("k"), Err(StorageError::Unavailable));
        drop(writer);
        assert!(!temporary_path(&path).exists());
        second.writer("k").unwrap().commit().unwrap();
        assert_eq!(store.read("k"), Ok(Some(Vec::new())));
        drop((store, second));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn invalid_directory_never_replaces_the_original_or_leaks_a_candidate() {
        let path = tmp_path("invalid_directory");
        let mut store = FileStorage::open(&path).unwrap();
        for bytes in [
            &b"\x01\0\0\0\x01\0a\xff\xff\xff\xff"[..],
            b"\x02\0\0\0\x01\0a\0\0\0\0\x01\0a\0\0\0\0",
            b"\0\0\0\0trailing",
            b"\x01\0\0\0\x01\0\xff\0\0\0\0",
        ] {
            fs::write(&path, bytes).unwrap();
            assert!(matches!(store.writer("k"), Err(StorageError::InvalidData)));
            assert_eq!(fs::read(&path).unwrap(), bytes);
            assert!(!temporary_path(&path).exists());
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn temporary_path_never_aliases_a_tmp_extension_destination() {
        let path = Path::new("settings.tmp");
        assert_eq!(temporary_path(path), Path::new("settings.tmp.tmp"));
    }
}
