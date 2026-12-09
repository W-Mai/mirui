//! `#[model(change = C, watch(..))]` in dynamic modules: a returning
//! mutating method of the outermost transaction advances the revisions its
//! change selects, as a Model handle does.
#![cfg(feature = "std")]

use mirui::app::App;
use mirui::ecs::World;
use mirvm::error::VerifyError;
use mirvm::format::{
    CapabilityMask, FunctionFlags, FunctionSlots, Inst, ModelFieldSchema, ModelWatchSchema,
    ModuleBuilder, Op, VerifyLimits, WatchedMethod, verify_module,
};
use mirvm::num::{ArithOp, NumKind};
use mirvm::runtime::{FnId, ModuleId, VmRuntime};
use mirvm::{Module, Val};

const OBSERVED: u16 = ModelFieldSchema::FLAG_OBSERVED;

/// Functions of [`module`].
const SET: u16 = 1;
const NESTED: u16 = 2;
const PLAIN: u16 = 3;
const FALLIBLE: u16 = 4;

/// A Model `{ n, a_revision, b_revision }` whose change is a `u32` bit set,
/// watched as `a = 1, b = 2`.
fn builder() -> (ModuleBuilder, u16) {
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::MODELS);
    let model = b.add_model(
        "M",
        false,
        &[
            ("n", OBSERVED, Val::i32(0)),
            ("a_revision", OBSERVED, Val::word(0)),
            ("a_revision#1", OBSERVED, Val::word(0)),
            ("b_revision", OBSERVED, Val::word(0)),
            ("b_revision#1", OBSERVED, Val::word(0)),
        ],
    );
    // 0: the predicate: the change is its own mask.
    b.add_function(
        "M::__mirui_watch",
        FunctionFlags::NONE,
        1,
        1,
        2,
        vec![Inst::new(Op::LoadLocal, 0, 0), Inst::op(Op::ReturnVal)],
    );
    // 1: set(change) -> change, after `n += 1`.
    b.add_function(
        "M::set",
        FunctionFlags::NONE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::Arith, (ArithOp::Add as u8) << 4 | NumKind::I32 as u8, 0),
            Inst::new(Op::ModelStoreField, 0, 0),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::ModelCommit, 0, 0),
            Inst::op(Op::ReturnVal),
        ],
    );
    // 2: nested() -> 0, calling set(2) inside its own transaction.
    b.add_function(
        "M::nested",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![
            Inst::new(Op::PushSmallI32, 0, 2),
            Inst::new(Op::Call, 1, SET),
            Inst::op(Op::Pop),
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::new(Op::ModelCommit, 0, 0),
            Inst::op(Op::ReturnVal),
        ],
    );
    // 3: a free function calling set(1): set is the outermost transaction.
    b.add_function(
        "plain",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::Call, 1, SET),
            Inst::op(Op::ReturnVal),
        ],
    );
    // 4: fallible(tag, change) -> Result<u32, ()> in slot layout, after
    // `n += 1`.
    b.add_function_slots(
        "M::fallible",
        FunctionFlags::NONE,
        FunctionSlots {
            param_slots: 2,
            ret_slots: 2,
            local_slots: 2,
            max_stack: 4,
        },
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::Arith, (ArithOp::Add as u8) << 4 | NumKind::I32 as u8, 0),
            Inst::new(Op::ModelStoreField, 0, 0),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::ModelCommit, 0, Inst::COMMIT_RESULT),
            Inst::op(Op::Ret),
        ],
    );
    (b, model)
}

fn module() -> Module {
    let (mut b, model) = builder();
    let method = |function, result| WatchedMethod { function, result };
    b.add_model_watch(ModelWatchSchema {
        model,
        predicate: 0,
        revisions: vec![1, 3],
        methods: vec![
            method(SET, false),
            method(NESTED, false),
            method(FALLIBLE, true),
        ],
    });
    Module::from_mrvm(b.encode()).expect("valid module")
}

/// `n`, and how often its readers were notified.
fn n(world: &World, id: ModuleId) -> (i32, u32) {
    let rt = world.resource::<VmRuntime>().unwrap();
    let slot = rt
        .get_model_slot(rt.module_model_slots(id).unwrap()[0])
        .unwrap();
    (
        slot.fields[0].value.as_i32().unwrap(),
        slot.fields[0]
            .signal
            .as_ref()
            .expect("observed field signal")
            .get_untracked(),
    )
}

