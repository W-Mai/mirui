#![cfg(feature = "std")]
//! A typed animated signal (`BindAnimatedSignal` with a kind): the
//! transition crosses as a native `Transition` argument does, the value in
//! its described layout, and `ReadAnimatedSignal` with that kind reads the
//! moving value back in the same layout.

use std::cell::Cell;
use std::rc::Rc;

use mirui::api::{ApiType, NativeApi};
use mirui::app::App;
use mirui::ecs::MonoClock;
use mirui::types::Color;
use mirui_schema::api::CallableRef;
use mirui_schema::prop::PropertyEffectRole;
use mirvm::format::{
    AnimatedKind, BlueprintOp, CapabilityMask, ExportKind, FunctionFlags, FunctionSlots, Inst,
    ModuleBuilder, Op,
};
use mirvm::runtime::VmRuntime;

mod ext {
    use std::cell::Cell;

    use mirui::anim::{Transition, ease};
    use mirui::core::reactive::Signal;
    use mirui::types::Color;

    thread_local! {
        pub static LEVEL: Signal<i32> = Signal::new(0);
        pub static SEEN: Cell<Option<Color>> = const { Cell::new(None) };
    }

    /// A 100 ms linear tween.
    #[mirui::native(namespace = "animtest", path = "")]
    pub fn tween() -> Transition {
        Transition::tween(100, &ease::LINEAR)
    }

    /// The red level the test sets, tracked.
    #[mirui::native(namespace = "animtest", path = "")]
    pub fn level() -> i32 {
        LEVEL.with(|level| level.get())
    }

    /// A red of `level`.
    #[mirui::native(namespace = "animtest", path = "")]
    pub fn red(level: i32) -> Color {
        Color::rgb(level.clamp(0, 255) as u8, 0, 0)
    }

    /// Record what the animated signal reads.
    #[mirui::native(namespace = "animtest", path = "")]
    pub fn record(color: Color) {
        SEEN.with(|seen| seen.set(Some(color)));
    }

    mirui::native_manifest! {
        pub AnimTest;
        namespace = "animtest";
        version = 1;
        fns: [tween, level, red, record];
    }
}

const TRANSITION: u16 = AnimatedKind::TRANSITION_SLOTS;
const COLOR: u16 = <Color as ApiType>::SLOTS as u16;

/// A compose whose root binds a red animated signal, and a native prop that
/// records each read of it, as `read_kind`; `kind` and `value_ret` pick
/// the form.
fn module(kind: u8, value_ret: u16, read_kind: u8) -> Vec<u8> {
    let mut b = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::HOST_WRITE));
    let mirui_desc = mirui::api::Mirui::description();
    let mirui_dep = b.add_native_dependency("mirui", mirui_desc.version, mirui_desc.fingerprint);
    let col_spawn_id = mirui_desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::WidgetSpawn(w) if w.name == "Column" => Some(id),
            _ => None,
        })
        .unwrap();
    let spawn_col_imp = b.add_native_import(mirui_dep, col_spawn_id, 1, 1);
    let spawn_col_fn = b.add_function(
        "spawn_column",
        FunctionFlags::NONE,
        1,
        1,
        2,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, spawn_col_imp),
            Inst::op(Op::ReturnVal),
        ],
    );
    let dep = b.add_native_dependency("animtest", 1, ext::AnimTest::description().fingerprint);
    let tween = b.add_native_import(dep, 0, 0, TRANSITION);
    let level = b.add_native_import(dep, 1, 0, 1);
    let red = b.add_native_import(dep, 2, 1, COLOR);
    let record = b.add_native_import(dep, 3, COLOR, 0);
    let effect = FunctionFlags(FunctionFlags::EFFECT.0 | FunctionFlags::SCOPED_STRINGS.0);
    let slots = |param_slots, ret_slots| FunctionSlots {
        param_slots,
        ret_slots,
        local_slots: param_slots,
        max_stack: 8,
    };
    let transition_fn = b.add_function_slots(
        "transition",
        effect,
        slots(0, TRANSITION),
        vec![Inst::new(Op::NativeCall, 0, tween), Inst::op(Op::Ret)],
    );
    let value_fn = b.add_function_slots(
        "value",
        effect,
        slots(0, value_ret),
        vec![
            Inst::new(Op::NativeCall, 0, level),
            Inst::new(Op::NativeCall, 0, red),
            Inst::op(Op::Ret),
        ],
    );
    let observe_fn = b.add_function_slots(
        "observe",
        effect,
        slots(2, 0),
        vec![
            Inst::new(Op::ReadAnimatedSignal, 0, u16::from(read_kind)),
            Inst::new(Op::NativeCall, 0, record),
            Inst::op(Op::Ret),
        ],
    );
    let bp = b.add_blueprint(vec![
        BlueprintOp::SpawnNative {
            fn_idx: spawn_col_fn,
        },
        BlueprintOp::BindAnimatedSignal {
            arg_idx: 0,
            transition_fn,
            value_fn,
            kind,
        },
        BlueprintOp::BindNativeProp {
            fn_idx: observe_fn,
            role: PropertyEffectRole::Ordinary,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);
    let compose_fn = b.add_function(
        "scene",
        FunctionFlags::COMPOSE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, bp),
            Inst::op(Op::ReturnVal),
        ],
    );
    b.add_export(ExportKind::Compose, "scene", compose_fn, 0);
    b.encode_mirx().expect("encode")
}

