//! A module's own required components on deferred insertions.
mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::input::event::scroll::{ScrollConfig, ScrollOffset};
use mirvm::{Module, ModuleId, ModulePackage, Val, VmError, VmRuntime};
use support::{Headless, entity};

const SOURCE: &str = r#"
    #[component]
    pub struct Target;

    #[component]
    #[requires(Group, State)]
    #[derive(Default)]
    pub struct Source;

    #[component]
    #[requires(Source, State, ScrollConfig)]
    #[derive(Default)]
    pub struct Group;

    #[component]
    pub struct State(pub i32);
    impl Default for State {
        fn default() -> Self { Self(42) }
    }

    #[compose(export)]
    pub fn panel() {
        ui! { View (id: "node") [Target] }
    }

    #[system]
    fn add(q: query!(Entity, Target), c: commands!()) {
        for (e, _) in q { c.insert(e, Source); }
    }

    #[system]
    fn explicit(q: query!(Entity, Target), c: commands!()) {
        for (e, _) in q {
            c.insert(e, State(13));
            c.insert(e, ScrollConfig { elastic: false, ..Default::default() });
            c.insert(e, Group);
            c.insert(e, Source);
        }
    }

    #[system]
    fn clear(q: query!(Entity, Target), c: commands!()) {
        for (e, _) in q {
            c.remove::<ScrollOffset>(e);
            c.remove::<State>(e);
            c.remove::<Source>(e);
        }
    }

    #[system]
    fn remount(q: query!(Entity, Target), c: commands!()) {
        for (e, _) in q {
            c.remove::<ScrollConfig>(e);
            c.insert(e, Group);
            c.insert(e, State(77));
        }
    }

    #[system]
    fn abort(q: query!(Entity, Target), c: commands!()) {
        for (e, _) in q { c.insert(e, Source); panic!("cancel"); }
    }

    #[system]
    fn retire(q: query!(Entity, Target), c: commands!()) {
        for (e, _) in q { c.despawn(e); c.insert(e, Source); }
    }
"#;

fn packaged(source: &str) -> Module {
    let out = Compiler::new()
        .compile_str(source)
        .unwrap_or_else(|e| panic!("{e}"));
    let bytes = ModulePackage::new(out.mrvm_bytes).encode_mirx().unwrap();
    Module::from_mirx(bytes).unwrap()
}

fn setup(source: &str) -> (Headless, ModuleId) {
    let module = packaged(source);
    let mut app = App::headless(40, 40);
    let root = app.spawn_root().id();
    let id = VmRuntime::instantiate_module(&mut app.world, &module).unwrap();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).unwrap();
    (app, id)
}

#[test]
fn insertion_completes_transitive_requirements_before_the_next_command() {
    let (mut app, id) = setup(SOURCE);
    let node = entity(&app.world, "node");
    let world = &mut app.world;
    let present = |world: &mirui::ecs::World, ty| {
        VmRuntime::local_component_fields(world, node, id, ty).is_some()
    };
    let state = |world: &mirui::ecs::World| {
        VmRuntime::local_component_fields(world, node, id, 3).unwrap()[0]
    };
    VmRuntime::call_named(world, id, "add", &[]).unwrap();
    assert!(present(world, 1));
    assert!(present(world, 2));
    assert_eq!(state(world), Val::i32(42));
    assert!(world.has::<ScrollOffset>(node));
    assert!(world.get::<ScrollConfig>(node).unwrap().elastic);

    VmRuntime::call_named(world, id, "explicit", &[]).unwrap();
    assert_eq!(state(world), Val::i32(13));
    assert!(!world.get::<ScrollConfig>(node).unwrap().elastic);
    VmRuntime::call_named(world, id, "clear", &[]).unwrap();
    assert!(present(world, 2));
    assert!(!present(world, 1));
    assert!(!present(world, 3));
    assert!(!world.has::<ScrollOffset>(node));

    // Group is already present. Replacing Source must not replay Group.
    VmRuntime::call_named(world, id, "add", &[]).unwrap();
    assert_eq!(state(world), Val::i32(42));
    assert!(!world.has::<ScrollOffset>(node));
    VmRuntime::call_named(world, id, "remount", &[]).unwrap();
    assert_eq!(state(world), Val::i32(77));
    assert!(world.has::<ScrollOffset>(node));
}

