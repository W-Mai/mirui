mirui_test_support::install_tracking_allocator!();

mod backend_target;
mod backend_target_scope;
mod band_rendering;
mod bounded_text_binding;
mod compose_backend_basic;
mod coverage_font_fixture;
mod coverage_render_regression;
mod dirty_plan_allocations;
mod dirty_query_contract;
mod draw_tests;
mod mirx_fixture_compatibility;
#[cfg(feature = "std")]
mod multi_font_bundle;
mod offscreen_gate_routing;
mod paint_coverage_contract;
mod render_allocation_tests;
mod sdf_atlas_fixture;
mod sdf_render_regression;
mod text_bounded_layout;
mod text_engine_simple;
mod text_layout_handle_allocations;
mod text_paragraph_controls;
mod text_path_api;
mod theme_swap_visual;
mod theme_tests;
#[cfg(feature = "tui")]
mod tui_backend;
