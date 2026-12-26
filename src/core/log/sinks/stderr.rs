use crate::core::log::{Event, Level, Sink};
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};

static STDERR_SUPPRESS_COUNT: AtomicUsize = AtomicUsize::new(0);

/// RAII guard returned by [`StderrSink::suppress`].
///
/// While at least one guard is live, [`StderrSink`] skips formatting and writing
/// to standard error. Dropping the guard decrements the reference count and
/// re-enables stderr logging once all active guards have dropped.
#[must_use = "dropping the guard immediately re-enables stderr logging"]
pub struct StderrSuppressGuard {
    _private: (),
}

impl Drop for StderrSuppressGuard {
    fn drop(&mut self) {
        STDERR_SUPPRESS_COUNT.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Writes directly to standard error without using the test harness capture buffer.
pub struct StderrSink {
    min_level: Level,
}

impl StderrSink {
    pub fn new(min_level: Level) -> Self {
        // Prepare the standard library's platform lock before logging.
        drop(std::io::stderr().lock());
        Self { min_level }
    }

    /// Suppress all [`StderrSink`] output while the returned guard is alive.
    ///
    /// Nested guards are reference-counted so releasing an inner guard does not
    /// prematurely re-enable stderr writes while an outer guard (such as a live
    /// raw-mode TUI surface) still holds the terminal.
    pub fn suppress() -> StderrSuppressGuard {
        STDERR_SUPPRESS_COUNT.fetch_add(1, Ordering::AcqRel);
        StderrSuppressGuard { _private: () }
    }

    /// Returns `true` when at least one [`StderrSuppressGuard`] is currently active.
    pub fn is_suppressed() -> bool {
        STDERR_SUPPRESS_COUNT.load(Ordering::Acquire) > 0
    }

    pub fn info() -> Self {
        Self::new(Level::Info)
    }

    pub fn warn() -> Self {
        Self::new(Level::Warn)
    }

    pub fn debug() -> Self {
        Self::new(Level::Debug)
    }

    pub fn trace() -> Self {
        Self::new(Level::Trace)
    }
}

impl Sink for StderrSink {
    fn enabled(&self, level: Level, _target: &'static str) -> bool {
        !Self::is_suppressed() && level <= self.min_level
    }

    fn emit(&self, event: &Event<'_>) {
        if Self::is_suppressed() {
            return;
        }
        writeln!(
            std::io::stderr().lock(),
            "[{} {}] {}",
            event.meta.level.as_str(),
            event.meta.target,
            event.args
        )
        .expect("failed to write log to stderr");
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/core/log/sinks/stderr.rs"]
mod tests;
