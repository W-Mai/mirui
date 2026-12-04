#![cfg(feature = "std")]
//! `RefOffset` and `Trap` with a message.

use std::rc::Rc;

use mirui::app::App;
use mirvm::error::{TrapCode, TrapMessage, VerifyError, VmError};
use mirvm::format::{
    FunctionFlags, FunctionSlots, Inst, ModuleBuilder, Op, VerifyLimits, verify_module,
};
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

fn run(builder: &ModuleBuilder, f: u16, args: &[Val], out: &mut [Val]) -> Result<usize, VmError> {
    let mut app = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(builder.encode())).expect("load");
    VmRuntime::call_slots(&mut app.world, id, FnId(f), args, out)
}

#[test]
fn ref_offset_moves_a_reference_by_whole_slots() {
    let mut b = ModuleBuilder::new();
    let data = b.add_const_data(&[Val::i32(10), Val::i32(20), Val::i32(30)]);
    // fn pick(a, b, c) -> (c, const[2]) through references offset from the first slot.
    let f = b.add_function_slots(
        "pick",
        FunctionFlags::NONE,
        slots(3, 2, 3, 2),
        vec![
            Inst::new(Op::LocalRef, 0, 0),
            Inst::new(Op::RefOffset, 0, 2),
            Inst::new(Op::RefLoad, 1, 0),
            Inst::new(Op::ConstRef, 0, data),
            Inst::new(Op::RefOffset, 0, 2),
            Inst::new(Op::RefLoad, 1, 0),
            Inst::op(Op::Ret),
        ],
    );
    let mut out = [Val::UNIT; 2];
    run(&b, f, &[Val::i32(1), Val::i32(2), Val::i32(3)], &mut out).expect("call");
    assert_eq!(out, [Val::i32(3), Val::i32(30)]);
}

#[test]
fn ref_offset_needs_a_reference() {
    let mut b = ModuleBuilder::new();
    let f = b.add_function_slots(
        "bad",
        FunctionFlags::NONE,
        slots(0, 1, 0, 1),
        vec![
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::RefOffset, 0, 1),
            Inst::op(Op::Ret),
        ],
    );
    let error = run(&b, f, &[], &mut [Val::UNIT]).unwrap_err();
    assert!(
        matches!(&error, VmError::Trap(info) if info.code == TrapCode::BadOperand),
        "{error:?}"
    );
}

fn trap_with(message: Val, strings: &[&str]) -> VmError {
    let mut b = ModuleBuilder::new();
    for s in strings {
        b.add_str(s);
    }
    let c = b.add_const(message);
    let f = b.add_function_slots(
        "boom",
        FunctionFlags::NONE,
        slots(0, 0, 0, 1),
        vec![Inst::new(Op::PushConst, 0, c), Inst::new(Op::Trap, 1, 1)],
    );
    run(&b, f, &[], &mut []).unwrap_err()
}

#[test]
fn trap_carries_the_message_on_the_stack() {
    let VmError::Trap(info) = trap_with(Val::const_str(0), &["boom: 7"]) else {
        panic!("expected a trap")
    };
    assert_eq!(info.code, TrapCode::User(1));
    assert_eq!(info.pc, 1);
    assert_eq!(
        info.message.as_deref().map(TrapMessage::as_str),
        Some("boom: 7")
    );
}

#[test]
fn trap_message_can_be_a_built_string() {
    let mut b = ModuleBuilder::new();
    b.add_str("boom: ");
    b.add_str("é".repeat(200).as_str());
    let head = b.add_const(Val::const_str(0));
    let tail = b.add_const(Val::const_str(1));
    let f = b.add_function_slots(
        "boom",
        FunctionFlags::NONE,
        slots(0, 0, 1, 2),
        vec![
            Inst::new(Op::PushConst, 0, head),
            Inst::op(Op::StrNew),
            Inst::new(Op::StoreLocal, 0, 0),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushConst, 0, tail),
            Inst::op(Op::StrPush),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::Trap, 1, 2),
        ],
    );
    let VmError::Trap(info) = run(&b, f, &[], &mut []).unwrap_err() else {
        panic!("expected a trap")
    };
    assert_eq!(info.code, TrapCode::User(2));
    assert_eq!(
        info.message.as_deref().map(TrapMessage::as_str),
        Some(format!("boom: {}", "é".repeat(200)).as_str())
    );
}

#[test]
fn a_trap_message_must_be_a_string() {
    let error = trap_with(Val::i32(3), &[]);
    assert!(
        matches!(&error, VmError::Trap(info) if info.code == TrapCode::BadOperand),
        "{error:?}"
    );
}

#[test]
fn trap_without_message_keeps_none() {
    let mut b = ModuleBuilder::new();
    let f = b.add_function_slots(
        "boom",
        FunctionFlags::NONE,
        slots(0, 0, 0, 0),
        vec![Inst::new(Op::Trap, 0, 9)],
    );
    let VmError::Trap(info) = run(&b, f, &[], &mut []).unwrap_err() else {
        panic!("expected a trap")
    };
    assert_eq!((info.code, info.message), (TrapCode::User(9), None));
}

#[test]
fn verifier_checks_trap_and_ref_offset_operands() {
    let reject = |code: Vec<Inst>, shape: FunctionSlots| {
        let mut b = ModuleBuilder::new();
        b.add_function_slots("f", FunctionFlags::NONE, shape, code);
        verify_module(&b.encode(), &VerifyLimits::default()).unwrap_err()
    };
    // A message trap with nothing on the stack.
    assert!(matches!(
        reject(vec![Inst::new(Op::Trap, 1, 1)], slots(0, 0, 0, 1)),
        VerifyError::StackUnderflow { .. }
    ));
    // Unknown trap form.
    assert!(matches!(
        reject(
            vec![Inst::new(Op::PushUnit, 0, 0), Inst::new(Op::Trap, 2, 1)],
            slots(0, 0, 0, 1)
        ),
        VerifyError::InvalidOpcode { .. }
    ));
    // RefOffset with nothing to offset, and with a stray aux operand.
    assert!(matches!(
        reject(
            vec![Inst::new(Op::RefOffset, 0, 1), Inst::op(Op::Ret)],
            slots(0, 0, 0, 1)
        ),
        VerifyError::StackUnderflow { .. }
    ));
    assert!(matches!(
        reject(
            vec![
                Inst::new(Op::LocalRef, 0, 0),
                Inst::new(Op::RefOffset, 1, 1),
                Inst::new(Op::PopSlots, 1, 0),
                Inst::op(Op::Ret)
            ],
            slots(1, 0, 1, 1)
        ),
        VerifyError::InvalidOpcode { .. }
    ));
}
