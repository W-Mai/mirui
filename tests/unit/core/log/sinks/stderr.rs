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
