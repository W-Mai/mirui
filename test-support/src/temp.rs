//! RAII temporary directories scoped to a single test run.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

/// Unique temporary directory under `std::env::temp_dir()` removed on [`Drop`].
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// Create a fresh empty directory prefixed with `prefix`.
    pub fn new(prefix: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("{prefix}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|err| panic!("failed to create temp dir {}: {err}", path.display()));
        Self { path }
    }

    /// Borrow the directory path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Join a relative path inside the directory.
    pub fn join(&self, rel: impl AsRef<Path>) -> PathBuf {
        self.path.join(rel)
    }

    /// Write `bytes` to a relative path inside the directory, creating parent
    /// directories as needed, and return the full path.
    pub fn write(&self, rel: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|err| {
                panic!("failed to create parent dir for {}: {err}", path.display())
            });
        }
        std::fs::write(&path, bytes)
            .unwrap_or_else(|err| panic!("failed to write {}: {err}", path.display()));
        path
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}
