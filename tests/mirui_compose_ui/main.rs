mirui_test_support::install_tracking_allocator!();

#[path = "../support/mod.rs"]
pub(crate) mod support;

mod builder_construction;
mod compose_factory;
mod compose_integration;
mod compose_props;
mod compose_resources;
mod compose_root_order;
mod effect_widget_panic_fix;
mod follow_contour_alloc;
mod id_attr;
mod match_syntax;
mod niche;
mod niche_compose;
mod on_demand_views;
mod presence_transitions;
mod preview_physical;
mod property_constraints;
mod property_field_projection;
mod property_style_animation;
mod reactive_cached_if;
mod reactive_cached_match;
mod retirement_authoring;
mod root_attachment;
mod style_bindings;
mod ui_authoring_semantics;
mod ui_code_block;
mod view_query_api;
mod view_systems_api;
mod walk_sibling_order;
