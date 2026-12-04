use mircc::Compiler;
use mirui::anim::{MotionPolicy, TransformState};
use mirui::app::App;
use mirui::ecs::{DeltaTimeMs, Entity, MonoClock};
use mirui::input::event::{focus::FocusState, scroll::ScrollOffset};
use mirui::types::{Dimension, Fixed};
use mirui::ui::state::{InteractionState, UserState};
use mirui::ui::widgets::{Text, TextContent, WidgetTransform};
use mirui::ui::{Children, Hidden, HitTarget, IdMap, OffscreenRender, Parent, Style};
use mirvm::exec::ExecContext;
use mirvm::runtime::VmLocalComponents;
use mirvm::{FnId, Module, Val, VmError, VmRuntime};

#[path = "../../tests/support/tracking_allocator.rs"]
mod tracking_allocator;

const SOURCE: &str = r#"
#[component]
struct Speed(Fixed);
#[component]
struct Mark;
#[component]
struct Spin { speed: Fixed, active: bool }
#[component]
struct Big(i32, i32, i32, i32, i32);

#[compose(export)]
fn panel() {
    ui! {
        Column (id: "group") {
            View (id: "moving", width: 4, height: 4, bg_color: Color::rgb(255, 0, 0)) [
                Speed(Fixed::ONE),
                Mark,
                Spin {
                    speed: Fixed::ONE,
                    active: false,
                },
                Big(1, 2, 3, 4, 5),
                HitTarget,
            ]
            View (id: "hidden", width: 4, height: 4) [
                Speed(Fixed::ONE),
                Mark,
                Hidden,
                HitTarget,
            ]
        }
    }
}

fn tick(
    q: query!(Entity, mut Speed, mut TransformState, optional UserState; with Mark; with HitTarget; without Hidden;),
    c: commands!(), dt: res!(DeltaTimeMs)
) -> u32 {
    for (e, mut speed, tr, opt) in &mut q {
        if let Some(_user) = opt { c.insert(e, UserState::Errored); }
        speed.0 += Fixed::from_int(dt.0 as i32);
        tr.tx += Fixed::ONE;
        c.insert(e, Spin { speed: speed.0, active: true });
        c.insert(e, Big(1, 2, 3, 4, 6));
        c.insert(e, Mark);
        c.insert(e, HitTarget);
    }
    q.len()
}

#[compose(export)]
fn probe(target: prop!(Entity)) {
    let width = if let Some(speed) = com!(target, Speed) { speed.0 } else { Fixed::ONE };
    ui! {
        View (id: "probe", width: ${ Dimension::Px(width) }, height: 2)
    }
}

fn style(q: query!(mut Style; with Mark; without Hidden;), rects: query!(ComputedRect)) -> Fixed {
    for s in q.iter_mut() {
        s.layout.left = Dimension::Px(Fixed::from_int(2));
        s.layout.row_gap = 1;
        s.layout.direction = FlexDirection::Column;
        s.border_width += Fixed::ONE;
        s.bg_color = Some(Color::rgb(255, 0, 0));
    }
    for rect in rects.iter() {
        if rect.0.w > Fixed::ZERO { return rect.0.w; }
    }
    Fixed::ZERO
}

fn access(e: Entity, q: query!(Entity, mut Speed; without Hidden;)) -> Fixed {
    if let Some((_, speed)) = q.get_mut(e) {
        speed.0 += Fixed::ONE;
    }
    if let Some((_, speed)) = q.get(e) { return speed.0; }
    Fixed::ZERO
}

fn cursor(q: query!(Entity, Speed)) -> u32 {
    let mut count = 0u32;
    for (_, &_) in q.iter() {
        count += 1;
        if count == 1 { continue; }
        break;
    }
    count + q.len()
}

fn resources(e: entity!(), dt: res!(DeltaTimeMs), root: res!(WidgetRoot),
    motion: res!(MotionPolicy), focus: res!(FocusState)) -> u32 {
    if root.0 != e && focus.focused == e && motion == MotionPolicy::Reduced { return dt.0; }
    0u32
}

