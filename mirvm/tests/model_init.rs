//! Model initialisers: each new instance runs its `init_fn` once, with the
//! instance selected, before anything observes it.
#![cfg(feature = "std")]

use mirui::app::App;
use mirui::ecs::World;
use mirvm::error::VmError;
use mirvm::format::{
    CapabilityMask, FunctionFlags, FunctionSlots, Inst, ModelFieldSchema, ModuleBuilder, Op,
};
use mirvm::model::ModelSlotId;
use mirvm::num::{ArithOp, NumKind};
use mirvm::runtime::{FnId, ModuleId, VmRuntime};
use mirvm::{Module, Val};

const OBSERVED: u16 = ModelFieldSchema::FLAG_OBSERVED;

/// `init` writes `value` into field 0 of module model `selector`.
fn store_init(b: &mut ModuleBuilder, name: &str, selector: u8, value: u16) -> u16 {
    b.add_function_slots(
        name,
        FunctionFlags::NONE,
        FunctionSlots {
            param_slots: 0,
            ret_slots: 0,
            local_slots: 0,
            max_stack: 2,
        },
        vec![
            Inst::new(Op::PushSmallI32, 0, value),
            Inst::new(Op::ModelStoreField, selector, 0),
            Inst::op(Op::Return),
        ],
    )
}

/// Models `A { n = 1 }` with an initialiser writing 7, `B { n = 2 }` without
/// one, and with `with_c`, `C { n = 3 }` whose initialiser writes 30. Function
/// 0 increments `A.n`.
fn module(with_c: bool) -> Module {
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::MODELS);
    let a = b.add_model("A", false, &[("n", OBSERVED, Val::i32(1))]);
    b.add_model("B", false, &[("n", OBSERVED, Val::i32(2))]);
    b.add_function(
        "bump",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::Arith, (ArithOp::Add as u8) << 4 | NumKind::I32 as u8, 0),
            Inst::new(Op::ModelStoreField, 0, 0),
            Inst::new(Op::ModelCommit, 0, 0),
            Inst::op(Op::Return),
        ],
    );
    let init_a = store_init(&mut b, "A::init", 0, 7);
    b.set_model_init(a, init_a);
    if with_c {
        let c = b.add_model("C", false, &[("n", OBSERVED, Val::i32(3))]);
        let init_c = store_init(&mut b, "C::init", 2, 30);
        b.set_model_init(c, init_c);
    }
    Module::from_mrvm(b.encode()).expect("valid module")
}

fn slots(world: &World, id: ModuleId) -> Vec<ModelSlotId> {
    let rt = world.resource::<VmRuntime>().unwrap();
    rt.module_model_slots(id).unwrap().to_vec()
}

/// Field 0 of `slot` and how often its observers were notified.
fn field(world: &World, slot: ModelSlotId) -> (Val, u32) {
    let rt = world.resource::<VmRuntime>().unwrap();
    let field = &rt.get_model_slot(slot).unwrap().fields[0];
    (
        field.value,
        field
            .signal
            .as_ref()
            .map_or(0, mirui::prelude::Signal::get_untracked),
    )
}

#[test]
fn initialisers_write_first_values_without_notifying() {
    let mut app = App::headless(64, 64);
    let id = VmRuntime::instantiate_module(&mut app.world, &module(false)).unwrap();
    let [a, b] = slots(&app.world, id)[..] else {
        panic!("two models")
    };
    assert_eq!(field(&app.world, a), (Val::i32(7), 0));
    assert_eq!(
        field(&app.world, b),
        (Val::i32(2), 0),
        "no initialiser keeps defaults"
    );

    // The initialiser's writes are not pending: the next commit notifies only
    // its own change.
    VmRuntime::call(&mut app.world, id, FnId(0), &[]).unwrap();
    assert_eq!(field(&app.world, a), (Val::i32(8), 1));
}

#[test]
fn hot_reload_initialises_only_new_instances() {
    let mut app = App::headless(64, 64);
    let id = VmRuntime::instantiate_module(&mut app.world, &module(false)).unwrap();
    VmRuntime::call(&mut app.world, id, FnId(0), &[]).unwrap();

    VmRuntime::reload_module(&mut app.world, id, &module(true)).unwrap();
    let [a, _, c] = slots(&app.world, id)[..] else {
        panic!("three models")
    };
    assert_eq!(
        field(&app.world, a).0,
        Val::i32(8),
        "migrated instances keep values"
    );
    assert_eq!(field(&app.world, c), (Val::i32(30), 0));
}

/// `with_c` as in [`module`], but `C`'s initialiser traps.
fn trapping(with_a: bool) -> Module {
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::MODELS);
    if with_a {
        b.add_model("A", false, &[("n", OBSERVED, Val::i32(1))]);
        b.add_model("B", false, &[("n", OBSERVED, Val::i32(2))]);
    }
    let model = b.add_model("C", false, &[("n", 0, Val::i32(0))]);
    let init = b.add_function_slots(
        "C::init",
        FunctionFlags::NONE,
        FunctionSlots {
            param_slots: 0,
            ret_slots: 0,
            local_slots: 0,
            max_stack: 1,
        },
        vec![Inst::new(Op::Trap, 0, 1)],
    );
    b.set_model_init(model, init);
    Module::from_mrvm(b.encode()).unwrap()
}

