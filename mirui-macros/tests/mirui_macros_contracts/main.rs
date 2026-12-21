//! Consolidated compile-time contract suite for `mirui-macros`.
//!
//! All macro UI tests share a single [`trybuild::TestCases`] instance so Cargo
//! performs one nested compilation for the crate.

#[test]
fn mirui_macros_compile_contracts() {
    let cases = trybuild::TestCases::new();

    // #[animate]
    cases.pass("tests/ui/animate_roles.rs");
    cases.compile_fail("tests/ui/animate_raw_world.rs");
    cases.compile_fail("tests/ui/animate_non_component.rs");

    // #[component] and outputs
    cases.pass("tests/ui/component_model_roles.rs");
    cases.pass("tests/ui/component_conditional_fields.rs");
    cases.compile_fail("tests/ui/component_arguments.rs");
    cases.compile_fail("tests/ui/component_widget_inputs.rs");
    cases.compile_fail("tests/ui/component_tuple_model.rs");
    cases.compile_fail("tests/ui/component_enum_model.rs");
    cases.compile_fail("tests/ui/component_projection.rs");
    cases.compile_fail("tests/ui/component_optional_mut.rs");
    cases.compile_fail("tests/ui/component_unsupported_roles.rs");
    cases.pass("tests/ui/component_output_dependencies.rs");
    cases.compile_fail("tests/ui/component_output_source.rs");
    cases.compile_fail("tests/ui/component_output_kind.rs");
    cases.compile_fail("tests/ui/component_output_field_history.rs");
    cases.compile_fail("tests/ui/component_output_conditional_tuple.rs");

    // #[compose]
    cases.pass("tests/ui/compose_roles.rs");
    cases.compile_fail("tests/ui/compose_attribute_arguments.rs");
    cases.compile_fail("tests/ui/compose_invalid_model_role.rs");
    cases.compile_fail("tests/ui/compose_model_pattern.rs");
    cases.compile_fail("tests/ui/compose_projection.rs");
    cases.compile_fail("tests/ui/compose_raw_model_call.rs");
    cases.compile_fail("tests/ui/compose_unsupported_role.rs");
    cases.compile_fail("tests/ui/compose_prop_field_type.rs");
    cases.compile_fail("tests/ui/compose_prop_source_type.rs");

    // #[event]
    cases.pass("tests/ui/event_roles.rs");
    cases.compile_fail("tests/ui/event_world_escape.rs");
    cases.compile_fail("tests/ui/event_commands_arguments.rs");

    // #[system]
    cases.compile_fail("tests/ui/system_world_escape.rs");
    cases.compile_fail("tests/ui/system_raw_constructor.rs");
    cases.compile_fail("tests/ui/system_macro_constructor.rs");
    cases.compile_fail("tests/ui/system_priority_mutation.rs");
    cases.compile_fail("tests/ui/system_duplicate_binding.rs");
    cases.compile_fail("tests/ui/system_parameter_attribute.rs");
    cases.pass("tests/ui/system_relative_paths.rs");

    // #[timer]
    cases.pass("tests/ui/timer_roles.rs");
    cases.compile_fail("tests/ui/timer_raw_world.rs");
    cases.compile_fail("tests/ui/timer_multiple_schedules.rs");
    cases.compile_fail("tests/ui/timer_duplicate_capability.rs");
    cases.compile_fail("tests/ui/timer_optional_model.rs");

    // ui!, #[native], and #[model]
    cases.pass("tests/ui/layout_responsive.rs");
    cases.pass("tests/ui/reactive_position.rs");
    cases.pass("tests/ui/cached_if_widget_slot.rs");
    cases.pass("tests/ui/on_qualified_path.rs");
    cases.compile_fail("tests/ui/duplicate_widget_attributes.rs");
    cases.compile_fail("tests/ui/layout_container_false.rs");
    cases.compile_fail("tests/ui/layout_too_many_dependencies.rs");
    cases.compile_fail("tests/ui/layout_undeclared_value.rs");
    cases.compile_fail("tests/ui/on_non_tap_with_args.rs");
    cases.compile_fail("tests/ui/on_unknown_event.rs");
    cases.compile_fail("tests/ui/on_form_a_inside_body.rs");
    cases.compile_fail("tests/ui/cached_if_uncontained_reactive.rs");
    cases.compile_fail("tests/ui/cached_if_uncontained_slot.rs");
    cases.compile_fail("tests/ui/cached_match_uncontained_reactive.rs");
    cases.compile_fail("tests/ui/cached_match_uncontained_slot.rs");
    cases.compile_fail("tests/ui/native_panic_sites.rs");
    cases.compile_fail("tests/ui/native_argument_placement.rs");
    cases.compile_fail("tests/ui/model_async_method.rs");
    cases.compile_fail("tests/ui/model_borrowed_read.rs");
    cases.compile_fail("tests/ui/model_borrowed_write.rs");
    cases.compile_fail("tests/ui/model_duplicate_impl.rs");
    cases.compile_fail("tests/ui/model_effect_alias_collision.rs");
    cases.compile_fail("tests/ui/model_private_observer.rs");

    // #[view]
    cases.pass("tests/ui/view_explicit_roles.rs");
    cases.compile_fail("tests/ui/view_raw_parameter.rs");
    cases.compile_fail("tests/ui/view_non_component_filter.rs");
    cases.compile_fail("tests/ui/view_duplicate_watch.rs");
    cases.compile_fail("tests/ui/view_empty_roles.rs");
    cases.compile_fail("tests/ui/view_raw_constructors.rs");
    cases.compile_fail("tests/ui/view_raw_configuration.rs");
    cases.compile_fail("tests/ui/view_raw_types.rs");
}
