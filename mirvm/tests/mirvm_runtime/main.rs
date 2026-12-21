mirui_test_support::install_tracking_allocator!();

#[path = "../support/mod.rs"]
pub(crate) mod support;

#[cfg(feature = "std")]
mod cow_slices;
#[cfg(feature = "std")]
mod lang_namespace;
#[cfg(feature = "std")]
mod lend_row;
#[cfg(feature = "std")]
mod mirx_paint;
#[cfg(feature = "std")]
mod module_sources;
mod native_bind;
#[cfg(feature = "std")]
mod native_runtime;
#[cfg(feature = "std")]
mod native_style_sheet;
#[cfg(feature = "std")]
mod package_graft;
#[cfg(feature = "std")]
mod paint_ctx;
#[cfg(feature = "std")]
mod paint_read;
#[cfg(feature = "std")]
mod ref_offset_and_trap_message;
#[cfg(feature = "std")]
mod security_and_hardening;
#[cfg(feature = "std")]
mod typed_animated;
#[cfg(feature = "std")]
mod view_triggers;
#[cfg(feature = "std")]
mod vm_runtime;
