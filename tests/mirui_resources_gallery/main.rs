mirui_test_support::install_tracking_allocator!();

#[cfg(feature = "audio")]
mod audio_bus_allocations;
#[cfg(feature = "gallery")]
mod gallery_demo_render_snapshot;
#[cfg(feature = "gallery")]
mod gallery_demos;
#[cfg(feature = "gallery")]
mod gallery_play_allocation_tests;
#[cfg(feature = "gallery")]
mod gallery_semantic_widgets;
mod image_source_bindings;
mod localized_read;
#[cfg(feature = "std")]
mod resource_loading;
#[cfg(feature = "std")]
mod source_loading;
