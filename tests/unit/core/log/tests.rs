use super::*;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use core::fmt::Write;
use std::sync::{Mutex, MutexGuard};

struct TestScope {
    _lock: MutexGuard<'static, ()>,
    level: Level,
}

impl TestScope {
    fn new() -> Self {
        Self {
            _lock: TEST_MUTEX.lock().unwrap(),
            level: max_level(),
        }
    }
}

impl Drop for TestScope {
    fn drop(&mut self) {
        clear_sinks();
        set_max_level(self.level);
    }
}

struct ThreadSink<S> {
    owner: std::thread::ThreadId,
    sink: S,
}

impl<S: Sink> Sink for ThreadSink<S> {
    fn enabled(&self, level: Level, target: &'static str) -> bool {
        std::thread::current().id() == self.owner && self.sink.enabled(level, target)
    }

    fn emit(&self, event: &Event<'_>) {
        self.sink.emit(event);
    }

    fn emit_span(&self, span: &SpanRecord) {
        if std::thread::current().id() == self.owner {
            self.sink.emit_span(span);
        }
    }
}

fn install_test_sink(sink: impl Sink + 'static) {
    install_sink(Box::new(ThreadSink {
        owner: std::thread::current().id(),
        sink,
    }));
}

struct CaptureSink {
    rows: Arc<Mutex<Vec<String>>>,
}

impl Sink for CaptureSink {
    fn emit(&self, event: &Event<'_>) {
        let mut msg = String::new();
        write!(&mut msg, "{}", event.args).unwrap();
        self.rows.lock().unwrap().push(alloc::format!(
            "{}:{}:{}",
            event.meta.level.as_str(),
            event.meta.target,
            msg
        ));
    }
}

fn install_capture() -> Arc<Mutex<Vec<String>>> {
    clear_sinks();
    let rows: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    install_test_sink(CaptureSink { rows: rows.clone() });
    rows
}

#[test]
fn capture_does_not_observe_or_allocate_on_other_test_threads() {
    let _scope = TestScope::new();
    set_max_level(Level::Info);
    let rows = install_capture();
    let allocations = std::thread::spawn(|| {
        crate::test_support::tracked_allocations(|| {
            crate::warn!("unrelated test warning");
        })
    })
    .join()
    .unwrap();
    assert!(rows.lock().unwrap().is_empty());
    assert_eq!(allocations, 0);
}

#[test]
fn static_max_level_default_is_open() {
    assert_eq!(STATIC_MAX_LEVEL, u8::MAX);
}

#[test]
fn level_ordering() {
    assert!(Level::Error < Level::Warn);
    assert!(Level::Warn < Level::Info);
    assert!(Level::Info < Level::Debug);
    assert!(Level::Debug < Level::Trace);
}

#[test]
fn info_reaches_sink() {
    let _scope = TestScope::new();
    set_max_level(Level::Info);
    let rows = install_capture();
    crate::info!("hello {}", 42);
    let captured = rows.lock().unwrap().clone();
    assert_eq!(captured.len(), 1);
    assert!(captured[0].starts_with("INFO:"));
    assert!(captured[0].ends_with(":hello 42"));
}

#[test]
fn debug_gated_by_max_level() {
    let _scope = TestScope::new();
    set_max_level(Level::Info);
    let rows = install_capture();
    crate::debug!("shhh {}", 7);
    assert!(rows.lock().unwrap().is_empty());
    set_max_level(Level::Debug);
    crate::debug!("now {}", 8);
    assert_eq!(rows.lock().unwrap().len(), 1);
}

#[test]
fn filter_miss_short_circuits_args() {
    let _scope = TestScope::new();
    set_max_level(Level::Error);
    install_capture();
    let mut side_effect = 0;
    crate::info!("{}", {
        side_effect += 1;
        "boom"
    });
    assert_eq!(side_effect, 0, "format_args should not evaluate when gated");
}

