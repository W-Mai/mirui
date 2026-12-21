//! Required data in module-authored widgets and bracket attachments.
use crate::support;
use mircc::Compiler;
use mirui::app::App;
use mirui::input::event::scroll::{ScrollConfig, ScrollOffset};
use mirvm::{Module, Val, VmRuntime};
use support::{entity, mount};

#[test]
fn local_requirements_share_one_default_and_keep_explicit_values_in_either_order() {
    let source = r#"
        #[component(requires(Branch, State))]
        #[derive(Default)]
        pub struct RootTag;

        #[component(requires(State, RootTag))]
        #[derive(Default)]
        pub struct Branch;

        #[component]
        pub struct State(pub i32);
        impl Default for State {
            fn default() -> Self { Self(42) }
        }

        #[compose(export)]
        pub fn panel() {
            ui! {
                Column () {
                    View (id: "implicit") [RootTag]
                    View (id: "first") [State(11), RootTag]
                    View (id: "last") [RootTag, State(13)]
                    View (id: "other") [Branch]
                }
            }
        }
    "#;
    let out = Compiler::new()
        .compile_str(source)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut app = App::headless(120, 80);
    let root = app.spawn_root().id();
    let world = &mut app.world;
    let id = VmRuntime::instantiate_module(world, &module).unwrap();
    VmRuntime::mount(world, root, id, "panel", &[]).unwrap();
    for (name, n) in [("implicit", 42), ("first", 11), ("last", 13), ("other", 42)] {
        let node = entity(world, name);
        for ty in 0..2 {
            assert!(
                VmRuntime::local_component_fields(world, node, id, ty).is_some(),
                "{name} type {ty}"
            );
        }
        assert_eq!(
            VmRuntime::local_component_fields(world, node, id, 2).unwrap(),
            &[Val::i32(n)]
        );
    }
}

#[test]
fn local_components_can_require_native_defaults_with_their_own_host_requirements() {
    let app = mount(
        r#"
        #[component(requires(ScrollConfig))]
        pub struct Panel;

        #[compose(export)]
        pub fn panel() {
            ui! {
                Column () {
                    View (id: "implicit") [Panel, DropShadow::new(id("container"))]
                    View (id: "first") [ScrollConfig { elastic: false, ..Default::default() }, Panel]
                    View (id: "last") [Panel, ScrollConfig { elastic: false, ..Default::default() }]
                    Scroll (id: "container") [Panel] {}
                }
            }
        }
    "#,
    );
    for name in ["implicit", "first", "last", "container"] {
        let node = entity(&app.world, name);
        assert!(app.world.has::<ScrollOffset>(node), "{name}");
        assert_eq!(
            app.world.get::<ScrollConfig>(node).unwrap().elastic,
            name == "implicit",
            "{name}"
        );
    }
}

#[test]
fn invalid_requirements_are_diagnosed_even_without_a_mount() {
    for (decl, message) in [
        (
            "#[component(requires())] pub struct Source;",
            "at least one",
        ),
        (
            "#[component(requires(Source))] pub struct Source;",
            "cannot require itself",
        ),
        (
            "#[component(requires(Tag, Tag))] pub struct Source;",
            "duplicate required component",
        ),
        ("#[component(requires(Tag))] pub struct Source;", "Default"),
        (
            "#[component(requires(i32))] pub struct Source;",
            "is not a component",
        ),
        (
            "#[component(requires(Tag), requires(Tag))] pub struct Source;",
            "duplicate component requirements",
        ),
    ] {
        let source = format!(
            "#[component] pub struct Tag;\n{decl}\n#[compose(export)] pub fn panel() {{ ui! {{ View () }} }}"
        );
        let error = Compiler::new()
            .compile_str(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {decl}"));
        assert!(error.to_string().contains(message), "{decl}: {error}");
    }
}

#[test]
fn explicit_native_data_does_not_add_query_or_default_imports() {
    fn profile(
        attr: &str,
    ) -> (
        mirvm::format::CapabilityMask,
        Vec<mirvm::format::NativeImport>,
    ) {
        let source = r#"
            @attr
            pub struct Policy;

            #[compose(export)]
            pub fn panel() {
                ui! { View () [Policy, ScrollConfig::default()] }
            }
        "#
        .replace("@attr", attr);
        let out = Compiler::new().compile_str(&source).unwrap();
        let module = Module::from_mrvm(out.mrvm_bytes).unwrap();
        let view = module.view().unwrap();
        (
            view.capabilities,
            (0..view.native_import_count())
                .map(|i| view.get_native_import(i).unwrap())
                .collect(),
        )
    }
    assert_eq!(
        profile("#[component(requires(ScrollConfig))]"),
        profile("#[component]")
    );
}

#[test]
fn a_primary_widget_resolves_its_dependencies_in_the_declaration_module() {
    let app = mount(
        r#"
        mod panels {
            use mirui::prelude::*;

            #[component(requires(ScrollConfig))]
            #[derive(Default)]
            pub struct Policy;

            #[component(requires(Policy))]
            #[derive(Default)]
            pub struct Panel { #[property] pub count: i32 }
        }
        use panels::Panel;
        #[compose(export)]
        pub fn panel() {
            ui! { Panel (id: "primary", count: 3) }
        }
    "#,
    );
    let node = entity(&app.world, "primary");
    assert!(app.world.has::<ScrollConfig>(node));
    assert!(app.world.has::<ScrollOffset>(node));
}
