//! Slot-based value model: multi-slot calls, typed numeric instructions,
//! references, constant data, indexing, switch tables, native calls, traps
//! and scoped strings.

use std::rc::Rc;

use mirui::app::App;
use mirui::ecs::World;
use mirvm::error::{TrapCode, VerifyError, VmError};
use mirvm::format::{
    FunctionFlags, FunctionSlots, Inst, ModelFieldSchema, ModuleBuilder, Op, VerifyLimits,
    verify_module,
};
use mirvm::native::Trap;
use mirvm::num::{ArithOp, CmpOp, NumKind};
use mirvm::runtime::{FnId, VmLimits, VmRuntime};
use mirvm::val::Val;

use mirui_test_support::alloc_track::tracked_allocations_with as count_allocs;

const fn arith(op: ArithOp, kind: NumKind) -> Inst {
    Inst::new(Op::Arith, (op as u8) << 4 | kind as u8, 0)
}

const fn cmp(op: CmpOp, kind: NumKind) -> Inst {
    Inst::new(Op::Cmp, (op as u8) << 4 | kind as u8, 0)
}

const fn cast(from: NumKind, to: NumKind) -> Inst {
    Inst::new(Op::Cast, (from as u8) << 4 | to as u8, 0)
}

const fn slots(
    param_slots: u16,
    ret_slots: u16,
    local_slots: u16,
    max_stack: u16,
) -> FunctionSlots {
    FunctionSlots {
        param_slots,
        ret_slots,
        local_slots,
        max_stack,
    }
}

fn word_pair(value: u64) -> [Val; 2] {
    [Val::word(value as u32), Val::word((value >> 32) as u32)]
}

fn read_u64(out: &[Val]) -> u64 {
    u64::from(out[0].data) | (u64::from(out[1].data) << 32)
}

macro_rules! load {
    ($builder:expr) => {{
        let mut app = App::headless(64, 64);
        app.world.insert_resource(VmRuntime::new());
        let id = VmRuntime::load_mrvm(&mut app.world, Rc::from($builder.encode())).expect("load");
        (app, id)
    }};
}

fn call(
    world: &mut World,
    module: mirvm::ModuleId,
    f: u16,
    args: &[Val],
    out: &mut [Val],
) -> Result<usize, VmError> {
    VmRuntime::call_slots(world, module, FnId(f), args, out)
}

fn trap_code(error: VmError) -> TrapCode {
    match error {
        VmError::Trap(info) => info.code,
        other => panic!("expected a trap, got {other:?}"),
    }
}

#[test]
fn sixty_four_bit_values_cross_calls_as_two_slots() {
    let mut b = ModuleBuilder::new();
    let one = b.add_const_data(&word_pair(1));
    // fn bump(x: u64) -> u64 { x.wrapping_add(1) }
    let bump = b.add_function_slots(
        "bump",
        FunctionFlags::NONE,
        slots(2, 2, 2, 4),
        vec![
            Inst::new(Op::LoadSlots, 2, 0),
            Inst::new(Op::ConstLoad, 2, one),
            arith(ArithOp::Add, NumKind::U64),
            Inst::op(Op::Ret),
        ],
    );
    // fn twice(x: u64) -> u64 { bump(bump(x)) }
    let twice = b.add_function_slots(
        "twice",
        FunctionFlags::NONE,
        slots(2, 2, 2, 2),
        vec![
            Inst::new(Op::LoadSlots, 2, 0),
            Inst::new(Op::CallN, 0, bump),
            Inst::new(Op::CallN, 0, bump),
            Inst::op(Op::Ret),
        ],
    );
    let (mut app, module) = load!(b);
    let mut out = [Val::UNIT; 2];
    for value in [
        0u64,
        u64::MAX,
        u64::MAX - 1,
        0xffff_ffff,
        0x1234_5678_ffff_ffff,
    ] {
        assert_eq!(
            call(&mut app.world, module, twice, &word_pair(value), &mut out),
            Ok(2)
        );
        assert_eq!(read_u64(&out), value.wrapping_add(2), "{value:#x}");
    }
}

#[test]
fn typed_arithmetic_and_casts_match_native() {
    let mut b = ModuleBuilder::new();
    let big = b.add_const_data(&[Val::f32(300.5)]);
    let nan = b.add_const_data(&[Val::f32(f32::NAN)]);
    // fn wrap_i8() -> i8 { 127i8.wrapping_add(1) }
    let wrap_i8 = b.add_function_slots(
        "wrap_i8",
        FunctionFlags::NONE,
        slots(0, 1, 0, 2),
        vec![
            Inst::new(Op::PushSmallI32, 0, 127),
            Inst::new(Op::PushSmallI32, 0, 1),
            arith(ArithOp::Add, NumKind::I8),
            Inst::op(Op::Ret),
        ],
    );
    // fn saturate() -> (u8, i32, u32) { (300.5f32 as u8, f32::NAN as i32, -1i8 as u32) }
    let saturate = b.add_function_slots(
        "saturate",
        FunctionFlags::NONE,
        slots(0, 3, 0, 3),
        vec![
            Inst::new(Op::ConstLoad, 1, big),
            cast(NumKind::F32, NumKind::U8),
            Inst::new(Op::ConstLoad, 1, nan),
            cast(NumKind::F32, NumKind::I32),
            Inst::new(Op::PushSmallI32, 0, (-1i16) as u16),
            cast(NumKind::I8, NumKind::U32),
            Inst::op(Op::Ret),
        ],
    );
    // fn less(a: i64, b: i64) -> bool
    let less = b.add_function_slots(
        "less",
        FunctionFlags::NONE,
        slots(4, 1, 4, 4),
        vec![
            Inst::new(Op::LoadSlots, 4, 0),
            cmp(CmpOp::Lt, NumKind::I64),
            Inst::op(Op::Ret),
        ],
    );
    let (mut app, module) = load!(b);
    let mut out = [Val::UNIT; 3];
    call(&mut app.world, module, wrap_i8, &[], &mut out).unwrap();
    assert_eq!(out[0], Val::i32(i32::from(127i8.wrapping_add(1))));
    call(&mut app.world, module, saturate, &[], &mut out).unwrap();
    assert_eq!(out, [Val::u32(255), Val::i32(0), Val::u32(u32::MAX)]);
    let args = |a: i64, b: i64| {
        let [a0, a1] = word_pair(a as u64);
        let [b0, b1] = word_pair(b as u64);
        [a0, a1, b0, b1]
    };
    call(&mut app.world, module, less, &args(-1, 0), &mut out).unwrap();
    assert_eq!(out[0], Val::bool(true));
    call(
        &mut app.world,
        module,
        less,
        &args(i64::MAX, i64::MIN),
        &mut out,
    )
    .unwrap();
    assert_eq!(out[0], Val::bool(false));
}

