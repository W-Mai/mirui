mirui_test_support::install_tracking_allocator!();

#[path = "../support/mod.rs"]
pub(crate) mod support;

mod host_manifest;
mod host_upload;
#[cfg(feature = "device")]
mod loopback_mirror;
