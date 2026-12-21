extern crate alloc;

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU8, Ordering};

pub mod sinks;

#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Level {
    Error = 1,
    Warn = 2,
    Info = 3,
    Debug = 4,
    Trace = 5,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Error => "ERROR",
            Level::Warn => "WARN",
            Level::Info => "INFO",
            Level::Debug => "DEBUG",
            Level::Trace => "TRACE",
        }
    }
}

pub struct Metadata {
    pub level: Level,
    pub target: &'static str,
}

pub struct Event<'a> {
    pub meta: &'a Metadata,
    pub time_ns: u64,
    pub args: &'a core::fmt::Arguments<'a>,
}

#[derive(Clone, Copy)]
pub struct SpanRecord {
    pub name: &'static str,
    pub start_ns: u64,
    pub end_ns: u64,
    pub depth: u8,
}

impl SpanRecord {
    pub fn elapsed_ns(&self) -> u64 {
        self.end_ns.saturating_sub(self.start_ns)
    }
}

pub trait Sink: Send + Sync {
    fn emit(&self, event: &Event<'_>);
    fn emit_span(&self, _span: &SpanRecord) {}
    fn enabled(&self, _level: Level, _target: &'static str) -> bool {
        true
    }
    fn flush(&self) {}
}

static MAX_LEVEL: AtomicU8 = AtomicU8::new(Level::Info as u8);

pub fn set_max_level(level: Level) {
    MAX_LEVEL.store(level as u8, Ordering::Relaxed);
}

pub fn max_level() -> Level {
    match MAX_LEVEL.load(Ordering::Relaxed) {
        1 => Level::Error,
        2 => Level::Warn,
        3 => Level::Info,
        4 => Level::Debug,
        _ => Level::Trace,
    }
}

pub const STATIC_MAX_LEVEL: u8 = static_max_level();

const fn static_max_level() -> u8 {
    if cfg!(feature = "log-max-level-off") {
        0
    } else if cfg!(feature = "log-max-level-error") {
        Level::Error as u8
    } else if cfg!(feature = "log-max-level-warn") {
        Level::Warn as u8
    } else if cfg!(feature = "log-max-level-info") {
        Level::Info as u8
    } else if cfg!(feature = "log-max-level-debug") {
        Level::Debug as u8
    } else if cfg!(feature = "log-max-level-trace") {
        Level::Trace as u8
    } else {
        u8::MAX
    }
}

#[inline]
pub fn level_enabled(level: Level, _target: &'static str) -> bool {
    (level as u8) <= MAX_LEVEL.load(Ordering::Relaxed)
}

/// The logging entries of the framework's macros: the gate and the record
/// a log macro expansion uses, for expansions that cannot form
/// `format_args!` in place.
pub mod generated {
    use super::{Level, Metadata, STATIC_MAX_LEVEL, dispatch, level_enabled};

    /// Whether a record of `level` for `target` reaches the sinks: the
    /// compile-time `log-max-level-*` ceiling and the runtime level, as a
    /// log macro checks before formatting.
    #[inline]
    #[mirui::native(path = "__macro_support")]
    // Without a `log-max-level-*` feature the ceiling is `u8::MAX`.
    #[allow(clippy::absurd_extreme_comparisons)]
    pub fn log_enabled(level: Level, target: &'static str) -> bool {
        (level as u8) <= STATIC_MAX_LEVEL && level_enabled(level, target)
    }

    /// Record `message` at `level` for `target`, as a log macro does.
    #[mirui::native(path = "__macro_support")]
    pub fn log(level: Level, target: &'static str, message: &str) {
        if log_enabled(level, target) {
            dispatch(&Metadata { level, target }, format_args!("{message}"));
        }
    }
}

struct Slot {
    id: usize,
    sink: Box<dyn Sink>,
}

#[derive(Default)]
struct Registry {
    slots: Vec<Slot>,
    last_id: usize,
}

#[cfg(feature = "std")]
mod registry {
    use super::*;
    use std::sync::{OnceLock, RwLock};

    fn state() -> &'static RwLock<Registry> {
        static STATE: OnceLock<RwLock<Registry>> = OnceLock::new();
        STATE.get_or_init(RwLock::default)
    }

    pub(super) fn read(f: impl FnOnce(&[Slot])) {
        f(&state().read().expect("log registry poisoned").slots);
    }

    pub(super) fn write<R>(f: impl FnOnce(&mut Registry) -> R) -> R {
        f(&mut state().write().expect("log registry poisoned"))
    }
}

#[cfg(not(feature = "std"))]
mod registry {
    use super::*;
    use core::cell::RefCell;

    static STATE: critical_section::Mutex<RefCell<Registry>> =
        critical_section::Mutex::new(RefCell::new(Registry {
            slots: Vec::new(),
            last_id: 0,
        }));

    pub(super) fn read(f: impl FnOnce(&[Slot])) {
        critical_section::with(|cs| f(&STATE.borrow(cs).borrow().slots));
    }

