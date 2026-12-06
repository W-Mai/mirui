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
#[component]
struct Out { count: u32, flag: bool, value: Fixed, number: i32 }
#[component]
struct Copied;
#[component]
struct Doomed;

#[compose(export)]
fn panel() {
    ui! {
        Column (id: "group") [
            Out { count: 0, flag: false, value: Fixed::ZERO, number: 0 },
            Copied,
        ] {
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
                Doomed,
            ]
        } on Tap(resources::callback())
    }
}

#[system]
fn tick(
    q: query!(Entity, mut Speed, mut TransformState, optional UserState; with Mark; with HitTarget; without Hidden;),
    c: commands!(), dt: res!(DeltaTimeMs), out: query!(mut Out)
) {
    let mut matched = 0u32;
    for (e, mut speed, tr, opt) in q {
        matched += 1;
        if let Some(_user) = opt { c.insert(e, UserState::Errored); }
        speed.0 += Fixed::from_int(dt.0 as i32);
        tr.tx += Fixed::ONE;
        c.insert(e, Spin { speed: speed.0, active: true });
        c.insert(e, Big(1, 2, 3, 4, 6));
        c.insert(e, Mark);
        c.insert(e, HitTarget);
    }
    for o in out { o.count = matched; }
}

#[compose(export)]
fn probe(target: prop!(Entity)) {
    let width = if let Some(speed) = com!(target.get(), Speed) { speed.0 } else { Fixed::ONE };
    ui! {
        View (id: "probe", width: ${ Dimension::Px(width) }, height: 2)
    }
}

#[system]
fn style(q: query!(mut Style; with Mark; without Hidden;), rects: query!(ComputedRect), out: query!(mut Out)) {
    for s in q {
        s.layout.left = Dimension::Px(Fixed::from_int(2));
        s.layout.row_gap = 1;
        s.layout.direction = FlexDirection::Column;
        s.border_width += Fixed::ONE;
        s.bg_color = Some(Color::rgb(255, 0, 0));
    }
    for rect in rects {
        if rect.0.w > Fixed::ZERO {
            for o in out { o.value = rect.0.w; }
            return;
        }
    }
}

#[system]
fn access(focus: res!(FocusState), q: query!(Entity, mut Speed; without Hidden;), out: query!(mut Out)) {
    let mut seen = Fixed::ZERO;
    if let Some(e) = focus.focused {
        if let Some((_, speed)) = q.get(e) {
            speed.0 += Fixed::ONE;
        }
        if let Some((_, speed)) = q.get(e) { seen = speed.0; }
    }
    for o in out { o.value = seen; }
}

#[system]
fn cursor(q: query!(Entity, Speed), all: query!(Speed), out: query!(mut Out)) {
    let mut count = 0u32;
    for (_, &_) in q {
        count += 1;
        if count == 1 { continue; }
        break;
    }
    for _ in all { count += 1; }
    for o in out { o.count = count; }
}

#[event]
fn resources(e: entity!(), dt: res!(DeltaTimeMs), root: res!(WidgetRoot),
    motion: res!(MotionPolicy), focus: res!(FocusState), out: query!(mut Out)) {
    let mut seen = 0u32;
    if root.0 != e && focus.focused == e && motion == MotionPolicy::Reduced { seen = dt.0; }
    for o in out { o.count = seen; }
}

#[system]
fn builtins(
    effects: query!(mut OffscreenRender),
    text: query!(mut Text),
    interaction: query!(InteractionState),
    out: query!(mut Out),
) {
    for fx in effects { fx.opacity = 100; fx.scale += Fixed::ONE; }
    for t in text { t.set_content("updated"); }
    let mut hovered = false;
    for state in interaction { if state == InteractionState::Hovered { hovered = true; } }
    for o in out { o.flag = hovered; }
}

#[system]
fn optional(focus: res!(optional FocusState), out: query!(mut Out)) {
    let mut unfocused = false;
    if let Some(value) = focus { unfocused = value.focused.is_none(); }
    for o in out { o.flag = unfocused; }
}

#[system]
fn copy(focus: res!(FocusState), targets: query!(Entity; with Copied;), q: query!(Text), c: commands!()) {
    if let Some(src) = focus.focused {
        for (e,) in targets {
            if let Some(t) = q.get(src) {
                c.insert(e, Text::new(t.resolve(None).into_owned()));
            }
            c.insert(e, ScrollOffset { x: Fixed::from_int(3), y: Fixed::ZERO });
            c.insert(e, WidgetTransform(Transform::translate(Fixed::from_int(3), Fixed::ZERO)));
        }
    }
}