#[test]
fn division_by_zero_traps_with_location() {
    let mut b = ModuleBuilder::new();
    let f = b.add_function_slots(
        "div",
        FunctionFlags::NONE,
        slots(2, 1, 2, 2),
        vec![
            Inst::new(Op::LoadSlots, 2, 0),
            arith(ArithOp::Div, NumKind::I32),
            Inst::op(Op::Ret),
        ],
    );
    let (mut app, module) = load!(b);
    let mut out = [Val::UNIT; 1];
    call(
        &mut app.world,
        module,
        f,
        &[Val::i32(-9), Val::i32(2)],
        &mut out,
    )
    .unwrap();
    assert_eq!(out[0], Val::i32(-4));
    let error = call(
        &mut app.world,
        module,
        f,
        &[Val::i32(1), Val::i32(0)],
        &mut out,
    )
    .unwrap_err();
    let VmError::Trap(info) = error else {
        panic!("{error:?}")
    };
    assert_eq!(info.code, TrapCode::DivideByZero);
    assert_eq!((info.module, info.function, info.pc), (module.0, f, 1));
    let rt = app.world.resource::<VmRuntime>().unwrap();
    assert_eq!(rt.last_trap().as_ref(), Some(info.as_ref()));
    let rt = app.world.resource_mut::<VmRuntime>().unwrap();
    assert_eq!(rt.take_last_trap(), Some(*info));
    assert_eq!(rt.last_trap(), None);
    let error = call(
        &mut app.world,
        module,
        f,
        &[Val::i32(i32::MIN), Val::i32(-1)],
        &mut out,
    );
    assert_eq!(trap_code(error.unwrap_err()), TrapCode::Overflow);
}

#[test]
fn references_reach_caller_locals_and_constant_tables() {
    let mut b = ModuleBuilder::new();
    let table = b.add_const_data(&[Val::i32(10), Val::i32(20), Val::i32(30)]);
    // fn inc(r: &mut i32) { *r += 1 }
    let inc = b.add_function_slots(
        "inc",
        FunctionFlags::NONE,
        slots(1, 0, 1, 3),
        vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::RefLoad, 1, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
            arith(ArithOp::Add, NumKind::I32),
            Inst::new(Op::RefStore, 1, 0),
            Inst::op(Op::Ret),
        ],
    );
    // fn run(i: usize) -> i32 { let mut x = TABLE[i]; inc(&mut x); x }
    let run = b.add_function_slots(
        "run",
        FunctionFlags::NONE,
        slots(1, 1, 2, 3),
        vec![
            Inst::new(Op::ConstRef, 0, table),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::IndexRef, 1, 3),
            Inst::new(Op::RefLoad, 1, 0),
            Inst::new(Op::StoreSlots, 1, 1),
            Inst::new(Op::LocalRef, 0, 1),
            Inst::new(Op::CallN, 0, inc),
            Inst::new(Op::LoadSlots, 1, 1),
            Inst::op(Op::Ret),
        ],
    );
    let (mut app, module) = load!(b);
    let mut out = [Val::UNIT; 1];
    for (index, expected) in [(0, 11), (1, 21), (2, 31)] {
        call(&mut app.world, module, run, &[Val::u32(index)], &mut out).unwrap();
        assert_eq!(out[0], Val::i32(expected));
    }
    let error = call(&mut app.world, module, run, &[Val::u32(3)], &mut out).unwrap_err();
    assert_eq!(trap_code(error), TrapCode::OutOfBounds { index: 3, len: 3 });
}

#[test]
fn constant_data_is_read_only_through_references() {
    let mut b = ModuleBuilder::new();
    let table = b.add_const_data(&[Val::i32(1)]);
    let f = b.add_function_slots(
        "poke",
        FunctionFlags::NONE,
        slots(0, 0, 0, 2),
        vec![
            Inst::new(Op::ConstRef, 0, table),
            Inst::new(Op::PushSmallI32, 0, 5),
            Inst::new(Op::RefStore, 1, 0),
            Inst::op(Op::Ret),
        ],
    );
    let (mut app, module) = load!(b);
    let error = call(&mut app.world, module, f, &[], &mut []).unwrap_err();
    assert_eq!(trap_code(error), TrapCode::BadReference);
}

#[test]
fn switch_tables_and_function_pointers() {
    let mut b = ModuleBuilder::new();
    let double = b.add_function_slots(
        "double",
        FunctionFlags::NONE,
        slots(1, 1, 1, 2),
        vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::LoadSlots, 1, 0),
            arith(ArithOp::Add, NumKind::I32),
            Inst::op(Op::Ret),
        ],
    );
    // fn pick(tag: u32) -> i32 { match tag { 0 => 100, 1 => double(21), _ => -1 } }
    let pick = b.add_function_slots(
        "pick",
        FunctionFlags::NONE,
        slots(1, 1, 1, 2),
        vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::Switch, 0, 2),
            Inst::new(Op::CaseTarget, 0, 5),
            Inst::new(Op::CaseTarget, 0, 7),
            Inst::new(Op::CaseTarget, 0, 11),
            Inst::new(Op::PushSmallI32, 0, 100),
            Inst::op(Op::Ret),
            Inst::new(Op::PushFn, 0, double),
            Inst::new(Op::PushSmallI32, 0, 21),
            Inst::new(Op::CallIndirect, 1, 1),
            Inst::op(Op::Ret),
            Inst::new(Op::PushSmallI32, 0, (-1i16) as u16),
            Inst::op(Op::Ret),
        ],
    );
    for predecode_instructions in [0, 16, 17] {
        let mut app = App::headless(64, 64);
        app.world
            .insert_resource(VmRuntime::new().with_vm_limits(VmLimits {
                predecode_instructions,
                ..VmLimits::desktop()
            }));
        let module = VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode())).unwrap();
        let mut out = [Val::UNIT; 1];
        for (tag, expected) in [(0, 100), (1, 42), (2, -1), (99, -1)] {
            call(&mut app.world, module, pick, &[Val::u32(tag)], &mut out).unwrap();
            assert_eq!(out[0], Val::i32(expected), "tag {tag}");
        }
        // Only the selected instructions consume fuel. The switch table is data.
        app.world.resource_mut::<VmRuntime>().unwrap().fuel_budget = 4;
        call(&mut app.world, module, pick, &[Val::u32(0)], &mut out).unwrap();
        app.world.resource_mut::<VmRuntime>().unwrap().fuel_budget = 3;
        let err = call(&mut app.world, module, pick, &[Val::u32(0)], &mut out).unwrap_err();
        assert_eq!(err, VmError::OutOfFuel);
        let err = call(&mut app.world, module, pick, &[Val::bool(false)], &mut out).unwrap_err();
        let VmError::Trap(trap) = err else {
            panic!("{err:?}")
        };
        assert_eq!(trap.pc, 1);
        assert_eq!(trap.code, TrapCode::BadOperand);
    }
}

