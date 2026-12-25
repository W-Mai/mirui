//! Consolidated compile-time contract suite for `mirui`.
//!
//! All `trybuild` fixtures share a single [`trybuild::TestCases`] instance so
//! Cargo runs one nested build for the crate instead of spawning a fresh
//! invocation per topic.

#[test]
fn mirui_compile_contracts() {
    let cases = trybuild::TestCases::new();

    // compose_backend! diagnostics
    cases.compile_fail("tests/compose_backend_fail/*.rs");

    // Composition resource borrow scopes
    cases.compile_fail("tests/compose_resource_contracts/fail/*.rs");

    // Typed event source, route, layout notification, and cell creation capabilities
    cases.pass("tests/event_type_contracts/pass/*.rs");
    cases.compile_fail("tests/event_type_contracts/fail/*.rs");

    // Authoring prelude & explicit ECS/backend boundaries
    cases.pass("tests/prelude_contracts/explicit_ecs.rs");
    cases.compile_fail("tests/prelude_contracts/default_world.rs");
    cases.pass("tests/prelude_contracts/explicit_draw.rs");
    cases.compile_fail("tests/prelude_contracts/default_draw.rs");
    cases.compile_fail("tests/prelude_contracts/raw_layout.rs");
    cases.compile_fail("tests/prelude_contracts/scope_world.rs");
    cases.compile_fail("tests/prelude_contracts/reactive_world.rs");
    cases.compile_fail("tests/prelude_contracts/reactive_scope.rs");
    cases.pass("tests/prelude_contracts/framework_system_descriptors.rs");
    cases.compile_fail("tests/prelude_contracts/framework_system_callbacks.rs");
    cases.compile_fail("tests/prelude_contracts/scope_constructor.rs");
    cases.compile_fail("tests/prelude_contracts/raw_builder.rs");
    cases.compile_fail("tests/prelude_contracts/default_builder.rs");
    cases.compile_fail("tests/prelude_contracts/raw_theme.rs");
    cases.compile_fail("tests/prelude_contracts/raw_root_tap.rs");
    cases.compile_fail("tests/prelude_contracts/raw_transform.rs");

    // Query and view read-only borrow contracts
    cases.compile_fail("tests/query_borrow_contracts/*.rs");
    cases.compile_fail("tests/view_query_contracts/*.rs");

    // Surface DMA transport typestate contracts
    cases.compile_fail("tests/surface_transport_contracts/*.rs");

    // ui! macro diagnostic snapshots
    cases.compile_fail("tests/ui_diagnostics_fail/*.rs");
}