#[system]
fn invalid_command(focus: res!(FocusState), c: commands!()) {
    if let Some(e) = focus.focused {
        c.insert(e, Hidden);
        c.insert(e, OffscreenRender::with_scale(Fixed::ZERO));
    }
}

#[system]
fn remove(focus: res!(FocusState), c: commands!()) {
    if let Some(e) = focus.focused {
        c.remove::<HitTarget>(e);
        c.remove::<Spin>(e);
    }
}

#[system]
fn despawn(focus: res!(FocusState), c: commands!()) {
    if let Some(e) = focus.focused { c.despawn(e); }
}

#[system]
fn insert(focus: res!(FocusState), c: commands!()) {
    if let Some(e) = focus.focused { c.insert(e, HitTarget); }
}

#[system]
fn trap(focus: res!(FocusState), others: query!(Entity; with Doomed;), dt: res!(DeltaTimeMs),
    c: commands!(), out: query!(mut Out)) {
    if let Some(e) = focus.focused {
        c.insert(e, Hidden);
        c.remove::<Spin>(e);
        for (other,) in others { c.despawn(other); }
        let result = 1u32 / dt.0;
        for o in out { o.count = result; }
    }
}

#[system]
fn update_local(q: query!(mut Big, mut Spin), out: query!(mut Out)) {
    for (big, spin) in q {
        big.4 += 1;
        spin.active = false;
        for o in out { o.number = big.4; }
        return;
    }
}

#[system]
fn count_style(q: query!(Style), out: query!(mut Out)) {
    for o in out {
        o.count = 0;
        for _ in q { o.count += 1; }
    }
}

#[system]
fn empty(q: query!(Speed; with Hidden; without HitTarget;), out: query!(mut Out)) {
    let mut none = true;
    for _ in q { none = false; }
    for o in out { o.flag = none; }
}
"#;

fn entity(world: &mirui::ecs::World, id: &str) -> Entity {
    world.resource::<IdMap>().unwrap().get(id).unwrap()
}

/// Run a system once and read what it left in the `Out` component of `sink`.
fn run(world: &mut mirui::ecs::World, id: mirvm::ModuleId, sink: Entity, name: &str) -> [Val; 4] {
    VmRuntime::call_named(world, id, name, &[]).unwrap();
    let local = world.get::<VmLocalComponents>(sink).unwrap();
    let fields = local.get(id, 4).unwrap().fields.as_slice();
    [fields[0], fields[1], fields[2], fields[3]]
}