fn inspect(e: Entity) -> Fixed {
    let value = com!(e, Speed);
    if let Some(speed) = value { return speed.0; }
    Fixed::ZERO
}

fn builtins(
    effects: query!(mut OffscreenRender),
    text: query!(mut Text),
    interaction: query!(InteractionState),
) -> bool {
    for fx in effects.iter_mut() { fx.opacity = 100; fx.scale += Fixed::ONE; }
    for t in text.iter_mut() { t.set_content("updated"); }
    for state in interaction { if state == InteractionState::Hovered { return true; } }
    false
}

fn optional(focus: res!(optional FocusState)) -> bool {
    if let Some(value) = focus { return value.focused.is_none(); }
    false
}

fn copy(e: Entity, src: Entity, amount: i32, q: query!(Text), c: commands!()) {
    if let Some(t) = q.get(src) {
        c.insert(e, Text::new(t.resolve(None).into_owned()));
    }
    c.insert(e, ScrollOffset { x: Fixed::from_int(amount), y: Fixed::ZERO });
    c.insert(e, WidgetTransform(Transform::translate(Fixed::from_int(amount), Fixed::ZERO)));
}

fn invalid_command(e: Entity, scale: Fixed, c: commands!()) {
    c.insert(e, Hidden);
    c.insert(e, OffscreenRender::with_scale(scale));
}

fn remove(e: Entity, c: commands!()) {
    c.remove::<HitTarget>(e);
    c.remove::<Spin>(e);
}

fn despawn(e: Entity, c: commands!()) { c.despawn(e); }
fn insert(e: Entity, c: commands!()) { c.insert(e, HitTarget); }
fn trap(e: Entity, other: Entity, zero: i32, c: commands!()) -> i32 {
    c.insert(e, Hidden);
    c.remove::<Spin>(e);
    c.despawn(other);
    1 / zero
}

fn update_local(q: query!(mut Big, mut Spin)) -> i32 {
    for (big, spin) in q.iter_mut() {
        big.4 += 1;
        spin.active = false;
        return big.4;
    }
    0
}

fn count_style(q: query!(Style)) -> u32 { q.len() }
fn empty(q: query!(Speed; with Hidden; without HitTarget;)) -> bool { q.is_empty() }
"#;

fn entity(world: &mirui::ecs::World, id: &str) -> Entity {
    world.resource::<IdMap>().unwrap().get(id).unwrap()
}

