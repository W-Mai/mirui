use mircc::Compiler;
use mirui::app::App;
use mirui::types::Fixed;
use mirui::ui::{IdMap, despawn_subtree};
use mirvm::format::BlueprintOp;
use mirvm::runtime::{VmFieldStorage, local_component, local_component_entities};
use mirvm::{Module, VmRuntime, val::Val};

// The modules' sources compile as native modules too.
#[path = "../fixtures/local_components.rs"]
#[allow(dead_code)]
mod native;

const SOURCE: &str = include_str!("../fixtures/local_components.rs");

#[test]
fn mounts_vm_local_components_with_inline_spilled_and_default_fields() {
    let out = Compiler::new().compile_str(SOURCE).unwrap();
    let module = Module::from_mrvm(out.mrvm_bytes).unwrap();
    let view = module.view().unwrap();
    assert_eq!(view.component_count(), 4);
    let attachments = view
        .blueprint_stream(0)
        .unwrap()
        .filter_map(|op| match op.unwrap() {
            BlueprintOp::AttachLocalComponent {
                type_id,
                init_fn_idx,
            } => Some((type_id, init_fn_idx)),
            _ => None,
        })
        .collect::<Vec<_>>();
    // Each `[..]` entry attaches its component in order, the second
    // `Spin` included.
    assert_eq!(
        attachments.iter().map(|(t, _)| *t).collect::<Vec<_>>(),
        [0, 1, 2, 3, 2]
    );
    let mut app = App::headless(100, 100);
    let root = app.spawn_root().id();
    let world = &mut app.world;
    let id = VmRuntime::instantiate_module(world, &module).unwrap();
    let runtime = world.resource_mut::<VmRuntime>().unwrap();
    let settings = runtime.find_model_slot(id, "Settings").unwrap();
    runtime
        .get_model_slot_mut(settings)
        .unwrap()
        .store(0, Val::i32(4))
        .unwrap();
    VmRuntime::mount(world, root, id, "panel", &[Val::i32(9)]).unwrap();

    let retired = world.resource::<IdMap>().unwrap().get("child").unwrap();
    VmRuntime::reload_module(world, id, &module).unwrap();
    assert!(!world.is_alive(retired));
    assert_eq!(
        world.resource::<VmRuntime>().unwrap().module_revision(id),
        Some(2)
    );
    assert_eq!(local_component_entities(world, id, 3).len(), 1);

    let ids = world.resource::<IdMap>().unwrap();
    let parent = ids.get("parent").unwrap();
    let child = ids.get("child").unwrap();
    let defaults = ids.get("defaults").unwrap();
    assert_eq!(
        VmRuntime::local_component_fields(world, child, id, 1).unwrap(),
        &[Val::fixed(Fixed::from_int(3))]
    );
    assert_eq!(
        VmRuntime::local_component_fields(world, child, id, 2).unwrap(),
        &[Val::fixed(Fixed::from_int(13)), Val::bool(true)]
    );
    let big = &local_component(world, child, id, 3).unwrap().fields;
    assert!(matches!(big, VmFieldStorage::Spilled(_)));
    assert_eq!(
        big.as_slice(),
        &[
            Val::i32(1),
            Val::i32(2),
            Val::i32(3),
            Val::i32(4),
            Val::i32(10),
            Val::fixed(Fixed::from_int(9))
        ]
    );
    assert!(matches!(
        local_component(world, defaults, id, 2).unwrap().fields,
        VmFieldStorage::Inline { len: 2, .. }
    ));

    assert_eq!(local_component_entities(world, id, 0), &[parent]);
    assert_eq!(local_component_entities(world, id, 2).len(), 2);
    assert_eq!(local_component_entities(world, id, 3), &[child]);
    assert!(world.despawn(defaults));
    assert_eq!(local_component_entities(world, id, 2), &[child]);
    despawn_subtree(world, parent);
    for type_id in 0..4 {
        assert_eq!(local_component_entities(world, id, type_id).len(), 0);
    }
}

#[test]
fn rejects_unknown_field_types_and_mismatched_initializers() {
    // Both are errors native code reports with the same meaning.
    let typed = Compiler::new();
    let bad_type = "#[component] struct Invalid { field: UnknownRustType }";
    let error = typed.compile_str(bad_type).err().unwrap();
    assert!(
        error
            .to_string()
            .contains("cannot find type `UnknownRustType` in this scope"),
        "{error}"
    );
    let bad_initializer = r#"
        #[component]
        struct Count(i32);

        #[compose(export)]
        fn panel() -> Entity {
            ui! {
                View () [
                    Count(true),
                ]
            }
        }
    "#;
    let error = typed.compile_str(bad_initializer).err().unwrap();
    assert!(
        error
            .to_string()
            .contains("mismatched types: expected `i32`, found `bool`"),
        "{error}"
    );
}

#[test]
fn initializes_option_enum_entity_transition_and_transient_text() {
    let source = r#"
        mod state {
            enum Mode {
                Idle,
                Spinning,
            }

            #[component]
            struct Data {
                mode: Option<Mode>,
                target: Entity,
                caption: String,
                transition: Transition,
            }

            #[compose(export)]
            fn panel(target: prop!(Entity), count: prop!(i32)) {
                ui! {
                    View (id: "fields") [
                        Data {
                            mode: Some(Mode::Spinning),
                            target: target.get(),
                            caption: format!("count: {}", count.get()),
                            transition: Transition::immediate(),
                        },
                    ]
                }
            }
        }
    "#;
    let out = Compiler::new().compile_str(source).unwrap();
    let module = Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut app = App::headless(100, 100);
    let root = app.spawn_root().id();
    let world = &mut app.world;
    let id = VmRuntime::instantiate_module(world, &module).unwrap();
    VmRuntime::mount(
        world,
        root,
        id,
        "state::panel",
        &[Val::from_entity(root), Val::i32(12)],
    )
    .unwrap();
    let entity = world.resource::<IdMap>().unwrap().get("fields").unwrap();
    let fields = VmRuntime::local_component_fields(world, entity, id, 0).unwrap();
    // `mode: Option<Mode>` is stored as plain slots `[Some(1), Spinning(1)]`.
    assert_eq!(fields[0], Val::u32(1));
    assert_eq!(fields[1], Val::u32(1));
    assert_eq!(fields[2].as_entity(), Some(root));
    let text = fields[3].as_string_slot().unwrap();
    assert_eq!(
        world
            .resource::<VmRuntime>()
            .unwrap()
            .read_string_slot(text),
        Some("count: 12")
    );
    // `transition: Transition::immediate()` is stored in consecutive plain slots.
    assert!(fields.len() > 4);
}