fn focus(world: &mut mirui::ecs::World, target: Entity) {
    world.insert_resource(FocusState {
        focused: Some(target),
    });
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
    assert_eq!(run(&mut app.world, id, group, "tick")[0], Val::u32(1));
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
        run(&mut app.world, id, group, "count_style")[0],
        Val::u32(3)
    );
    assert_eq!(run(&mut app.world, id, group, "cursor")[0], Val::u32(4));
    assert_eq!(run(&mut app.world, id, group, "empty")[1], Val::bool(true));
    focus(&mut app.world, moving);
    assert_eq!(
        run(&mut app.world, id, group, "access")[2],
        Val::fixed(Fixed::from_int(4))
    );
    focus(&mut app.world, hidden);
    assert_eq!(
        run(&mut app.world, id, group, "access")[2],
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
    // Event callbacks compile under a numbered symbol per binding.
    let view = module.view().unwrap();
    let idx = (0..64)
        .find_map(|n| view.find_function(&format!("__mirvm_resources_{n}")))
        .unwrap();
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
    .unwrap();

    assert_eq!(
        app.world
            .get::<VmLocalComponents>(group)
            .unwrap()
            .get(id, 4)
            .unwrap()
            .fields
            .as_slice()[0],
        Val::u32(2)
    );

    app.world.insert_resource(FocusState::default());
    assert_eq!(
        run(&mut app.world, id, group, "optional")[1],
        Val::bool(true)
    );
    app.world.remove_resource::<FocusState>();
    assert_eq!(
        run(&mut app.world, id, group, "optional")[1],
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
        run(&mut app.world, id, group, "builtins")[1],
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
    focus(&mut app.world, moving);
    VmRuntime::call_named(&mut app.world, id, "copy", &[]).unwrap();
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
    assert!(matches!(
        VmRuntime::call_named(&mut app.world, id, "invalid_command", &[]),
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
            VmRuntime::call_named(&mut app.world, id, "copy", &[]).unwrap();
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
        run(&mut app.world, id, group, "update_local")[3],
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
        run(&mut app.world, id, group, "count_style")[0],
        Val::u32(4)
    );
    for target in [root, host, entity(&app.world, "sibling_moving")] {
        for name in ["insert", "remove", "despawn"] {
            focus(&mut app.world, target);
            assert!(matches!(
                VmRuntime::call_named(&mut app.world, id, name, &[]),
                Err(VmError::PermissionDenied)
            ));
        }
    }

    focus(&mut app.world, moving);
    app.world.insert_resource(DeltaTimeMs(0));
    assert!(matches!(
        VmRuntime::call_named(&mut app.world, id, "trap", &[]),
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

    VmRuntime::call_named(&mut app.world, id, "remove", &[]).unwrap();
    assert!(!app.world.has::<HitTarget>(moving));
    assert!(
        app.world
            .get::<VmLocalComponents>(moving)
            .unwrap()
            .get(id, 2)
            .is_none()
    );
    focus(&mut app.world, group);
    app.world.insert(host, Parent(group));
    app.world.get_mut::<Children>(group).unwrap().0.push(host);
    assert!(matches!(
        VmRuntime::call_named(&mut app.world, id, "despawn", &[]),
        Err(VmError::PermissionDenied)
    ));
    assert!(app.world.is_alive(host));
    app.world
        .get_mut::<Children>(group)
        .unwrap()
        .0
        .retain(|child| *child != host);
    app.world.remove::<Parent>(host);
    VmRuntime::call_named(&mut app.world, id, "despawn", &[]).unwrap();
    assert!(!app.world.is_alive(moving));
    assert!(!app.world.is_alive(hidden));
}

#[test]
fn rejects_conflicting_and_read_only_access() {
    for (source, error) in [
        (
            "#[system] fn bad(a: query!(mut Style), b: query!(Style)) {}",
            "conflicting query access",
        ),
        (
            "#[system] fn bad(a: query!(Style)) { for s in a { s.border_width = Fixed::ONE; } }",
            "immutable",
        ),
        (
            "#[system] fn bad(a: query!(mut ComputedRect)) { for r in a { r.0.x = Fixed::ONE; } }",
            "immutable",
        ),
        (
            "#[system] fn bad(c: commands!(), f: res!(FocusState)) { if let Some(e) = f.focused { c.remove::<Children>(e); } }",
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

        #[system]
        fn insert(f: res!(FocusState), c: commands!()) {
            if let Some(e) = f.focused { c.insert(e, ExtensionTag(7u32)); }
        }

        #[system]
        fn retire(f: res!(FocusState), c: commands!()) {
            if let Some(e) = f.focused { c.despawn(e); }
        }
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
    focus(&mut app.world, retiring);
    VmRuntime::call_named(&mut app.world, module_id, "insert", &[]).unwrap();
    assert_eq!(app.world.get::<ExtensionTag>(retiring).unwrap().0, 7);

    app.snapshot().unwrap();
    focus(&mut app.world, retiring);
    VmRuntime::call_named(&mut app.world, module_id, "retire", &[]).unwrap();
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

/// A described component's staged native insert from typed code is checked
/// like the module's own commands: on an entity the module does not own it
/// fails with `PermissionDenied` and nothing lands.
#[test]
fn typed_native_insert_checks_ownership() {
    const TYPED: &str = r#"
        #[compose(export)]
        fn panel() {
            ui! {
                Column (id: "own") {}
            }
        }

        #[system]
        fn insert(focus: res!(FocusState), c: commands!()) {
            if let Some(e) = focus.focused { c.insert(e, HitTarget); }
        }
    "#;
    let out = Compiler::new()
        .with_new_pipeline()
        .compile_str(TYPED)
        .unwrap();
    let module = Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut app = App::headless(32, 32);
    let root = app.spawn_root().id();
    let id = VmRuntime::instantiate_module(&mut app.world, &module).unwrap();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).unwrap();
    let host = app.world.spawn(Style::default());
    for target in [root, host] {
        focus(&mut app.world, target);
        assert!(matches!(
            VmRuntime::call_named(&mut app.world, id, "insert", &[]),
            Err(VmError::PermissionDenied)
        ));
        assert!(!app.world.has::<HitTarget>(target));
    }
    let own = entity(&app.world, "own");
    focus(&mut app.world, own);
    VmRuntime::call_named(&mut app.world, id, "insert", &[]).unwrap();
    assert!(app.world.has::<HitTarget>(own));
}