#[test]
fn executes_queries_and_commands_and_reuses_warmed_storage() {
    let out = Compiler::new().compile_str(SOURCE).unwrap();
    let module = Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut app = App::headless(32, 20);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    let id = VmRuntime::instantiate_module(&mut app.world, &module).unwrap();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).unwrap();
    let moving = entity(&app.world, "moving");
    let hidden = entity(&app.world, "hidden");
    let group = entity(&app.world, "group");
    app.world.insert(moving, TransformState::default());
    app.world.insert(moving, UserState::Disabled);
    app.world.insert_resource(DeltaTimeMs(2));
    app.world.insert_resource(MotionPolicy::Reduced);
    app.world.insert_resource(FocusState {
        focused: Some(moving),
    });
    let first_frame = app.snapshot().unwrap().unwrap();
    let before = first_frame.read_pixels().unwrap();
    assert_ne!(before.get_pixel(1, 1), before.get_pixel(4, 1));
    assert_eq!(before.get_pixel(4, 1), before.get_pixel(5, 1));
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "tick", &[]).unwrap(),
        Val::u32(1)
    );
    assert_eq!(
        app.world.get::<UserState>(moving),
        Some(&UserState::Errored)
    );
    assert_eq!(
        app.world.get::<TransformState>(moving).unwrap().tx,
        Fixed::ONE
    );
    assert_eq!(
        *app.world.get::<WidgetTransform>(moving).unwrap(),
        app.world.get::<TransformState>(moving).unwrap().compose()
    );
    let next_frame = app.snapshot().unwrap().unwrap();
    let after = next_frame.read_pixels().unwrap();
    assert_eq!(after.get_pixel(4, 1), after.get_pixel(3, 1));
    assert_ne!(after.get_pixel(4, 1), after.get_pixel(5, 1));

    // Only the module-owned three widgets are visible to a built-in query.
    let host = app.world.spawn(Style::default());
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "count_style", &[]).unwrap(),
        Val::u32(3)
    );
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "cursor", &[]).unwrap(),
        Val::u32(4)
    );
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "empty", &[]).unwrap(),
        Val::bool(true)
    );
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "access", &[Val::from_entity(moving)]).unwrap(),
        Val::fixed(Fixed::from_int(4))
    );
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "access", &[Val::from_entity(hidden)]).unwrap(),
        Val::fixed(Fixed::ZERO)
    );
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "inspect", &[Val::from_entity(moving)]).unwrap(),
        Val::fixed(Fixed::from_int(4))
    );
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "inspect", &[Val::from_entity(host)]).unwrap(),
        Val::fixed(Fixed::ZERO)
    );

    app.world.insert_resource(DeltaTimeMs(2));
    app.world.insert_resource(MotionPolicy::Reduced);
    app.world.insert_resource(FocusState {
        focused: Some(moving),
    });
    VmRuntime::mount(
        &mut app.world,
        root,
        id,
        "probe",
        &[Val::from_entity(moving)],
    )
    .unwrap();
    let probe = entity(&app.world, "probe");
    app.snapshot().unwrap();
    assert_eq!(
        app.world.get::<Style>(probe).unwrap().layout.width,
        Dimension::Px(Fixed::from_int(4))
    );

    app.world.insert_resource(FocusState {
        focused: Some(moving),
    });
    let idx = module.view().unwrap().find_function("resources").unwrap();
    assert_eq!(
        VmRuntime::exec_ecs_fn(
            &mut app.world,
            id,
            FnId(idx),
            &[],
            ExecContext {
                self_entity: Some(moving),
                ..ExecContext::default()
            },
        )
        .unwrap(),
        Val::u32(2)
    );

    app.world.insert_resource(FocusState::default());
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "optional", &[]).unwrap(),
        Val::bool(true)
    );
    app.world.remove_resource::<FocusState>();
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "optional", &[]).unwrap(),
        Val::bool(false)
    );

    VmRuntime::call_named(&mut app.world, id, "style", &[]).unwrap();
    let style = app.world.get::<Style>(moving).unwrap();
    assert_eq!(style.layout.left, Dimension::Px(Fixed::from_int(2)));
    assert_eq!(style.layout.row_gap, Dimension::Px(Fixed::ONE));
    assert_eq!(style.border_width, Fixed::ONE);
    assert_eq!(
        style.layout.direction,
        mirui::ui::layout::FlexDirection::Column
    );

    app.world.insert(moving, OffscreenRender::default());
    app.world.insert(moving, Text::new_bounded(64).unwrap());
    app.world.insert(moving, InteractionState::Hovered);
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "builtins", &[]).unwrap(),
        Val::bool(true)
    );
    assert_eq!(
        app.world.get::<OffscreenRender>(moving).unwrap().opacity,
        100
    );
    assert_eq!(
        app.world.get::<OffscreenRender>(moving).unwrap().scale,
        Fixed::from_int(2)
    );
    assert!(
        matches!(app.world.get::<Text>(moving).unwrap().content(), TextContent::Plain(s) if s == "updated")
    );

    for _ in 0..4 {
        VmRuntime::call_named(&mut app.world, id, "tick", &[]).unwrap();
    }
    let allocations = tracking_allocator::tracked_allocations(|| {
        for _ in 0..20 {
            VmRuntime::call_named(&mut app.world, id, "tick", &[]).unwrap();
        }
    });
    assert_eq!(allocations, 0);
    let copy_args = [
        Val::from_entity(group),
        Val::from_entity(moving),
        Val::i32(3),
    ];
    VmRuntime::call_named(&mut app.world, id, "copy", &copy_args).unwrap();
    assert!(
        matches!(app.world.get::<Text>(group).unwrap().content(), TextContent::Plain(s) if s == "updated")
    );
    assert_eq!(
        app.world.get::<ScrollOffset>(group).unwrap().x,
        Fixed::from_int(3)
    );
    assert_eq!(
        app.world.get::<WidgetTransform>(group).unwrap().0.tx,
        Fixed::from_int(3)
    );
    let invalid_args = [Val::from_entity(moving), Val::fixed(Fixed::ZERO)];
    assert!(matches!(
        VmRuntime::call_named(&mut app.world, id, "invalid_command", &invalid_args),
        Err(VmError::TypeMismatch)
    ));
    assert!(!app.world.has::<Hidden>(moving));
    let copy_allocations = tracking_allocator::tracked_allocations(|| {
        for index in 0..20 {
            let value = if index % 2 == 0 { "changed" } else { "updated" };
            app.world
                .get_mut::<Text>(moving)
                .unwrap()
                .try_set_str(value)
                .unwrap();
            VmRuntime::call_named(&mut app.world, id, "copy", &copy_args).unwrap();
        }
    });
    assert_eq!(copy_allocations, 0);

    let local = app.world.get::<VmLocalComponents>(moving).unwrap();
    assert_eq!(
        local.get(id, 2).unwrap().fields.as_slice()[1],
        Val::bool(true)
    );
    assert_eq!(local.get(id, 3).unwrap().fields.as_slice()[4], Val::i32(6));
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "update_local", &[]).unwrap(),
        Val::i32(7)
    );
    let local = app.world.get::<VmLocalComponents>(moving).unwrap();
    assert_eq!(
        local.get(id, 2).unwrap().fields.as_slice()[1],
        Val::bool(false)
    );

    let sibling_source = SOURCE
        .replace("\"probe\"", "\"sibling_probe\"")
        .replace("moving", "sibling_moving")
        .replace("hidden", "sibling_hidden")
        .replace("group", "sibling_group");
    let sibling_out = Compiler::new().compile_str(&sibling_source).unwrap();
    let sibling_module = Module::from_mrvm(sibling_out.mrvm_bytes).unwrap();
    let sibling = VmRuntime::instantiate_module(&mut app.world, &sibling_module).unwrap();
    VmRuntime::mount(&mut app.world, root, sibling, "panel", &[]).unwrap();
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "count_style", &[]).unwrap(),
        Val::u32(4)
    );
    for target in [root, host, entity(&app.world, "sibling_moving")] {
        for name in ["insert", "remove", "despawn"] {
            assert!(matches!(
                VmRuntime::call_named(&mut app.world, id, name, &[Val::from_entity(target)]),
                Err(VmError::PermissionDenied)
            ));
        }
    }

    let args = [
        Val::from_entity(moving),
        Val::from_entity(hidden),
        Val::i32(0),
    ];
    assert!(matches!(
        VmRuntime::call_named(&mut app.world, id, "trap", &args),
        Err(VmError::DivisionByZero)
    ));
    assert!(app.world.is_alive(hidden));
    assert!(!app.world.has::<Hidden>(moving));
    assert!(
        app.world
            .get::<VmLocalComponents>(moving)
            .unwrap()
            .get(id, 2)
            .is_some()
    );

    VmRuntime::call_named(&mut app.world, id, "remove", &[Val::from_entity(moving)]).unwrap();
    assert!(!app.world.has::<HitTarget>(moving));
    assert!(
        app.world
            .get::<VmLocalComponents>(moving)
            .unwrap()
            .get(id, 2)
            .is_none()
    );
    app.world.insert(host, Parent(group));
    app.world.get_mut::<Children>(group).unwrap().0.push(host);
    assert!(matches!(
        VmRuntime::call_named(&mut app.world, id, "despawn", &[Val::from_entity(group)]),
        Err(VmError::PermissionDenied)
    ));
    assert!(app.world.is_alive(host));
    app.world
        .get_mut::<Children>(group)
        .unwrap()
        .0
        .retain(|child| *child != host);
    app.world.remove::<Parent>(host);
    VmRuntime::call_named(&mut app.world, id, "despawn", &[Val::from_entity(group)]).unwrap();
    assert!(!app.world.is_alive(moving));
    assert!(!app.world.is_alive(hidden));
}