fn seen() -> u8 {
    ext::SEEN.with(Cell::get).expect("a read").r
}

#[test]
fn a_typed_color_moves_by_a_native_transition() {
    let bytes: Rc<[u8]> = Rc::from(module(
        AnimatedKind::Color as u8,
        COLOR,
        AnimatedKind::Color as u8,
    ));
    let module = mirvm::Module::from_mirx(bytes).expect("verify");
    let mut app = App::headless(64, 64);
    app.with_default_systems()
        .add_resource(MonoClock::manual(0));
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ext::AnimTest>().unwrap());
    let root = app.spawn_root().id();
    let id = VmRuntime::instantiate_module(&mut app.world, &module).expect("load");
    ext::LEVEL.with(|level| level.set(0));
    VmRuntime::mount(&mut app.world, root, id, "scene", &[]).expect("mount");
    app.step();
    assert_eq!(seen(), 0);

    ext::LEVEL.with(|level| level.set(200));
    let tick = |app: &mut App<_, _>, ms| {
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(ms);
        app.step();
    };
    tick(&mut app, 0);
    tick(&mut app, 50);
    let midway = seen();
    assert!(midway > 0 && midway < 200, "{midway}");
    tick(&mut app, 60);
    tick(&mut app, 16);
    assert_eq!(seen(), 200);
}

#[test]
fn typed_forms_are_checked_at_load() {
    // The value function must return the kind's slots.
    let bytes: Rc<[u8]> = Rc::from(module(
        AnimatedKind::Color as u8,
        COLOR + 1,
        AnimatedKind::Color as u8,
    ));
    assert!(mirvm::Module::from_mirx(bytes).is_err());
    // An unknown kind (including legacy kind 0).
    let bytes: Rc<[u8]> = Rc::from(module(0, COLOR, AnimatedKind::Color as u8));
    assert!(mirvm::Module::from_mirx(bytes).is_err());
    let bytes: Rc<[u8]> = Rc::from(module(7, COLOR, AnimatedKind::Color as u8));
    assert!(mirvm::Module::from_mirx(bytes).is_err());
}

#[test]
fn reading_another_kind_than_bound_records_nothing() {
    let bytes: Rc<[u8]> = Rc::from(module(
        AnimatedKind::Color as u8,
        COLOR,
        AnimatedKind::Dimension as u8,
    ));
    let module = mirvm::Module::from_mirx(bytes).expect("verify");
    let mut app = App::headless(64, 64);
    app.with_default_systems()
        .add_resource(MonoClock::manual(0));
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ext::AnimTest>().unwrap());
    let root = app.spawn_root().id();
    let id = VmRuntime::instantiate_module(&mut app.world, &module).expect("load");
    ext::SEEN.with(|seen| seen.set(None));
    // The read fails as a type mismatch inside the effect, so nothing is
    // recorded.
    let _ = VmRuntime::mount(&mut app.world, root, id, "scene", &[]);
    app.step();
    assert_eq!(ext::SEEN.with(Cell::get), None);
}
