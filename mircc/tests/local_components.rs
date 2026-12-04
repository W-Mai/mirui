use mircc::Compiler;
use mirui::app::App;
use mirui::types::Fixed;
use mirui::ui::{IdMap, despawn_subtree};
use mirvm::format::BlueprintOp;
use mirvm::runtime::{VmComponentIndex, VmFieldStorage, VmLocalComponents};
use mirvm::{Module, VmRuntime, val::Val};

#[test]
fn mounts_vm_local_components_with_inline_spilled_and_default_fields() {
    let source = r#"
        #[component]
        struct Tag;

        #[mirui::component]
        struct Speed(Fixed);

        #[component]
        struct Spin {
            speed: Fixed,
            active: bool,
        }

        #[component]
        struct Big {
            a: i32,
            b: i32,
            c: i32,
            d: i32,
            e: i32,
            f: Fixed,
        }

        #[model]
        struct Settings {
            count: i32,
        }

        #[compose(export)]
        fn panel(settings: model!(Settings), amount: prop!(i32)) {
            ui! {
                Column (id: "parent") [
                    Tag,
                ] {
                    View (id: "child") [
                        Speed(Fixed::from_int(3)),
                        Spin {
                            speed: Fixed::from_int(amount.get() + settings.count),
                            active: true,
                        },
                        Big {
                            a: 1,
                            b: 2,
                            c: 3,
                            d: 4,
                            e: amount.get() + 1,
                            f: Fixed::from_int(amount.get()),
                        },
                    ]
                    View (id: "defaults") [
                        Spin {},
                    ]
                }
            }
        }
    "#;
    let out = Compiler::new().compile_str(source).unwrap();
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
    assert_eq!(attachments.first(), Some(&(0, u16::MAX)));
    assert!(attachments.contains(&(2, u16::MAX)));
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
    assert_eq!(
        world.resource::<VmComponentIndex>().unwrap().count(id, 3),
        1
    );

    let ids = world.resource::<IdMap>().unwrap();
    let parent = ids.get("parent").unwrap();
    let child = ids.get("child").unwrap();
    let defaults = ids.get("defaults").unwrap();
    let locals = world.get::<VmLocalComponents>(child).unwrap();
    assert_eq!(
        locals.get(id, 1).unwrap().fields.as_slice(),
        &[Val::fixed(Fixed::from_int(3))]
    );
    assert_eq!(
        locals.get(id, 2).unwrap().fields.as_slice(),
        &[Val::fixed(Fixed::from_int(13)), Val::bool(true)]
    );
    let big = &locals.get(id, 3).unwrap().fields;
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
        world
            .get::<VmLocalComponents>(defaults)
            .unwrap()
            .get(id, 2)
            .unwrap()
            .fields,
        VmFieldStorage::Inline { len: 2, .. }
    ));

    let index = world.resource::<VmComponentIndex>().unwrap();
    assert_eq!(index.entities(id, 0), &[parent]);
    assert_eq!(index.count(id, 2), 2);
    assert_eq!(index.entities(id, 3), &[child]);
    assert!(world.despawn(defaults));
    assert_eq!(
        world
            .resource::<VmComponentIndex>()
            .unwrap()
            .entities(id, 2),
        &[child]
    );
    despawn_subtree(world, parent);
    for type_id in 0..4 {
        assert_eq!(
            world
                .resource::<VmComponentIndex>()
                .unwrap()
                .count(id, type_id),
            0
        );
    }
}

#[test]
fn rejects_non_scalar_fields_and_mismatched_initializers() {
    let bad_type = "#[component] struct Invalid { field: UnknownRustType }";
    let error = Compiler::new().compile_str(bad_type).err().unwrap();
    assert!(error.to_string().contains("unsupported field type"));
    let bad_initializer = r#"
        #[component]
        struct Count(i32);

        #[compose(export)]
        fn panel() {
            ui! {
                View () [
                    Count(true),
                ]
            }
        }
    "#;
    let error = Compiler::new().compile_str(bad_initializer).err().unwrap();
    assert!(error.to_string().contains("unexpected type"), "{error}");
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
                caption: Str,
                transition: Transition,
            }

            #[compose(export)]
            fn panel(target: prop!(Entity), count: prop!(i32)) {
                ui! {
                    View (id: "fields") [
                        Data {
                            mode: Some(Mode::Spinning),
                            target: target.get(),
                            caption: format_args!("count: {}", count.get()),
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
    let fields = world
        .get::<VmLocalComponents>(entity)
        .unwrap()
        .get(id, 0)
        .unwrap()
        .fields
        .as_slice();
    assert_eq!(fields[0].enum_discriminant(), Ok(1));
    assert_eq!(fields[1].as_entity(), Some(root));
    let text = fields[2].as_string_slot().unwrap();
    assert_eq!(
        world
            .resource::<VmRuntime>()
            .unwrap()
            .read_string_slot(text),
        Some("count: 12")
    );
    assert_eq!(fields[3].transition_spec().unwrap().duration_ms, 0);
}