#[test]
fn rejects_conflicting_and_read_only_access() {
    for (source, error) in [
        (
            "fn bad(a: query!(mut Style), b: query!(Style)) {}",
            "conflicting query access",
        ),
        (
            "fn bad(a: query!(Style)) { for s in a.iter() { s.border_width = Fixed::ONE; } }",
            "immutable",
        ),
        (
            "fn bad(a: query!(mut ComputedRect)) { for r in a.iter_mut() { r.0.x = Fixed::ONE; } }",
            "immutable",
        ),
        (
            "fn bad(c: commands!(), e: Entity) { c.remove::<Children>(e); }",
            "only accepts",
        ),
    ] {
        let result = Compiler::new().compile_str(source).err().unwrap();
        assert!(result.to_string().contains(error), "{result}");
    }
}

#[test]
fn stages_extension_enchants_and_rechecks_animated_retirement_ownership() {
    use mirui::ecs::Component;
    use mirui_schema::enchant::EnchantArgDesc;
    use mirui_schema::extension::{EXTENSION_ID_BASE, ExtensionEnchantDesc, ExtensionSchema};
    use mirui_schema::prop::PropValueKind;

    struct ExtensionTag(u32);
    impl Component for ExtensionTag {}

    static EXTENSION: ExtensionSchema = ExtensionSchema {
        namespace: "ecs-test",
        version: 1,
        widgets: &[],
        enchants: &[ExtensionEnchantDesc {
            local_id: 0,
            name: "ExtensionTag",
            args: &[EnchantArgDesc {
                name: "value",
                kind: PropValueKind::U32,
                optional: false,
            }],
            supports_id_ref: false,
            run_before_props: false,
        }],
    };
    let source = r#"
        const EXIT: Presence = Transition::tween(100, &ease::LINEAR).slide_px(2, 0);

        #[compose(export)]
        fn panel() {
            ui! {
                View (id: "retiring", frame: (10, 10), exit: EXIT)
            }
        }

        fn insert(e: Entity, value: u32, c: commands!()) {
            c.insert(e, ExtensionTag(value));
        }

        fn retire(e: Entity, c: commands!()) { c.despawn(e); }
    "#;
    let result = Compiler::new()
        .with_extension(&EXTENSION)
        .compile_str(source)
        .unwrap();
    let module = Module::from_mrvm(result.mrvm_bytes).unwrap();
    let mut app = App::headless(32, 20);
    app.with_default_widgets().with_default_systems();
    app.world.insert_resource(MonoClock::manual(0));
    app.add_plugin(
        mirvm::ModuleResourcesPlugin::new()
            .with_extension(&EXTENSION)
            .with_enchant(EXTENSION_ID_BASE, |world, entity, args, _, _, _| {
                world.insert(entity, ExtensionTag(args[0].as_u32()?));
                Ok(())
            }),
    );
    let root = app.spawn_root().id();
    let module_id = VmRuntime::instantiate_module(&mut app.world, &module).unwrap();
    VmRuntime::mount(&mut app.world, root, module_id, "panel", &[]).unwrap();
    let retiring = entity(&app.world, "retiring");
    VmRuntime::call_named(
        &mut app.world,
        module_id,
        "insert",
        &[Val::from_entity(retiring), Val::u32(7)],
    )
    .unwrap();
    assert_eq!(app.world.get::<ExtensionTag>(retiring).unwrap().0, 7);

    app.snapshot().unwrap();
    VmRuntime::call_named(
        &mut app.world,
        module_id,
        "retire",
        &[Val::from_entity(retiring)],
    )
    .unwrap();
    assert!(mirui::anim::is_exiting(&app.world, retiring));

    // The host adds a new child while the previously owned subtree is animating out.
    let host_child = app.world.spawn((Style::default(), Parent(retiring)));
    app.world
        .get_mut::<Children>(retiring)
        .unwrap()
        .0
        .push(host_child);
    for _ in 0..10 {
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(20);
        app.step();
    }
    assert!(!mirui::anim::is_exiting(&app.world, retiring));
    assert!(app.world.is_alive(retiring));
    assert!(app.world.is_alive(host_child));
}