#[test]
fn debug_format_works() {
    let _scope = TestScope::new();
    set_max_level(Level::Info);
    let rows = install_capture();
    let v = alloc::vec![1u32, 2, 3];
    crate::info!("{:?}", v);
    let captured = rows.lock().unwrap().clone();
    assert!(captured[0].ends_with(":[1, 2, 3]"), "got {:?}", captured);
}

#[test]
fn custom_target() {
    let _scope = TestScope::new();
    set_max_level(Level::Info);
    let rows = install_capture();
    crate::warn!(target: "mirui::custom", "x");
    let captured = rows.lock().unwrap().clone();
    assert!(
        captured[0].starts_with("WARN:mirui::custom:"),
        "got {:?}",
        captured
    );
}

#[test]
fn dispatch_fans_out_to_all_sinks() {
    let _scope = TestScope::new();
    set_max_level(Level::Info);
    clear_sinks();
    let a: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let b: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    install_test_sink(CaptureSink { rows: a.clone() });
    install_test_sink(CaptureSink { rows: b.clone() });
    crate::info!("fan-out {}", 1);
    assert_eq!(a.lock().unwrap().len(), 1);
    assert_eq!(b.lock().unwrap().len(), 1);
}

#[test]
fn subscriptions_end_independently_and_clear_invalidates_old_handles() {
    let _scope = TestScope::new();
    set_max_level(Level::Info);
    let permanent = install_capture();
    let listen = || {
        let rows = Arc::new(Mutex::new(Vec::new()));
        let subscription = subscribe(ThreadSink {
            owner: std::thread::current().id(),
            sink: CaptureSink { rows: rows.clone() },
        });
        (subscription, rows)
    };
    let (first, a) = listen();
    let (second, b) = listen();
    crate::info!("both");
    drop(first);
    crate::info!("one");
    assert_eq!(permanent.lock().unwrap().len(), 2);
    assert_eq!(a.lock().unwrap().len(), 1);
    assert_eq!(b.lock().unwrap().len(), 2);

    clear_sinks();
    let (_last, c) = listen();
    drop(second);
    crate::info!("new");
    assert_eq!(permanent.lock().unwrap().len(), 2);
    assert_eq!(b.lock().unwrap().len(), 2);
    assert_eq!(c.lock().unwrap().len(), 1);
}

#[test]
fn span_dispatch_reaches_sinks() {
    let _scope = TestScope::new();
    set_max_level(Level::Info);

    struct SpanCapture(Arc<Mutex<Vec<(&'static str, u64)>>>);
    impl Sink for SpanCapture {
        fn emit(&self, _: &Event<'_>) {}
        fn emit_span(&self, span: &SpanRecord) {
            self.0.lock().unwrap().push((span.name, span.elapsed_ns()));
        }
    }

    clear_sinks();
    let rows: Arc<Mutex<Vec<(&'static str, u64)>>> = Arc::new(Mutex::new(Vec::new()));
    install_test_sink(SpanCapture(rows.clone()));

    let _serial = crate::core::perf::tests::SERIAL.lock().unwrap();
    let mut capture =
        crate::core::perf::Capture::new(crate::core::perf::DEFAULT_TRACE_BUDGET).unwrap();
    {
        let _g = crate::core::perf::enter("test.span");
    }
    capture.stop();
    capture.drain_events(|_, _| {});

    let captured = rows.lock().unwrap().clone();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].0, "test.span");
}

#[test]
fn sink_enabled_gate_skips_emit() {
    let _scope = TestScope::new();
    set_max_level(Level::Trace);

    struct MinInfo(Arc<Mutex<Vec<String>>>);
    impl Sink for MinInfo {
        fn emit(&self, event: &Event<'_>) {
            self.0
                .lock()
                .unwrap()
                .push(event.meta.level.as_str().to_string());
        }
        fn enabled(&self, level: Level, _target: &'static str) -> bool {
            level <= Level::Info
        }
    }

    clear_sinks();
    let rows: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    install_test_sink(MinInfo(rows.clone()));
    crate::info!("keep");
    crate::debug!("drop");
    let captured = rows.lock().unwrap().clone();
    assert_eq!(captured, alloc::vec!["INFO".to_string()]);
}

static TEST_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());