#[test]
fn indirect_call_checks_the_signature() {
    let mut b = ModuleBuilder::new();
    let unit = b.add_function_slots(
        "unit",
        FunctionFlags::NONE,
        slots(0, 0, 0, 0),
        vec![Inst::op(Op::Ret)],
    );
    let f = b.add_function_slots(
        "wrong",
        FunctionFlags::NONE,
        slots(0, 1, 0, 2),
        vec![
            Inst::new(Op::PushFn, 0, unit),
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::CallIndirect, 1, 1),
            Inst::op(Op::Ret),
        ],
    );
    let (mut app, module) = load!(b);
    let error = call(&mut app.world, module, f, &[], &mut [Val::UNIT]).unwrap_err();
    assert_eq!(trap_code(error), TrapCode::BadOperand);
}

mod ext {
    use mirui::native;

    #[native]
    pub fn sum3(a: i32, b: i32, c: i32) -> (i32, bool) {
        let total = a.wrapping_add(b).wrapping_add(c);
        (total, total > 0)
    }

    #[native]
    pub fn shout(text: &str) -> String {
        text.to_uppercase()
    }

    #[native]
    pub fn halve(x: f32) -> f32 {
        x / 2.0
    }

    mirui::native_manifest! {
        pub VmTest;
        namespace = "vmtest";
        version = 3;
        fns: [sum3, shout, halve];
    }
}

fn native_module(fingerprint: u64) -> (ModuleBuilder, [u16; 3]) {
    let mut b = ModuleBuilder::new();
    let dep = b.add_native_dependency("vmtest", 3, fingerprint);
    let sum = b.add_native_import(dep, 0, 3, 2);
    let shout = b.add_native_import(dep, 1, 1, 1);
    let halve = b.add_native_import(dep, 2, 1, 1);
    let text = {
        let s = b.add_str("quiet");
        b.add_const(Val::const_str(s))
    };
    let f_sum = b.add_function_slots(
        "sum",
        FunctionFlags::NONE,
        slots(0, 2, 0, 3),
        vec![
            Inst::new(Op::PushSmallI32, 0, 4),
            Inst::new(Op::PushSmallI32, 0, 5),
            Inst::new(Op::PushSmallI32, 0, (-2i16) as u16),
            Inst::new(Op::NativeCall, 0, sum),
            Inst::op(Op::Ret),
        ],
    );
    // fn loud() -> usize { shout("quiet").len() } — the result string is a
    // temporary of this scoped frame.
    let f_shout = b.add_function_slots(
        "loud",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 1, 0, 1),
        vec![
            Inst::new(Op::PushConst, 0, text),
            Inst::new(Op::NativeCall, 0, shout),
            Inst::op(Op::StrLen),
            Inst::op(Op::Ret),
        ],
    );
    let f_halve = b.add_function_slots(
        "halve",
        FunctionFlags::NONE,
        slots(1, 1, 1, 1),
        vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::NativeCall, 0, halve),
            Inst::op(Op::Ret),
        ],
    );
    (b, [f_sum, f_shout, f_halve])
}

#[test]
fn native_calls_link_against_registered_apis() {
    use mirui::api::{ApiCatalog, NativeApi};
    let fingerprint = ext::VmTest::description().fingerprint;
    let (b, [sum, loud, halve]) = native_module(fingerprint);
    let bytes: Rc<[u8]> = Rc::from(b.encode());

    // Not registered: the load fails.
    let mut app = App::headless(64, 64);
    app.world.insert_resource(VmRuntime::new());
    assert_eq!(
        VmRuntime::load_mrvm(&mut app.world, bytes.clone()),
        Err(VmError::NativeDependencyMismatch { index: 0 })
    );

    let mut app = App::headless(64, 64);
    let rt = VmRuntime::new().with_native_api::<ext::VmTest>().unwrap();
    let natives = rt.registry.natives();
    assert_eq!(
        natives.dependency("vmtest").unwrap().fingerprint,
        fingerprint
    );
    assert!(natives.dependency("mirui").is_some());
    let catalog = mirui::api::SliceCatalog(&[ext::VmTest::description()]);
    assert_eq!(
        catalog
            .find_fn("vmtest", "value_model::ext::shout")
            .unwrap()
            .id,
        Some(1)
    );
    app.world.insert_resource(rt);
    let module = VmRuntime::load_mrvm(&mut app.world, bytes).expect("load");
    let mut out = [Val::UNIT; 2];
    call(&mut app.world, module, sum, &[], &mut out).unwrap();
    assert_eq!(out, [Val::i32(7), Val::bool(true)]);
    call(&mut app.world, module, halve, &[Val::f32(5.0)], &mut out).unwrap();
    assert_eq!(out[0], Val::f32(2.5));
    let error = call(&mut app.world, module, halve, &[Val::i32(5)], &mut out).unwrap_err();
    assert!(matches!(
        trap_code(error),
        TrapCode::Native(Trap::BadSlot { .. })
    ));
    // Strings a native call returns are released with the scoped frame.
    for _ in 0..300 {
        call(&mut app.world, module, loud, &[], &mut out).unwrap();
        assert_eq!(out[0], Val::u32(5));
    }
}

#[test]
fn native_dependency_fingerprints_must_match() {
    use mirui::api::NativeApi;
    let fingerprint = ext::VmTest::description().fingerprint;
    let (b, _) = native_module(fingerprint ^ 1);
    let mut app = App::headless(64, 64);
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ext::VmTest>().unwrap());
    assert_eq!(
        VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode())),
        Err(VmError::NativeDependencyMismatch { index: 0 })
    );
}

