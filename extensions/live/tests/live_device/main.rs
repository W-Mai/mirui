mirui_test_support::install_tracking_allocator!();

#[cfg(feature = "device")]
mod device_logs;
#[cfg(feature = "device")]
mod device_manifest;
mod wire_protocol;
