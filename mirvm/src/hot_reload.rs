//! Per-`App` desktop file-watch hot reloader (`std` feature only).
//!
//! Tracks filesystem modification timestamps without global static state or
//! background threads, triggering atomic [`VmRuntime::reload_mirx`] on change
//! while leaving mounted UI and model state intact on compile or verify failure.

use std::boxed::Box;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::string::String;
use std::time::{Duration, Instant, SystemTime};
use std::vec::Vec;

use mirui::app::plugin::Plugin;
use mirui::app::{App, RendererFactory};
use mirui::ecs::World;
use mirui::surface::Surface;

use crate::format::VerifyLimits;
use crate::resources::MirxModule;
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
                    let limits = world
                        .resource::<VmRuntime>()
                        .map_or_else(VerifyLimits::default, |rt| rt.limits);
                    match MirxModule::from_mirx_owned(Rc::from(bytes), &limits)
                        .and_then(|m| VmRuntime::reload_module(world, entry.module_id, &m))
                    {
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

/// Outcome of one hot-reload attempt delivered to [`HotReloadPlugin`] observers.
#[derive(Clone, Debug)]
pub struct HotReloadOutcome {
    pub module_id: ModuleId,
    pub mirx_len: usize,
    pub elapsed_us: u64,
    pub error: Option<String>,
}

/// Pending programmatic hot-swap request queued from UI event handlers (`res!(mut HotReloadQueue)`).
pub struct PendingHotSwap {
    pub module_id: ModuleId,
    pub compile: Box<dyn FnOnce() -> Result<Vec<u8>, String>>,
}

/// Resource enabling UI callbacks to request an atomic hot-swap without touching `World`.
#[derive(Default)]
pub struct HotReloadQueue {
    pending: Vec<PendingHotSwap>,
}

impl HotReloadQueue {
    pub fn push(
        &mut self,
        module_id: ModuleId,
        compile: impl FnOnce() -> Result<Vec<u8>, String> + 'static,
    ) {
        self.pending.push(PendingHotSwap {
            module_id,
            compile: Box::new(compile),
        });
    }
}

pub type OutcomeCallback = Box<dyn FnMut(&HotReloadOutcome)>;

/// Desktop [`Plugin`] that polls watched `.rs`/`.mirx` files and drains [`HotReloadQueue`]
/// requests in `pre_render`.
///
/// **Inserts**
/// - resource: `HotReloadQueue`
/// - hooks: `pre_render`
pub struct HotReloadPlugin {
    reloader: HotReloader,
    poll_interval: Duration,
    last_poll: Instant,
    on_outcome: Option<OutcomeCallback>,
}

impl HotReloadPlugin {
    pub fn new(reloader: HotReloader) -> Self {
        Self {
            reloader,
            poll_interval: Duration::from_millis(120),
            last_poll: Instant::now(),
            on_outcome: None,
        }
    }

    pub fn with_poll_interval(mut self, interval: Duration) -> Self {
        self.poll_interval = interval;
        self
    }

    pub fn on_outcome(mut self, f: impl FnMut(&HotReloadOutcome) + 'static) -> Self {
        self.on_outcome = Some(Box::new(f));
        self
    }
}

impl<B: Surface, F: RendererFactory<B>> Plugin<B, F> for HotReloadPlugin {
    fn build(&mut self, app: &mut App<B, F>) {
        if app.world.resource::<HotReloadQueue>().is_none() {
            app.world.insert_resource(HotReloadQueue::default());
        }
    }

    fn pre_render(&mut self, world: &mut World) {
        let queued = world
            .resource_mut::<HotReloadQueue>()
            .map(|q| core::mem::take(&mut q.pending))
            .unwrap_or_default();
        for req in queued {
            let t0 = Instant::now();
            let outcome = match (req.compile)() {
                Ok(bytes) => {
                    let len = bytes.len();
                    let limits = world
                        .resource::<VmRuntime>()
                        .map_or_else(VerifyLimits::default, |rt| rt.limits);
                    match MirxModule::from_mirx_owned(Rc::from(bytes), &limits)
                        .and_then(|m| VmRuntime::reload_module(world, req.module_id, &m))
                    {
                        Ok(()) => HotReloadOutcome {
                            module_id: req.module_id,
                            mirx_len: len,
                            elapsed_us: t0.elapsed().as_micros() as u64,
                            error: None,
                        },
                        Err(err) => HotReloadOutcome {
                            module_id: req.module_id,
                            mirx_len: len,
                            elapsed_us: t0.elapsed().as_micros() as u64,
                            error: Some(std::format!("verify/reload failed: {err:?}")),
                        },
                    }
                }
                Err(err) => HotReloadOutcome {
                    module_id: req.module_id,
                    mirx_len: 0,
                    elapsed_us: t0.elapsed().as_micros() as u64,
                    error: Some(err),
                },
            };
            if let Some(cb) = self.on_outcome.as_mut() {
                cb(&outcome);
            }
        }

        if self.last_poll.elapsed() < self.poll_interval {
            return;
        }
        self.last_poll = Instant::now();
        let t0 = Instant::now();
        let report = self.reloader.poll(world);
        let elapsed_us = t0.elapsed().as_micros() as u64;
        if let Some(cb) = self.on_outcome.as_mut() {
            for module_id in report.reloaded {
                cb(&HotReloadOutcome {
                    module_id,
                    mirx_len: 0,
                    elapsed_us,
                    error: None,
                });
            }
            for (module_id, err) in report.errors {
                cb(&HotReloadOutcome {
                    module_id,
                    mirx_len: 0,
                    elapsed_us,
                    error: Some(err),
                });
            }
        }
    }
}
