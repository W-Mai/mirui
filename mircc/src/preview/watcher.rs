//! Zero-dependency file change poller (`std::fs::metadata` mtime + len)
//! with 150 ms polling and 80 ms debounce for `mircc preview` hot reload.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

const POLL_INTERVAL: Duration = Duration::from_millis(150);
const DEBOUNCE_WINDOW: Duration = Duration::from_millis(80);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
}

fn read_stamps(paths: &[PathBuf]) -> Vec<Option<FileStamp>> {
    paths
        .iter()
        .map(|path| {
            std::fs::metadata(path).ok().map(|meta| FileStamp {
                modified: meta.modified().ok(),
                len: meta.len(),
            })
        })
        .collect()
}

/// Background metadata poller that signals `dirty` and invokes `on_change`
/// whenever any watched file's modification timestamp or byte length changes.
pub struct FileWatcher {
    stop: Arc<AtomicBool>,
    dirty: Arc<AtomicBool>,
    paths: Arc<Mutex<Vec<PathBuf>>>,
    handle: Option<JoinHandle<()>>,
}

impl FileWatcher {
    /// Start watching `initial_paths`. `on_change` is called (typically to wake
    /// the host event loop) after the debounce window settles.
    pub fn start<F>(initial_paths: Vec<PathBuf>, mut on_change: F) -> Self
    where
        F: FnMut() + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let dirty = Arc::new(AtomicBool::new(false));
        let paths = Arc::new(Mutex::new(initial_paths));

        let stop_bg = Arc::clone(&stop);
        let dirty_bg = Arc::clone(&dirty);
        let paths_bg = Arc::clone(&paths);

        let handle = thread::Builder::new()
            .name("mircc-preview-watch".into())
            .spawn(move || {
                let mut tracked_paths = paths_bg
                    .lock()
                    .map(|guard| guard.clone())
                    .unwrap_or_default();
                let mut baseline = read_stamps(&tracked_paths);
                let mut pending_since: Option<Instant> = None;

                while !stop_bg.load(Ordering::Relaxed) {
                    thread::sleep(POLL_INTERVAL);
                    if stop_bg.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(guard) = paths_bg.lock()
                        && *guard != tracked_paths
                    {
                        tracked_paths = guard.clone();
                        baseline = read_stamps(&tracked_paths);
                        pending_since = None;
                        continue;
                    }
                    let current = read_stamps(&tracked_paths);
                    if current != baseline {
                        baseline = current;
                        pending_since = Some(Instant::now());
                    } else if let Some(since) = pending_since
                        && since.elapsed() >= DEBOUNCE_WINDOW
                    {
                        pending_since = None;
                        dirty_bg.store(true, Ordering::Release);
                        on_change();
                    }
                }
            })
            .ok();

        Self {
            stop,
            dirty,
            paths,
            handle,
        }
    }

    /// Replace the watched path list (for example after `mirvm.toml` adds a new asset).
    pub fn set_paths(&self, next: Vec<PathBuf>) {
        if let Ok(mut guard) = self.paths.lock() {
            *guard = next;
        }
    }

    /// Returns `true` once after a debounced file change is observed.
    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }
}

impl Drop for FileWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
