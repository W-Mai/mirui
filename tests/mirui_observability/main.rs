mirui_test_support::install_tracking_allocator!();

/// Single process-wide serialization lock for tests that mutate global
/// observability state (`perf::Capture`, global log sinks, or global mock clock).
pub(crate) static GLOBAL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub(crate) use GLOBAL_LOCK as CAPTURE_LOCK;
pub(crate) use GLOBAL_LOCK as LOG_LOCK;

#[cfg(feature = "std")]
mod frame_trace;
mod log_macros;
mod perf_report_builder;
mod time_plumbing;
