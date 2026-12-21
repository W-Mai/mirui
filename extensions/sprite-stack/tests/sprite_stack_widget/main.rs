mirui_test_support::install_tracking_allocator!();

#[path = "../support/mod.rs"]
pub(crate) mod support;

mod indexed;
mod stage_content;
#[cfg(not(target_os = "none"))]
mod stage_generated;
#[cfg(not(target_os = "none"))]
mod stage_policy;
mod terrain;
mod viewport;
mod viewport_lod;
mod viewport_overlay;
mod widget;