#[test]
fn discarded_commands_never_run_local_or_host_defaults() {
    let (mut app, id) = setup(SOURCE);
    let node = entity(&app.world, "node");
    let world = &mut app.world;
    assert!(VmRuntime::call_named(world, id, "abort", &[]).is_err());
    for ty in 1..=3 {
        assert!(VmRuntime::local_component_fields(world, node, id, ty).is_none());
    }
    assert!(!world.has::<ScrollOffset>(node));
    VmRuntime::call_named(world, id, "retire", &[]).unwrap();
    assert!(!world.is_alive(node));
    assert!(
        world
            .resource::<mirui::input::event::scroll::ScrollMotion>()
            .is_none()
    );
}

#[path = "../../tests/support/tracking_allocator.rs"]
mod tracking_allocator;

#[test]
fn warm_insertions_needing_no_new_storage_allocate_nothing() {
    let (mut app, id) = setup(SOURCE);
    let world = &mut app.world;
    for _ in 0..3 {
        VmRuntime::call_named(world, id, "add", &[]).unwrap();
    }
    let requests = tracking_allocator::tracked_allocations(|| {
        for _ in 0..100 {
            VmRuntime::call_named(world, id, "add", &[]).unwrap();
        }
    });
    assert_eq!(requests, 0);
}

#[test]
fn an_explicit_value_skips_a_fallible_default_and_failed_initialization_cleans_up() {
    let source = r#"
        #[component]
        pub struct Target;

        #[component]
        #[requires(State)]
        pub struct Source;

        #[component]
        pub struct State(pub i32);
        impl Default for State {
            fn default() -> Self { panic!("called") }
        }

        #[compose(export)]
        pub fn panel() { ui! { View (id: "node") [Target] } }

        #[system]
        fn implicit(q: query!(Entity, Target), c: commands!()) {
            for (e, _) in q { c.insert(e, Source); }
        }

        #[system]
        fn explicit(q: query!(Entity, Target), c: commands!()) {
            for (e, _) in q { c.insert(e, State(98)); c.insert(e, Source); }
        }
    "#;
    let (mut app, id) = setup(source);
    let world = &mut app.world;
    let node = entity(world, "node");
    assert!(VmRuntime::call_named(world, id, "implicit", &[]).is_err());
    assert!(VmRuntime::local_component_fields(world, node, id, 2).is_none());
    VmRuntime::call_named(world, id, "explicit", &[]).unwrap();
    assert_eq!(
        VmRuntime::local_component_fields(world, node, id, 2).unwrap(),
        &[Val::i32(98)]
    );
}

#[test]
fn system_only_initializers_verify_without_granting_ownership_of_host_entities() {
    let module = packaged(
        r#"
        #[component]
        pub struct Target;
        #[component]
        #[requires(State)]
        pub struct Source;
        #[component]
        #[derive(Default)]
        pub struct State(pub i32);

        #[system]
        fn add(q: query!(Entity, Target), c: commands!()) {
            for (e, _) in q { c.insert(e, Source); }
        }
    "#,
    );
    let mut app = App::headless(40, 40);
    let node = app.spawn_root().id();
    let world = &mut app.world;
    let id = VmRuntime::instantiate_module(world, &module).unwrap();
    VmRuntime::call_named(world, id, "add", &[]).unwrap();
    // Enrolling a host entity in the query does not transfer ownership.
    VmRuntime::attach_local_component(world, id, node, 0).unwrap();
    assert!(matches!(
        VmRuntime::call_named(world, id, "add", &[]),
        Err(VmError::PermissionDenied)
    ));
    for ty in [1, 2] {
        assert!(VmRuntime::local_component_fields(world, node, id, ty).is_none());
    }
}
