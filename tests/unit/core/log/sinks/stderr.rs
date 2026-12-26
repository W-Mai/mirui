use super::*;
use crate::core::log::Metadata;

#[test]
fn stderr_output_does_not_allocate() {
    static META: Metadata = Metadata {
        level: Level::Warn,
        target: "mirui::test",
    };
    let sink = StderrSink::warn();
    let allocations = crate::test_support::tracked_allocations(|| {
        sink.emit(&Event {
            meta: &META,
            time_ns: 0,
            args: &format_args!("warning {}", 42),
        });
    });
    assert_eq!(allocations, 0);
}

#[test]
fn suppress_guard_is_reentrant_and_restores_on_drop() {
    let sink = StderrSink::warn();
    assert!(!StderrSink::is_suppressed());
    assert!(sink.enabled(Level::Warn, "mirui::test"));

    let outer = StderrSink::suppress();
    assert!(StderrSink::is_suppressed());
    assert!(!sink.enabled(Level::Error, "mirui::test"));

    {
        let _inner = StderrSink::suppress();
        assert!(StderrSink::is_suppressed());
    }
    // Outer guard still holds suppression after inner drops.
    assert!(StderrSink::is_suppressed());
    assert!(!sink.enabled(Level::Warn, "mirui::test"));

    drop(outer);
    assert!(!StderrSink::is_suppressed());
    assert!(sink.enabled(Level::Warn, "mirui::test"));
}