#[test]
fn trap_instruction_reports_its_code() {
    let mut b = ModuleBuilder::new();
    let f = b.add_function_slots(
        "boom",
        FunctionFlags::NONE,
        slots(0, 0, 0, 0),
        vec![Inst::op(Op::Nop), Inst::new(Op::Trap, 0, 4)],
    );
    let (mut app, module) = load!(b);
    let error = call(&mut app.world, module, f, &[], &mut []).unwrap_err();
    let VmError::Trap(info) = error else {
        panic!("{error:?}")
    };
    assert_eq!((info.code, info.pc), (TrapCode::User(4), 1));
}

#[test]
fn value_stack_and_call_depth_are_host_limits() {
    let mut b = ModuleBuilder::new();
    let f = b.add_function_slots(
        "recurse",
        FunctionFlags::NONE,
        slots(0, 0, 8, 0),
        vec![Inst::new(Op::CallN, 0, 0), Inst::op(Op::Ret)],
    );
    let mut app = App::headless(64, 64);
    app.world
        .insert_resource(VmRuntime::new().with_vm_limits(VmLimits {
            value_stack_slots: 40,
            max_call_depth: 100,
            ..VmLimits::default()
        }));
    let module = VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode())).unwrap();
    let error = call(&mut app.world, module, f, &[], &mut []).unwrap_err();
    assert_eq!(trap_code(error), TrapCode::StackExhausted);

    app.world
        .resource_mut::<VmRuntime>()
        .unwrap()
        .set_vm_limits(VmLimits {
            max_call_depth: 3,
            ..VmLimits::default()
        });
    let error = call(&mut app.world, module, f, &[], &mut []).unwrap_err();
    assert_eq!(error, VmError::CallDepthExceeded);
}

/// `fn down(n) -> i32 { if n == 0 { 0 } else { down(n - 1) + 1 } }`, as
/// function 0 through `CallN` and as function 1 through `CallIndirect`.
fn recursion_module() -> ModuleBuilder {
    let mut b = ModuleBuilder::new();
    let direct = b.add_function_slots(
        "down",
        FunctionFlags::NONE,
        slots(1, 1, 1, 4),
        vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::PushSmallI32, 0, 0),
            cmp(CmpOp::Eq, NumKind::I32),
            Inst::new(Op::JumpIfTrue, 0, 11),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
            arith(ArithOp::Sub, NumKind::I32),
            Inst::new(Op::CallN, 0, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
            arith(ArithOp::Add, NumKind::I32),
            Inst::op(Op::Ret),
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::op(Op::Ret),
        ],
    );
    let indirect = b.add_function_slots(
        "down_indirect",
        FunctionFlags::NONE,
        slots(1, 1, 1, 4),
        vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::PushSmallI32, 0, 0),
            cmp(CmpOp::Eq, NumKind::I32),
            Inst::new(Op::JumpIfTrue, 0, 12),
            Inst::new(Op::PushFn, 0, 1),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
            arith(ArithOp::Sub, NumKind::I32),
            Inst::new(Op::CallIndirect, 1, 1),
            Inst::new(Op::PushSmallI32, 0, 1),
            arith(ArithOp::Add, NumKind::I32),
            Inst::op(Op::Ret),
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::op(Op::Ret),
        ],
    );
    assert_eq!((direct, indirect), (0, 1));
    b
}

/// Bytecode calls run in the dispatch loop rather than recursing natively:
/// the deepest recursion the limits allow fits in a 128 KiB thread even in a
/// debug build, at the default depth and at a depth of 1000, without
/// allocating once warm.
#[test]
fn max_depth_bytecode_recursion_runs_on_a_small_native_stack() {
    let encoded = recursion_module().encode();
    let run = move || {
        let mut app = App::headless(64, 64);
        app.world.insert_resource(VmRuntime::new());
        let module = VmRuntime::load_mrvm(&mut app.world, Rc::from(encoded)).unwrap();
        let mut out = [Val::UNIT];
        for depth in [usize::from(VmLimits::default().max_call_depth), 1000] {
            app.world
                .resource_mut::<VmRuntime>()
                .unwrap()
                .set_vm_limits(VmLimits {
                    max_call_depth: depth as u16,
                    value_stack_slots: 8 * 1024,
                    fuel_per_callback: 1 << 20,
                    ..VmLimits::default()
                });
            let deepest = depth as i32 - 1;
            for f in [0, 1] {
                call(&mut app.world, module, f, &[Val::i32(deepest)], &mut out).unwrap();
                assert_eq!(out[0], Val::i32(deepest));
                let (result, allocs) = count_allocs(|| {
                    call(&mut app.world, module, f, &[Val::i32(deepest)], &mut out)
                });
                result.unwrap();
                assert_eq!((out[0], allocs), (Val::i32(deepest), 0));
                let error = call(
                    &mut app.world,
                    module,
                    f,
                    &[Val::i32(deepest + 1)],
                    &mut out,
                )
                .unwrap_err();
                assert_eq!(error, VmError::CallDepthExceeded);
            }
        }
    };
    std::thread::Builder::new()
        .name("vm-small-stack".into())
        .stack_size(128 * 1024)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn scoped_strings_are_released_on_return_unless_moved_out() {
    let mut b = ModuleBuilder::new();
    let text = {
        let s = b.add_str("scratch text");
        b.add_const(Val::const_str(s))
    };
    // fn temp() { let _s = String::from("scratch text"); }
    let temp = b.add_function_slots(
        "temp",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 0, 1, 1),
        vec![
            Inst::new(Op::PushConst, 0, text),
            Inst::op(Op::StrNew),
            Inst::new(Op::StoreSlots, 1, 0),
            Inst::op(Op::Ret),
        ],
    );
    // fn make() -> String { String::from("scratch text") }
    let make = b.add_function_slots(
        "make",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 1, 0, 1),
        vec![
            Inst::new(Op::PushConst, 0, text),
            Inst::op(Op::StrNew),
            Inst::op(Op::Ret),
        ],
    );
    // fn outer() -> u32 { make().len() } — the callee's string passes to the
    // caller and is released when the caller returns.
    let outer = b.add_function_slots(
        "outer",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 1, 0, 1),
        vec![
            Inst::new(Op::CallN, 0, make),
            Inst::op(Op::StrLen),
            Inst::op(Op::Ret),
        ],
    );
    let (mut app, module) = load!(b);
    // More calls than the per-module slot limit (128): only works if each
    // call releases its string.
    for _ in 0..300 {
        call(&mut app.world, module, temp, &[], &mut []).unwrap();
        let mut out = [Val::UNIT];
        call(&mut app.world, module, outer, &[], &mut out).unwrap();
        assert_eq!(out[0], Val::u32(12));
    }
    // A string returned to the host is not released.
    let mut out = [Val::UNIT];
    call(&mut app.world, module, make, &[], &mut out).unwrap();
    let rt = app.world.resource::<VmRuntime>().unwrap();
    let slot = out[0].as_string_slot().unwrap();
    assert_eq!(rt.read_string_slot(slot), Some("scratch text"));
}

