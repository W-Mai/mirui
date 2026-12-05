#[test]
fn ui() {
    let t = trybuild::TestCases::new();
    t.pass("tests/ui/layout_responsive.rs");
    t.pass("tests/ui/reactive_position.rs");
    t.pass("tests/ui/cached_if_widget_slot.rs");
    t.pass("tests/ui/on_qualified_path.rs");
    t.compile_fail("tests/ui/duplicate_widget_attributes.rs");
    t.compile_fail("tests/ui/layout_container_false.rs");
    t.compile_fail("tests/ui/layout_too_many_dependencies.rs");
    t.compile_fail("tests/ui/layout_undeclared_value.rs");
    t.compile_fail("tests/ui/on_non_tap_with_args.rs");
    t.compile_fail("tests/ui/on_unknown_event.rs");
    t.compile_fail("tests/ui/on_form_a_inside_body.rs");
    t.compile_fail("tests/ui/cached_if_uncontained_reactive.rs");
    t.compile_fail("tests/ui/cached_if_uncontained_slot.rs");
    t.compile_fail("tests/ui/cached_match_uncontained_reactive.rs");
    t.compile_fail("tests/ui/cached_match_uncontained_slot.rs");
}

#[test]
fn native_panic_contracts() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui/native_panic_sites.rs");
}

#[test]
fn native_argument_placement() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui/native_argument_placement.rs");
}

#[test]
fn model_contracts() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui/model_async_method.rs");
    t.compile_fail("tests/ui/model_borrowed_read.rs");
    t.compile_fail("tests/ui/model_borrowed_write.rs");
    t.compile_fail("tests/ui/model_duplicate_impl.rs");
    t.compile_fail("tests/ui/model_effect_alias_collision.rs");
    t.compile_fail("tests/ui/model_private_observer.rs");
}
