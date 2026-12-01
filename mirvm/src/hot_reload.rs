//! Per-`App` desktop file-watch hot reloader (`std` feature only).
//!
//! Tracks filesystem modification timestamps without global static state or
//! background threads, triggering atomic [`VmRuntime::reload_mirx`] on change
//! while leaving mounted UI and model state intact on compile or verify failure.

use std::boxed::Box;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::string::String;
use std::time::SystemTime;
use std::vec::Vec;

use mirui::ecs::World;

use crate::runtime::{ModuleId, VmRuntime};

pub type SourceCompiler = Box<dyn FnMut(&Path) -> Result<Vec<u8>, String>>;

enum WatchKind {
    MirxFile,
    SourceFile { compile: SourceCompiler },
}

struct WatchEntry {
    module_id: ModuleId,
    path: PathBuf,
    last_mtime: Option<SystemTime>,
    last_len: Option<u64>,
    kind: WatchKind,
}

#[derive(Debug, Default)]
pub struct ReloadReport {
    pub reloaded: Vec<ModuleId>,
    pub errors: Vec<(ModuleId, String)>,
}

/// Per-`App` hot reloader watching `.mirx` artifacts or `.rs` module sources on disk.
#[derive(Default)]
pub struct HotReloader {
    watches: Vec<WatchEntry>,
}

impl HotReloader {
    pub fn new() -> Self {
        Self::default()
    }

    /// Watch a compiled `.mirx` file and atomically reload `module_id` whenever it changes.
    pub fn watch_mirx(&mut self, module_id: ModuleId, path: impl Into<PathBuf>) {
        let path = path.into();
        let (last_mtime, last_len) = file_stamp(&path);
        self.watches.push(WatchEntry {
            module_id,
            path,
            last_mtime,
            last_len,
            kind: WatchKind::MirxFile,
        });
    }

    /// Watch a `.rs` module source file and recompile via `compile` before atomic reload.
    pub fn watch_source(
        &mut self,
        module_id: ModuleId,
        path: impl Into<PathBuf>,
        compile: impl FnMut(&Path) -> Result<Vec<u8>, String> + 'static,
    ) {
        let path = path.into();
        let (last_mtime, last_len) = file_stamp(&path);
        self.watches.push(WatchEntry {
            module_id,
            path,
            last_mtime,
            last_len,
            kind: WatchKind::SourceFile {
                compile: Box::new(compile),
            },
        });
    }

    pub fn unwatch(&mut self, module_id: ModuleId) {
        self.watches.retain(|w| w.module_id != module_id);
    }

    /// Poll all watched files and atomically reload modified modules into `world`.
    pub fn poll(&mut self, world: &mut World) -> ReloadReport {
        let mut report = ReloadReport::default();
        for entry in &mut self.watches {
            let (mtime, len) = file_stamp(&entry.path);
            if mtime == entry.last_mtime && len == entry.last_len {
                continue;
            }
            entry.last_mtime = mtime;
            entry.last_len = len;

            let mirx_res = match &mut entry.kind {
                WatchKind::MirxFile => std::fs::read(&entry.path)
                    .map_err(|e| std::format!("read {}: {e}", entry.path.display())),
                WatchKind::SourceFile { compile } => compile(&entry.path),
            };
            match mirx_res {
                Ok(bytes) => {
                    match VmRuntime::reload_mirx(world, entry.module_id, Rc::from(bytes)) {
                        Ok(()) => report.reloaded.push(entry.module_id),
                        Err(err) => report
                            .errors
                            .push((entry.module_id, std::format!("reload error: {err:?}"))),
                    }
                }
                Err(err) => report.errors.push((entry.module_id, err)),
            }
        }
        report
    }
}

fn file_stamp(path: &Path) -> (Option<SystemTime>, Option<u64>) {
    match std::fs::metadata(path) {
        Ok(meta) => (meta.modified().ok(), Some(meta.len())),
        Err(_) => (None, None),
    }
}