#[test]
fn strings_grow_past_256_bytes_until_the_budget() {
    let mut b = ModuleBuilder::new();
    let chunk = "0123456789".repeat(10);
    let chunk = {
        let s = b.add_str(&chunk);
        b.add_const(Val::const_str(s))
    };
    let empty = {
        let s = b.add_str("");
        b.add_const(Val::const_str(s))
    };
    // fn grow(n) -> usize { let mut s = String::new(); for _ in 0..n { s.push_str(CHUNK) } s.len() }
    let grow = b.add_function_slots(
        "grow",
        FunctionFlags::SCOPED_STRINGS,
        slots(1, 1, 2, 3),
        vec![
            Inst::new(Op::PushConst, 0, empty),
            Inst::op(Op::StrNew),
            Inst::new(Op::StoreSlots, 1, 1),
            // loop: if n == 0 break
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::PushSmallI32, 0, 0),
            cmp(CmpOp::Eq, NumKind::I32),
            Inst::new(Op::JumpIfTrue, 0, 15),
            Inst::new(Op::LoadSlots, 1, 1),
            Inst::new(Op::PushConst, 0, chunk),
            Inst::op(Op::StrPush),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
            arith(ArithOp::Sub, NumKind::I32),
            Inst::new(Op::StoreSlots, 1, 0),
            Inst::new(Op::Jump, 0, 3),
            Inst::new(Op::LoadSlots, 1, 1),
            Inst::op(Op::StrLen),
            Inst::op(Op::Ret),
        ],
    );
    let mut app = App::headless(64, 64);
    app.world
        .insert_resource(VmRuntime::new().with_vm_limits(VmLimits {
            string_bytes: 1000,
            ..VmLimits::default()
        }));
    let module = VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode())).unwrap();
    let mut out = [Val::UNIT];
    call(&mut app.world, module, grow, &[Val::i32(7)], &mut out).unwrap();
    assert_eq!(out[0], Val::u32(700));
    let error = call(&mut app.world, module, grow, &[Val::i32(11)], &mut out).unwrap_err();
    assert_eq!(trap_code(error), TrapCode::StringBudget);
    // The aborted call released its string; the budget is free again.
    call(&mut app.world, module, grow, &[Val::i32(10)], &mut out).unwrap();
    assert_eq!(out[0], Val::u32(1000));
}

#[test]
fn steady_state_calls_do_not_allocate() {
    let mut b = ModuleBuilder::new();
    let one = b.add_const_data(&word_pair(1));
    let bump = b.add_function_slots(
        "bump",
        FunctionFlags::NONE,
        slots(2, 2, 2, 4),
        vec![
            Inst::new(Op::LoadSlots, 2, 0),
            Inst::new(Op::ConstLoad, 2, one),
            arith(ArithOp::Add, NumKind::I64),
            Inst::op(Op::Ret),
        ],
    );
    let (mut app, module) = load!(b);
    let mut out = [Val::UNIT; 2];
    call(&mut app.world, module, bump, &word_pair(5), &mut out).unwrap();
    let (_, allocs) = count_allocs(|| {
        for value in 0..100u64 {
            call(&mut app.world, module, bump, &word_pair(value), &mut out).unwrap();
        }
    });
    assert_eq!(allocs, 0);
    assert_eq!(read_u64(&out), 100);
}

#[test]
fn verifier_checks_slot_instructions() {
    let reject = |code: Vec<Inst>, shape: FunctionSlots| {
        let mut b = ModuleBuilder::new();
        b.add_function_slots("f", FunctionFlags::NONE, shape, code);
        verify_module(&b.encode(), &VerifyLimits::default()).unwrap_err()
    };
    // A case target outside a switch table.
    assert!(matches!(
        reject(vec![Inst::new(Op::CaseTarget, 0, 0)], slots(0, 0, 0, 0)),
        VerifyError::InvalidOpcode { .. }
    ));
    // Shifting a float.
    assert!(matches!(
        reject(
            vec![
                Inst::new(Op::PushSmallI32, 0, 1),
                Inst::new(Op::PushSmallI32, 0, 1),
                arith(ArithOp::Shl, NumKind::F32),
                Inst::op(Op::Ret),
            ],
            slots(0, 1, 0, 2)
        ),
        VerifyError::InvalidOpcode { .. }
    ));
    // A local window past the declared locals.
    assert!(matches!(
        reject(
            vec![Inst::new(Op::LoadSlots, 2, 1), Inst::op(Op::Ret)],
            slots(0, 0, 2, 2)
        ),
        VerifyError::LocalOutOfBounds { .. }
    ));
    // Returning one slot from a two-slot function.
    assert!(matches!(
        reject(
            vec![Inst::new(Op::PushSmallI32, 0, 1), Inst::op(Op::ReturnVal)],
            slots(0, 2, 0, 1)
        ),
        VerifyError::InvalidOpcode { .. }
    ));
    // `Ret` needs `ret_slots` operands.
    assert!(matches!(
        reject(
            vec![Inst::new(Op::PushSmallI32, 0, 1), Inst::op(Op::Ret)],
            slots(0, 2, 0, 1)
        ),
        VerifyError::StackUnderflow { .. }
    ));
    // Constant data out of range.
    assert!(matches!(
        reject(
            vec![Inst::new(Op::ConstLoad, 1, 0), Inst::op(Op::Ret)],
            slots(0, 1, 0, 1)
        ),
        VerifyError::ConstOutOfBounds { .. }
    ));
}

