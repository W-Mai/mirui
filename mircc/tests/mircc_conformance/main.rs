mirui_test_support::install_tracking_allocator!();

#[path = "../support/mod.rs"]
pub(crate) mod support;

mod animate_parity;
mod class_precedence;
mod compose_args;
mod compose_style_params;
mod differential_conformance;
mod ecs_systems;
mod enchant_parity;
mod install_and_event;
mod install_style_sheet;
mod local_components;
mod model_watch_conformance;
mod presence_parity;
mod resolve_parity;
mod responsive_parity;
mod scheduled_extractors;
mod slot_parity;
mod text_parity;
mod typed_animate_parity;
mod typed_compose_parity;
mod typed_language_parity;
mod typed_system_parity;
mod typed_widgets_parity;
mod ui_attribute_parity;
mod walk_order;
mod widget_parity;
