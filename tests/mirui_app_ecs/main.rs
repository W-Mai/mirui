mirui_test_support::install_tracking_allocator!();

#[path = "../support/mod.rs"]
pub(crate) mod support;
pub(crate) use mirui_test_support::alloc_track as tracking_allocator;

mod app_builder;
mod app_event_runtime;
mod app_runner;
mod budget_frame_order;
mod component_attribute;
mod component_read_context;
mod ecs_tests;
mod host_embedding_seams;
mod layout_builders;
mod layout_events;
mod layout_tests;
mod plugin_hooks;
mod preview;
mod required_components;
mod system_authoring;
#[cfg(feature = "std")]
mod timer_macro;