#[test]
fn other_format_revisions_are_rejected() {
    let mut b = ModuleBuilder::new();
    b.add_function_slots(
        "f",
        FunctionFlags::NONE,
        slots(0, 0, 0, 0),
        vec![Inst::op(Op::Ret)],
    );
    let mut bytes = b.encode();
    assert!(verify_module(&bytes, &VerifyLimits::default()).is_ok());
    bytes[6..8].copy_from_slice(&1u16.to_le_bytes());
    assert!(matches!(
        verify_module(&bytes, &VerifyLimits::default()),
        Err(VerifyError::UnsupportedVersion { minor: 1, .. })
    ));
}

#[test]
fn multi_slot_model_fields_through_references() {
    let mut b = ModuleBuilder::new();
    let observed = ModelFieldSchema::FLAG_OBSERVED;
    // struct Stats { total: u64, count: u32 } — `total` takes two field slots.
    b.add_model(
        "Stats",
        false,
        &[
            ("total", observed, Val::word(u32::MAX)),
            ("total#1", observed, Val::word(0)),
            ("count", observed, Val::u32(0)),
        ],
    );
    let one = b.add_const_data(&word_pair(1));
    // fn bump() -> u64 { STATS.total += 1; STATS.total }
    let bump = b.add_function_slots(
        "bump",
        FunctionFlags::NONE,
        slots(0, 2, 0, 5),
        vec![
            Inst::new(Op::ModelRef, 0, 0),
            Inst::new(Op::DupSlots, 1, 0),
            Inst::new(Op::RefLoad, 2, 0),
            Inst::new(Op::ConstLoad, 2, one),
            arith(ArithOp::Add, NumKind::U64),
            Inst::new(Op::RefStore, 2, 0),
            Inst::new(Op::ModelRef, 0, 0),
            Inst::new(Op::RefLoad, 2, 0),
            Inst::op(Op::Ret),
        ],
    );
    let (mut app, module) = load!(b);
    let mut out = [Val::UNIT; 2];
    call(&mut app.world, module, bump, &[], &mut out).unwrap();
    assert_eq!(read_u64(&out), 0x1_0000_0000);
    let rt = app.world.resource::<VmRuntime>().unwrap();
    let slot = rt.find_model_slot(module, "Stats").unwrap();
    let fields = &rt.get_model_slot(slot).unwrap().fields;
    assert_eq!(
        [fields[0].value, fields[1].value, fields[2].value],
        [Val::word(0), Val::word(1), Val::u32(0)]
    );
}

#[test]
fn vectors_push_insert_remove_index_and_pop() {
    let mut b = ModuleBuilder::new();
    let push = |v: u16, x: i16| {
        [
            Inst::new(Op::LoadSlots, 1, v),
            Inst::new(Op::PushSmallI32, 0, x as u16),
            Inst::new(Op::VecPush, 0, 1),
        ]
    };
    let mut code = vec![Inst::new(Op::VecNew, 0, 1), Inst::new(Op::StoreSlots, 1, 0)];
    code.extend(push(0, 10));
    code.extend(push(0, 20));
    code.extend(push(0, 30));
    code.extend([
        // v.insert(1, 15) -> [10, 15, 20, 30]
        Inst::new(Op::LoadSlots, 1, 0),
        Inst::new(Op::PushSmallI32, 0, 1),
        Inst::new(Op::PushSmallI32, 0, 15),
        Inst::new(Op::VecInsert, 0, 1),
        // v[3] = 31 through a heap reference
        Inst::new(Op::LoadSlots, 1, 0),
        Inst::new(Op::PushSmallI32, 0, 3),
        Inst::new(Op::VecIndexRef, 0, 0),
        Inst::new(Op::PushSmallI32, 0, 31),
        Inst::new(Op::RefStore, 1, 0),
        // v.remove(0) -> 10, v = [15, 20, 31]
        Inst::new(Op::LoadSlots, 1, 0),
        Inst::new(Op::PushSmallI32, 0, 0),
        Inst::new(Op::VecRemove, 0, 1),
        // v.len()
        Inst::new(Op::LoadSlots, 1, 0),
        Inst::new(Op::VecLen, 0, 0),
        // v.as_slice()[1]
        Inst::new(Op::LoadSlots, 1, 0),
        Inst::new(Op::VecData, 0, 0),
        Inst::new(Op::PushSmallI32, 0, 1),
        Inst::new(Op::IndexRefDyn, 1, 0),
        Inst::new(Op::RefLoad, 1, 0),
        // v.pop() -> Some(31)
        Inst::new(Op::LoadSlots, 1, 0),
        Inst::new(Op::VecPop, 0, 1),
        Inst::op(Op::Ret),
    ]);
    let f = b.add_function_slots(
        "ops",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 5, 1, 8),
        code,
    );
    // fn get(i) -> i32 { let v = vec![7]; v[i] }
    let get = b.add_function_slots(
        "get",
        FunctionFlags::SCOPED_STRINGS,
        slots(1, 1, 2, 3),
        vec![
            Inst::new(Op::VecNew, 0, 1),
            Inst::new(Op::StoreSlots, 1, 1),
            Inst::new(Op::LoadSlots, 1, 1),
            Inst::new(Op::PushSmallI32, 0, 7),
            Inst::new(Op::VecPush, 0, 1),
            Inst::new(Op::LoadSlots, 1, 1),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::VecIndexRef, 0, 0),
            Inst::new(Op::RefLoad, 1, 0),
            Inst::op(Op::Ret),
        ],
    );
    let (mut app, module) = load!(b);
    let mut out = [Val::UNIT; 5];
    call(&mut app.world, module, f, &[], &mut out).unwrap();
    assert_eq!(
        out,
        [
            Val::i32(10),
            Val::u32(3),
            Val::i32(20),
            Val::u32(1),
            Val::i32(31)
        ]
    );
    call(&mut app.world, module, get, &[Val::u32(0)], &mut out).unwrap();
    assert_eq!(out[0], Val::i32(7));
    let error = call(&mut app.world, module, get, &[Val::u32(1)], &mut out).unwrap_err();
    assert_eq!(trap_code(error), TrapCode::OutOfBounds { index: 1, len: 1 });
}