    pub(super) fn write<R>(f: impl FnOnce(&mut Registry) -> R) -> R {
        critical_section::with(|cs| f(&mut STATE.borrow(cs).borrow_mut()))
    }
}

/// Add a process-wide sink until [`clear_sinks`] is called.
pub fn install_sink(sink: Box<dyn Sink>) {
    registry::write(|state| state.slots.push(Slot { id: 0, sink }));
}

/// A process-wide listener. Dropping it removes just this registration.
#[must_use = "keep the subscription alive while listening"]
pub struct Subscription(usize);

/// Listen alongside installed sinks for the lifetime of the returned handle.
///
/// Registry changes, including dropping a subscription, must happen outside
/// sink callbacks. Callbacks run under a shared registry borrow.
pub fn subscribe(sink: impl Sink + 'static) -> Subscription {
    let sink = Box::new(sink);
    registry::write(|state| {
        // Never reuse a key, even if clear_sinks invalidated a live handle.
        let id = state
            .last_id
            .checked_add(1)
            .expect("log subscription IDs exhausted");
        state.last_id = id;
        state.slots.push(Slot { id, sink });
        Subscription(id)
    })
}

impl Drop for Subscription {
    fn drop(&mut self) {
        // A sink can own other subscriptions. Run its destructor outside the lock.
        let removed = registry::write(|state| {
            let i = state.slots.iter().position(|slot| slot.id == self.0)?;
            Some(state.slots.remove(i))
        });
        drop(removed);
    }
}

/// Remove all installed and scoped sinks. Outstanding handles become inert.
pub fn clear_sinks() {
    drop(registry::write(|state| core::mem::take(&mut state.slots)));
}

pub fn dispatch(meta: &Metadata, args: core::fmt::Arguments<'_>) {
    let event = Event {
        meta,
        time_ns: clock_now_ns(),
        args: &args,
    };
    registry::read(|slots| {
        for slot in slots {
            if slot.sink.enabled(meta.level, meta.target) {
                slot.sink.emit(&event);
            }
        }
    });
}

pub fn dispatch_span(span: &SpanRecord) {
    registry::read(|slots| {
        for slot in slots {
            slot.sink.emit_span(span);
        }
    });
}

fn clock_now_ns() -> u64 {
    crate::core::time::clock_now_ns()
}

#[macro_export]
macro_rules! __mirui_log {
    (target: $target:expr, $lvl:expr, $($arg:tt)+) => {{
        static META: $crate::core::log::Metadata = $crate::core::log::Metadata {
            level: $lvl,
            target: $target,
        };
        if $crate::core::log::generated::log_enabled(META.level, META.target) {
            $crate::core::log::dispatch(&META, ::core::format_args!($($arg)+));
        }
    }};
    ($lvl:expr, $($arg:tt)+) => {{
        static META: $crate::core::log::Metadata = $crate::core::log::Metadata {
            level: $lvl,
            target: ::core::module_path!(),
        };
        if $crate::core::log::generated::log_enabled(META.level, META.target) {
            $crate::core::log::dispatch(&META, ::core::format_args!($($arg)+));
        }
    }};
}

#[macro_export]
macro_rules! error {
    (target: $target:expr, $($arg:tt)+) => (
        $crate::__mirui_log!(target: $target, $crate::core::log::Level::Error, $($arg)+)
    );
    ($($arg:tt)+) => (
        $crate::__mirui_log!($crate::core::log::Level::Error, $($arg)+)
    );
}

#[macro_export]
macro_rules! warn {
    (target: $target:expr, $($arg:tt)+) => (
        $crate::__mirui_log!(target: $target, $crate::core::log::Level::Warn, $($arg)+)
    );
    ($($arg:tt)+) => (
        $crate::__mirui_log!($crate::core::log::Level::Warn, $($arg)+)
    );
}

#[macro_export]
macro_rules! info {
    (target: $target:expr, $($arg:tt)+) => (
        $crate::__mirui_log!(target: $target, $crate::core::log::Level::Info, $($arg)+)
    );
    ($($arg:tt)+) => (
        $crate::__mirui_log!($crate::core::log::Level::Info, $($arg)+)
    );
}

#[macro_export]
macro_rules! debug {
    (target: $target:expr, $($arg:tt)+) => (
        $crate::__mirui_log!(target: $target, $crate::core::log::Level::Debug, $($arg)+)
    );
    ($($arg:tt)+) => (
        $crate::__mirui_log!($crate::core::log::Level::Debug, $($arg)+)
    );
}

#[macro_export]
macro_rules! trace {
    (target: $target:expr, $($arg:tt)+) => (
        $crate::__mirui_log!(target: $target, $crate::core::log::Level::Trace, $($arg)+)
    );
    ($($arg:tt)+) => (
        $crate::__mirui_log!($crate::core::log::Level::Trace, $($arg)+)
    );
}

#[cfg(test)]
#[path = "../../../tests/unit/core/log/tests.rs"]
mod tests;
