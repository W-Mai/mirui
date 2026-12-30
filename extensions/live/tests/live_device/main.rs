mirui_test_support::install_tracking_allocator!();

#[cfg(feature = "device")]
pub(crate) static LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[path = "../support/mod.rs"]
pub(crate) mod support;

#[cfg(all(feature = "device", feature = "host"))]
mod aot_diagnostics;
#[cfg(feature = "vm")]
mod device_display_sync;
#[cfg(feature = "vm")]
mod device_logs;
#[cfg(feature = "vm")]
mod device_manifest;
#[cfg(feature = "vm")]
mod host_model_mirror;
mod wire_protocol;