/// `fn fill(n: i32) -> u32 { let mut v = Vec::new(); while n != 0 { v.push(n); n -= 1 } v.len() }`
fn fill_function(b: &mut ModuleBuilder) -> u16 {
    b.add_function_slots(
        "fill",
        FunctionFlags::SCOPED_STRINGS,
        slots(1, 1, 2, 3),
        vec![
            Inst::new(Op::VecNew, 0, 1),
            Inst::new(Op::StoreSlots, 1, 1),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::PushSmallI32, 0, 0),
            cmp(CmpOp::Eq, NumKind::I32),
            Inst::new(Op::JumpIfTrue, 0, 14),
            Inst::new(Op::LoadSlots, 1, 1),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::VecPush, 0, 1),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
            arith(ArithOp::Sub, NumKind::I32),
            Inst::new(Op::StoreSlots, 1, 0),
            Inst::new(Op::Jump, 0, 2),
            Inst::new(Op::LoadSlots, 1, 1),
            Inst::new(Op::VecLen, 0, 0),
            Inst::op(Op::Ret),
        ],
    )
}

#[test]
fn heap_budget_traps_and_scoped_vectors_are_released() {
    let mut b = ModuleBuilder::new();
    let fill = fill_function(&mut b);
    let mut app = App::headless(64, 64);
    // One object header plus eight element slots.
    app.world
        .insert_resource(VmRuntime::new().with_vm_limits(VmLimits {
            heap_bytes: (mirvm::heap::HEAP_OBJECT_BYTES + 8 * 8) as u32,
            ..VmLimits::default()
        }));
    let module = VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode())).unwrap();
    let mut out = [Val::UNIT];
    // Each call's vector is released on return, so the budget holds forever.
    for _ in 0..300 {
        call(&mut app.world, module, fill, &[Val::i32(8)], &mut out).unwrap();
        assert_eq!(out[0], Val::u32(8));
    }
    let error = call(&mut app.world, module, fill, &[Val::i32(9)], &mut out).unwrap_err();
    assert_eq!(trap_code(error), TrapCode::HeapBudget);
    call(&mut app.world, module, fill, &[Val::i32(8)], &mut out).unwrap();
    // Warm buffers are reused: no allocation per call.
    let (_, allocs) = count_allocs(|| {
        for _ in 0..50 {
            call(&mut app.world, module, fill, &[Val::i32(8)], &mut out).unwrap();
        }
    });
    assert_eq!(allocs, 0);
}

#[test]
fn vectors_own_their_strings() {
    let mut b = ModuleBuilder::new();
    let text = {
        let s = b.add_str("abc");
        b.add_const(Val::const_str(s))
    };
    let body = |ret: Inst| {
        vec![
            Inst::new(Op::VecNew, 1, 1),
            Inst::new(Op::StoreSlots, 1, 0),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::PushConst, 0, text),
            Inst::op(Op::StrNew),
            Inst::new(Op::VecPush, 0, 1),
            Inst::new(Op::LoadSlots, 1, 0),
            ret,
            Inst::op(Op::Ret),
        ]
    };
    // fn make() -> Vec<String> { vec![String::from("abc")] }
    let make = b.add_function_slots(
        "make",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 1, 1, 3),
        body(Inst::op(Op::Nop)),
    );
    // fn temp() -> u32 { vec![String::from("abc")].len() }
    let temp = b.add_function_slots(
        "temp",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 1, 1, 3),
        body(Inst::new(Op::VecLen, 0, 0)),
    );
    // fn discard(v: Vec<String>) { drop(v) }
    let discard = b.add_function_slots(
        "discard",
        FunctionFlags::SCOPED_STRINGS,
        slots(1, 0, 1, 1),
        vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::Drop, 1, 0),
            Inst::op(Op::Ret),
        ],
    );
    let len = b.add_function_slots(
        "len",
        FunctionFlags::NONE,
        slots(1, 1, 1, 1),
        vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::VecLen, 0, 0),
            Inst::op(Op::Ret),
        ],
    );
    let (mut app, module) = load!(b);
    let mut out = [Val::UNIT];
    // More calls than the per-module string slot limit: the vector and the
    // string inside it are both released each time.
    for _ in 0..300 {
        call(&mut app.world, module, temp, &[], &mut out).unwrap();
        assert_eq!(out[0], Val::u32(1));
    }
    call(&mut app.world, module, make, &[], &mut out).unwrap();
    let handle = out[0];
    let rt = app.world.resource::<VmRuntime>().unwrap();
    let string = rt.vec_slots(module, handle).unwrap()[0]
        .as_string_slot()
        .unwrap();
    assert_eq!(rt.read_string_slot(string), Some("abc"));

    call(&mut app.world, module, discard, &[handle], &mut []).unwrap();
    let rt = app.world.resource::<VmRuntime>().unwrap();
    assert_eq!(rt.read_string_slot(string), None);
    assert!(rt.vec_slots(module, handle).is_none());
    // The old handle is stale even once its object is reused.
    call(&mut app.world, module, temp, &[], &mut out).unwrap();
    let error = call(&mut app.world, module, len, &[handle], &mut out).unwrap_err();
    assert_eq!(trap_code(error), TrapCode::BadReference);
}

