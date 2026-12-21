mirui_test_support::install_tracking_allocator!();

mod host_manifest;
mod host_upload;
#[cfg(feature = "device")]
mod loopback_mirror;
