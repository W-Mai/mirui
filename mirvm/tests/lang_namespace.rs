#![cfg(feature = "std")]
//! The VM's own native namespace `lang`: linked without registration, run
//! through `NativeCall`, failing as traps.

use std::rc::Rc;

use mirui::app::App;
use mirvm::error::{TrapCode, VmError};
use mirvm::format::{FunctionFlags, FunctionSlots, Inst, ModuleBuilder, Op};
use mirvm::lang::{INTRINSICS, NAMESPACE, intrinsic_id};
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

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

fn id(name: &str) -> u16 {
    intrinsic_id(name).unwrap_or_else(|| panic!("no intrinsic `{name}`"))
}

/// Load `b` and call `f`; the runtime is handed to `read` with the result.
fn run<T>(
    b: &ModuleBuilder,
    f: u16,
    rets: usize,
    read: impl FnOnce(&VmRuntime, Result<Vec<Val>, VmError>) -> T,
) -> T {
    let mut app = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let module = VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode())).expect("load");
    let mut out = vec![Val::UNIT; rets];
    let result = VmRuntime::call_slots(&mut app.world, module, FnId(f), &[], &mut out);
    let rt = app.world.resource::<VmRuntime>().expect("runtime");
    read(rt, result.map(|_| out))
}

#[test]
fn lang_links_without_registration() {
    let mut b = ModuleBuilder::new();
    let dep = b.add_native_dependency(NAMESPACE, 0, 0);
    let len = b.add_native_import(dep, id("str::len"), 1, 1);
    let str_idx = b.add_str("h\u{e9}llo");
    let text = b.add_const(Val::const_str(str_idx));
    let f = b.add_function_slots(
        "len",
        FunctionFlags::NONE,
        slots(0, 1, 0, 1),
        vec![
            Inst::new(Op::PushConst, 0, text),
            Inst::new(Op::NativeCall, 0, len),
            Inst::op(Op::Ret),
        ],
    );
    let out = run(&b, f, 1, |_, r| r.expect("call"));
    assert_eq!(out, [Val::u32(6)]);
}

#[test]
fn fmt_appends_core_output_to_a_string() {
    let mut b = ModuleBuilder::new();
    let dep = b.add_native_dependency(NAMESPACE, 0, 0);
    let fmt = b.add_native_import(dep, id("fmt::i32"), 6, 0);
    let str_idx = b.add_str("x=");
    let start = b.add_const(Val::const_str(str_idx));
    let value = b.add_const(Val::i32(255));
    let fill = b.add_const(Val::u32('*' as u32));
    // `>` alignment, `#`, kind `x`.
    let flags = b.add_const(Val::u32(3 | 1 << 3 | 2 << 5));
    let width = b.add_const(Val::u32(8));
    let none = b.add_const(Val::u32(u32::MAX));
    let f = b.add_function_slots(
        "show",
        FunctionFlags::NONE,
        slots(0, 1, 1, 6),
        vec![
            Inst::new(Op::PushConst, 0, start),
            Inst::op(Op::StrNew),
            Inst::new(Op::StoreLocal, 0, 0),
            Inst::new(Op::LocalRef, 0, 0),
            Inst::new(Op::PushConst, 0, value),
            Inst::new(Op::PushConst, 0, fill),
            Inst::new(Op::PushConst, 0, flags),
            Inst::new(Op::PushConst, 0, width),
            Inst::new(Op::PushConst, 0, none),
            Inst::new(Op::NativeCall, 0, fmt),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::op(Op::Ret),
        ],
    );
    let text = run(&b, f, 1, |rt, r| {
        let out = r.expect("call");
        let slot = out[0].as_string_slot().expect("string");
        rt.read_string_slot(slot).expect("live").to_string()
    });
    assert_eq!(text, format!("x={:*>#8x}", 255));
}

#[test]
fn panicking_inputs_trap() {
    let mut b = ModuleBuilder::new();
    let dep = b.add_native_dependency(NAMESPACE, 0, 0);
    let byte_at = b.add_native_import(dep, id("str::__byte_at"), 2, 1);
    let str_idx = b.add_str("ab");
    let text = b.add_const(Val::const_str(str_idx));
    let index = b.add_const(Val::u32(5));
    let f = b.add_function_slots(
        "oob",
        FunctionFlags::NONE,
        slots(0, 1, 0, 2),
        vec![
            Inst::new(Op::PushConst, 0, text),
            Inst::new(Op::PushConst, 0, index),
            Inst::new(Op::NativeCall, 0, byte_at),
            Inst::op(Op::Ret),
        ],
    );
    let error = run(&b, f, 1, |_, r| r.unwrap_err());
    assert!(
        matches!(&error, VmError::Trap(info) if info.code == TrapCode::OutOfBounds { index: 5, len: 2 }),
        "{error:?}"
    );
}

#[test]
fn bad_operands_trap_instead_of_panicking() {
    // `Vec::pop` declared without result slots and given a non-vector.
    let mut b = ModuleBuilder::new();
    let dep = b.add_native_dependency(NAMESPACE, 0, 0);
    let pop = b.add_native_import(dep, id("Vec::pop"), 1, 0);
    let seven = b.add_const(Val::i32(7));
    let f = b.add_function_slots(
        "pop",
        FunctionFlags::NONE,
        slots(0, 0, 0, 1),
        vec![
            Inst::new(Op::PushConst, 0, seven),
            Inst::new(Op::NativeCall, 0, pop),
            Inst::op(Op::Ret),
        ],
    );
    let error = run(&b, f, 0, |_, r| r.unwrap_err());
    assert!(
        matches!(&error, VmError::Trap(info) if info.code == TrapCode::BadOperand),
        "{error:?}"
    );
}

#[test]
fn lang_rejects_other_versions_and_unknown_ids() {
    for (version, fingerprint, local) in [(0, 7, 0), (1, 0, 0), (0, 0, INTRINSICS.len() as u16)] {
        let mut b = ModuleBuilder::new();
        let dep = b.add_native_dependency(NAMESPACE, version, fingerprint);
        b.add_native_import(dep, local, 0, 0);
        b.add_function_slots(
            "f",
            FunctionFlags::NONE,
            slots(0, 0, 0, 0),
            vec![Inst::op(Op::Ret)],
        );
        let mut app = App::headless(16, 16);
        app.world.insert_resource(VmRuntime::new());
        let error = VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode())).unwrap_err();
        assert!(
            matches!(
                error,
                VmError::NativeDependencyMismatch { .. } | VmError::ImportNotLinked { .. }
            ),
            "{version} {fingerprint} {local}: {error:?}"
        );
    }
}