fn trapped_in(error: VmError, function: u16) {
    match error {
        VmError::Trap(info) => assert_eq!(info.function, function),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_trapping_initialiser_fails_the_load() {
    let mut app = App::headless(64, 64);
    let error = VmRuntime::instantiate_module(&mut app.world, &trapping(false)).unwrap_err();
    trapped_in(error, 0);
    let rt = app.world.resource::<VmRuntime>().unwrap();
    assert!(rt.module_model_slots(ModuleId(0)).is_none());
}

#[test]
fn a_trapping_initialiser_rolls_the_reload_back() {
    let mut app = App::headless(64, 64);
    let id = VmRuntime::instantiate_module(&mut app.world, &module(false)).unwrap();
    VmRuntime::call(&mut app.world, id, FnId(0), &[]).unwrap();
    let before = slots(&app.world, id);

    let error = VmRuntime::reload_module(&mut app.world, id, &trapping(true)).unwrap_err();
    trapped_in(error, 0);
    assert_eq!(slots(&app.world, id), before);
    assert_eq!(field(&app.world, before[0]).0, Val::i32(8));
    VmRuntime::call(&mut app.world, id, FnId(0), &[]).unwrap();
    assert_eq!(
        field(&app.world, before[0]).0,
        Val::i32(9),
        "the old module keeps running"
    );
}

/// `A { n = 1, m = 0 }` whose initialiser writes `n = 7, m = 9`, or traps.
fn with_new_field(traps: bool) -> Module {
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::MODELS);
    let a = b.add_model(
        "A",
        false,
        &[("n", OBSERVED, Val::i32(1)), ("m", OBSERVED, Val::i32(0))],
    );
    let code = if traps {
        vec![Inst::new(Op::Trap, 0, 1)]
    } else {
        vec![
            Inst::new(Op::PushSmallI32, 0, 7),
            Inst::new(Op::ModelStoreField, 0, 0),
            Inst::new(Op::PushSmallI32, 0, 9),
            Inst::new(Op::ModelStoreField, 0, 1),
            Inst::op(Op::Return),
        ]
    };
    let init = b.add_function_slots(
        "A::init",
        FunctionFlags::NONE,
        FunctionSlots {
            param_slots: 0,
            ret_slots: 0,
            local_slots: 0,
            max_stack: 2,
        },
        code,
    );
    b.set_model_init(a, init);
    Module::from_mrvm(b.encode()).unwrap()
}

/// Field `index` of `slot`.
fn field_at(world: &World, slot: ModelSlotId, index: usize) -> (Val, u32) {
    let rt = world.resource::<VmRuntime>().unwrap();
    let field = &rt.get_model_slot(slot).unwrap().fields[index];
    (
        field.value,
        field
            .signal
            .as_ref()
            .map_or(0, mirui::prelude::Signal::get_untracked),
    )
}

#[test]
fn hot_reload_initialises_the_fields_it_adds() {
    let mut app = App::headless(64, 64);
    let id = VmRuntime::instantiate_module(&mut app.world, &module(false)).unwrap();
    VmRuntime::call(&mut app.world, id, FnId(0), &[]).unwrap();
    let a = slots(&app.world, id)[0];

    let error = VmRuntime::reload_module(&mut app.world, id, &with_new_field(true)).unwrap_err();
    trapped_in(error, 0);
    assert_eq!(field(&app.world, a), (Val::i32(8), 1), "rolled back");
    let rt = app.world.resource::<VmRuntime>().unwrap();
    assert_eq!(rt.get_model_slot(a).unwrap().fields.len(), 1);

    VmRuntime::reload_module(&mut app.world, id, &with_new_field(false)).unwrap();
    assert_eq!(slots(&app.world, id)[0], a);
    assert_eq!(field_at(&app.world, a, 0), (Val::i32(8), 1), "kept");
    assert_eq!(
        field_at(&app.world, a, 1),
        (Val::i32(9), 0),
        "from the initialiser"
    );
}

#[test]
fn activation_can_reject_a_valid_reload_after_inspecting_the_new_revision() {
    let mut app = App::headless(64, 64);
    let id = VmRuntime::instantiate_module_with_namespace(
        &mut app.world,
        &module(false),
        Some("counter"),
    )
    .unwrap();
    VmRuntime::call(&mut app.world, id, FnId(0), &[]).unwrap();
    let before = slots(&app.world, id);
    for _ in 0..8 {
        let err = VmRuntime::activate_reload(&mut app, id, &module(true), |app| {
            assert_eq!(slots(&app.world, id).len(), 3);
            assert_eq!(
                app.world
                    .resource::<VmRuntime>()
                    .unwrap()
                    .module_revision(id),
                Some(2)
            );
            VmRuntime::call(&mut app.world, id, FnId(0), &[])?;
            assert_eq!(
                VmRuntime::reload_module(&mut app.world, id, &module(false)),
                Err(VmError::Reentrancy)
            );
            assert!(!VmRuntime::unload(&mut app.world, id));
            Err::<(), _>(VmError::DivisionByZero)
        })
        .unwrap_err();
        assert_eq!(err, VmError::DivisionByZero);
        assert_eq!(before, slots(&app.world, id));
        assert_eq!(field(&app.world, before[0]).0, Val::i32(8));
        let rt = app.world.resource::<VmRuntime>().unwrap();
        assert_eq!(rt.module_revision(id), Some(1));
        assert_eq!(rt.module_namespace(id), Some("counter"));
    }
    let answer =
        VmRuntime::activate_reload(&mut app, id, &module(true), |_| Ok::<_, VmError>(42)).unwrap();
    assert_eq!(answer, 42);
    assert_eq!(slots(&app.world, id).len(), 3);
    let rt = app.world.resource::<VmRuntime>().unwrap();
    assert_eq!(rt.module_revision(id), Some(2));
    assert_eq!(rt.module_namespace(id), Some("counter"));
    assert!(VmRuntime::unload(&mut app.world, id));
}
