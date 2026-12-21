mirui_test_support::install_tracking_allocator!();

#[path = "../support/mod.rs"]
pub(crate) mod support;

#[cfg(feature = "device")]
mod device_logs;
#[cfg(feature = "device")]
mod device_manifest;
mod wire_protocol;