/// `(a, b)` revisions, and how often the readers of `a` were notified.
fn revisions(world: &World, id: ModuleId) -> (u64, u64, u32) {
    let rt = world.resource::<VmRuntime>().unwrap();
    let slot = rt
        .get_model_slot(rt.module_model_slots(id).unwrap()[0])
        .unwrap();
    let read = |field: usize| {
        u64::from(slot.fields[field].value.data)
            | (u64::from(slot.fields[field + 1].value.data) << 32)
    };
    (
        read(1),
        read(3),
        slot.fields[1]
            .signal
            .as_ref()
            .expect("observed field signal")
            .get_untracked(),
    )
}

#[test]
fn outermost_changes_advance_the_selected_revisions() {
    let mut app = App::headless(16, 16);
    let id = VmRuntime::instantiate_module(&mut app.world, &module()).unwrap();
    let call = |app: &mut App<_>, f: u16, args: &[Val]| {
        VmRuntime::call_slots(&mut app.world, id, FnId(f), args, &mut [Val::UNIT; 2]).unwrap();
    };
    assert_eq!(revisions(&app.world, id), (0, 0, 0));

    call(&mut app, SET, &[Val::u32(1)]);
    assert_eq!(revisions(&app.world, id), (1, 0, 1));
    call(&mut app, SET, &[Val::u32(3)]);
    assert_eq!(revisions(&app.world, id), (2, 1, 2));
    call(&mut app, SET, &[Val::u32(0)]);
    assert_eq!(revisions(&app.world, id), (2, 1, 2), "an empty change");

    // The inner call belongs to the outer transaction, whose change is empty.
    call(&mut app, NESTED, &[]);
    assert_eq!(revisions(&app.world, id), (2, 1, 2));
    // A caller that is not a method of the Model leaves set outermost.
    call(&mut app, PLAIN, &[]);
    assert_eq!(revisions(&app.world, id), (3, 1, 3));

    // `Err` publishes nothing, though its writes stay; `Ok` publishes its
    // fields and its change.
    let (before, notified) = n(&app.world, id);
    call(&mut app, FALLIBLE, &[Val::i32(1), Val::u32(1)]);
    assert_eq!(revisions(&app.world, id), (3, 1, 3));
    assert_eq!(n(&app.world, id), (before + 1, notified));
    call(&mut app, FALLIBLE, &[Val::i32(0), Val::u32(2)]);
    assert_eq!(revisions(&app.world, id), (3, 2, 3));
    assert_eq!(n(&app.world, id), (before + 2, notified + 1));
}

#[test]
fn verification_rejects_malformed_commit_immediates() {
    let commit = |ret_slots: u16, imm: u16| {
        let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::MODELS);
        b.add_model("M", false, &[("n", OBSERVED, Val::i32(0))]);
        let mut code = vec![Inst::new(Op::PushSmallI32, 0, 0)];
        code.extend([Inst::new(Op::ModelCommit, 0, imm), Inst::op(Op::Ret)]);
        if ret_slots == 0 {
            code.remove(0);
        }
        b.add_function_slots(
            "M::f",
            FunctionFlags::NONE,
            FunctionSlots {
                param_slots: 0,
                ret_slots,
                local_slots: 0,
                max_stack: 2,
            },
            code,
        );
        verify_module(&b.encode(), &VerifyLimits::default()).is_ok()
    };
    assert!(commit(1, Inst::COMMIT_RESULT));
    assert!(commit(0, 0));
    assert!(!commit(0, Inst::COMMIT_RESULT), "nothing is returned");
    assert!(!commit(1, 2), "an unknown immediate");
}

#[test]
fn verification_rejects_malformed_watch_entries() {
    let build = |predicate: u16, revision: u16| {
        let (mut b, model) = builder();
        b.add_model_watch(ModelWatchSchema {
            model,
            predicate,
            revisions: vec![revision],
            methods: vec![],
        });
        verify_module(&b.encode(), &VerifyLimits::default()).map(|_| ())
    };
    assert_eq!(build(0, 3), Ok(()));
    let invalid = Err(VerifyError::InvalidModelWatch { index: 0 });
    assert_eq!(build(9, 3), invalid, "no such predicate");
    assert_eq!(build(FALLIBLE, 3), invalid, "a predicate returns one slot");
    assert_eq!(build(0, 4), invalid, "a revision takes two entries");
}