#[test]
fn model_store_field_preserves_live_locals_cross_model_moves_and_enum_payload_strings() {
    let mut b = ModuleBuilder::new().with_capabilities(mirvm::format::CapabilityMask::MODELS);
    let observed = ModelFieldSchema::FLAG_OBSERVED;
    b.add_model(
        "ModelA",
        false,
        &[
            ("text", observed, Val::UNIT),
            ("opt", observed, Val::NONE),
            ("items", observed, Val::UNIT),
        ],
    );
    b.add_model(
        "ModelB",
        false,
        &[
            ("text", observed, Val::UNIT),
            ("opt", observed, Val::NONE),
            ("items", observed, Val::UNIT),
        ],
    );
    let mut add_cstr = |s: &str| {
        let idx = b.add_str(s);
        b.add_const(Val::const_str(idx))
    };
    let s_init = add_cstr("init");
    let s_local = add_cstr("hello_local");
    let s_other = add_cstr("overwrite_slot");
    let s_opt = add_cstr("opt_payload");
    let s_opt2 = add_cstr("opt_second");
    let s_elem = add_cstr("elem");

    // 0: init ModelA.text to a DynamicStringSlot ("init")
    let init_a = b.add_function_slots(
        "init_a",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 0, 0, 2),
        vec![
            Inst::new(Op::PushConst, 0, s_init),
            Inst::op(Op::StrNew),
            Inst::new(Op::ModelStoreField, 0, 0),
            Inst::op(Op::Ret),
        ],
    );

    // 1 (P0-2 regression): store a scoped local string into ModelA.text (which
    // already holds a DynamicStringSlot), allocate another string, then STILL
    // read the local via StrLen — must NOT use-after-free or alias the recycled slot!
    let store_and_keep_local = b.add_function_slots(
        "store_and_keep_local",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 1, 2, 3),
        vec![
            Inst::new(Op::PushConst, 0, s_local),
            Inst::op(Op::StrNew),
            Inst::new(Op::StoreLocal, 0, 0),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::ModelStoreField, 0, 0),
            // Allocate a second string: if local 0 had been prematurely freed,
            // this would reuse local 0's slot and corrupt its length from 11 to 14!
            Inst::new(Op::PushConst, 0, s_other),
            Inst::op(Op::StrNew),
            Inst::new(Op::StoreLocal, 1, 0),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::op(Op::StrLen),
            Inst::op(Op::Ret),
        ],
    );

    // 2 (P0-3a regression): populate ModelA.opt = Some("opt_payload") and
    // ModelA.items = vec!["elem"], move both to ModelB, then overwrite ModelA
    // with None / empty vec — ModelB's values MUST stay intact!
    let cross_model_move = b.add_function_slots(
        "cross_model_move",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 0, 1, 4),
        vec![
            // ModelA.opt = Some("opt_payload")
            Inst::new(Op::PushConst, 0, s_opt),
            Inst::op(Op::StrNew),
            Inst::new(Op::MakeEnumPayload, 0, 1),
            Inst::new(Op::ModelStoreField, 0, 1),
            // ModelA.items = vec!["elem"]
            Inst::new(Op::VecNew, 1, 1),
            Inst::new(Op::StoreSlots, 1, 0),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::PushConst, 0, s_elem),
            Inst::op(Op::StrNew),
            Inst::new(Op::VecPush, 0, 1),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::ModelStoreField, 0, 2),
            // Move ModelA.opt -> ModelB.opt and ModelA.items -> ModelB.items
            Inst::new(Op::ModelLoadField, 0, 1),
            Inst::new(Op::ModelStoreField, 1, 1),
            Inst::new(Op::ModelLoadField, 0, 2),
            Inst::new(Op::ModelStoreField, 1, 2),
            // Overwrite ModelA.opt = None and ModelA.items = empty vec
            Inst::op(Op::PushNone),
            Inst::new(Op::ModelStoreField, 0, 1),
            Inst::new(Op::VecNew, 1, 1),
            Inst::new(Op::ModelStoreField, 0, 2),
            Inst::op(Op::Ret),
        ],
    );

    // 3 (P0-3c regression): load ModelB.opt into local 0, overwrite ModelB.opt
    // with Some("opt_second") (so the old EnumPayload is still live on the stack
    // and gets re-adopted into `string_scope`), then RETURN local 0 from a scoped
    // frame — `close_string_scope` MUST recognize `EnumPayload(Handle)` as returned!
    let swap_and_return_opt = b.add_function_slots(
        "swap_and_return_opt",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 1, 1, 3),
        vec![
            Inst::new(Op::ModelLoadField, 1, 1),
            Inst::new(Op::StoreLocal, 0, 0),
            Inst::new(Op::PushConst, 0, s_opt2),
            Inst::op(Op::StrNew),
            Inst::new(Op::MakeEnumPayload, 0, 1),
            Inst::new(Op::ModelStoreField, 1, 1),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::op(Op::Ret),
        ],
    );

    // 4 (P0-3d regression): re-store ModelA.text's own slot back into ModelA.text
    let store_same_slot = b.add_function_slots(
        "store_same_slot",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 0, 0, 2),
        vec![
            Inst::new(Op::ModelLoadField, 0, 0),
            Inst::new(Op::ModelStoreField, 0, 0),
            Inst::op(Op::Ret),
        ],
    );

    let (mut app, module) = load!(b);
    let mut out = [Val::UNIT];

    call(&mut app.world, module, init_a, &[], &mut []).unwrap();
    let base_slots = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .string_slots_used(module);
    assert_eq!(base_slots, 1);

    // P0-2 check: local 0 must still read "hello_local" (len 11), and both
    // frame temporaries must be reclaimed once `store_and_keep_local` returns.
    call(&mut app.world, module, store_and_keep_local, &[], &mut out).unwrap();
    assert_eq!(
        out[0],
        Val::u32(11),
        "local string must stay intact across ModelStoreField"
    );
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        assert_eq!(rt.string_slots_used(module), 1);
    }

    // P0-3d check: storing same slot must keep ModelA.text valid.
    call(&mut app.world, module, store_same_slot, &[], &mut []).unwrap();
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        let slot_a = rt.find_model_slot(module, "ModelA").unwrap();
        let sid = rt.get_model_slot(slot_a).unwrap().fields[0]
            .value
            .as_string_slot()
            .unwrap();
        assert_eq!(rt.read_string_slot(sid), Some("hello_local"));
    }

    // P0-3a check: after moving from ModelA to ModelB and overwriting ModelA,
    // ModelB.opt ("opt_payload") and ModelB.items (["elem"]) MUST remain live!
    call(&mut app.world, module, cross_model_move, &[], &mut []).unwrap();
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        let slot_b = rt.find_model_slot(module, "ModelB").unwrap();
        let opt_val = rt.get_model_slot(slot_b).unwrap().fields[1].value;
        assert_eq!(rt.read_string_slot(opt_val.data), Some("opt_payload"));
        let items_val = rt.get_model_slot(slot_b).unwrap().fields[2].value;
        let elem_sid = rt.vec_slots(module, items_val).unwrap()[0]
            .as_string_slot()
            .unwrap();
        assert_eq!(rt.read_string_slot(elem_sid), Some("elem"));
    }

    // P0-3c check: returned EnumPayload(Handle) from a scoped frame MUST survive
    // `close_string_scope` AND ModelB.opt must hold "opt_second".
    call(&mut app.world, module, swap_and_return_opt, &[], &mut out).unwrap();
    let returned_opt = out[0];
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        assert_eq!(
            rt.read_string_slot(returned_opt.data),
            Some("opt_payload"),
            "returned EnumPayload(Handle) must not be freed by close_string_scope"
        );
        let slot_b = rt.find_model_slot(module, "ModelB").unwrap();
        let new_opt = rt.get_model_slot(slot_b).unwrap().fields[1].value;
        assert_eq!(rt.read_string_slot(new_opt.data), Some("opt_second"));
    }
}
