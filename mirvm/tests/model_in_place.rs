#![cfg(feature = "std")]
//! A string changed in place through a model field (`self.text.push(..)`),
//! or an element of a vector reached for a write through one
//! (`self.items[i] = ..`), updates the model: it runs where models may
//! change and is refused in a read-only run, as a store of the field is.

use std::rc::Rc;

use mirui::app::App;
use mirui::ui::PaintPhaseHost;
use mirvm::format::{
    CapabilityMask, FunctionFlags, FunctionSlots, Inst, ModelFieldSchema, ModuleBuilder, Op,
};
use mirvm::lang::{NAMESPACE, intrinsic_id};
use mirvm::{FnId, ReadOnlyWrite, Val, VmError, VmPaintHost, VmRuntime};

/// `M { text: String, items: Vec<i32> }`; function 0 sets `text` to a new
/// string, function 1 pushes `'b'` onto it through a reference to the
/// field, function 2 reaches `items[0]` for a write through one.
fn module() -> Rc<[u8]> {
    let id = |name: &str| intrinsic_id(name).unwrap_or_else(|| panic!("no `{name}`"));
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::MODELS);
    b.add_model(
        "M",
        false,
        &[
            ("text", ModelFieldSchema::FLAG_OBSERVED, Val::UNIT),
            ("items", ModelFieldSchema::FLAG_OBSERVED, Val::UNIT),
        ],
    );
    let dep = b.add_native_dependency(NAMESPACE, 0, 0);
    let new = b.add_native_import(dep, id("String::new"), 0, 1);
    let push = b.add_native_import(dep, id("String::push"), 2, 0);
    let index_mut = b.add_native_import(dep, id("Vec::index_mut"), 2, 1);
    let slots = FunctionSlots {
        param_slots: 0,
        ret_slots: 1,
        local_slots: 0,
        max_stack: 4,
    };
    b.add_function_slots(
        "init",
        FunctionFlags::NONE,
        slots,
        vec![
            Inst::new(Op::NativeCall, 0, new),
            Inst::new(Op::ModelStoreField, 0, 0),
            Inst::op(Op::PushUnit),
            Inst::op(Op::Ret),
        ],
    );
    b.add_function_slots(
        "append",
        FunctionFlags::NONE,
        slots,
        vec![
            Inst::new(Op::ModelRef, 0, 0),
            Inst::new(Op::PushSmallI32, 0, u16::from(b'b')),
            Inst::new(Op::NativeCall, 0, push),
            Inst::op(Op::PushUnit),
            Inst::op(Op::Ret),
        ],
    );
    b.add_function_slots(
        "write_item",
        FunctionFlags::NONE,
        slots,
        vec![
            Inst::new(Op::ModelRef, 0, 1),
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::new(Op::NativeCall, 0, index_mut),
            Inst::op(Op::Ret),
        ],
    );
    b.encode().into()
}

#[test]
fn an_in_place_change_through_a_model_field_is_a_model_update() {
    let mut app = App::headless(16, 16);
    let world = &mut app.world;
    world.insert_resource(VmRuntime::new());
    let id = VmRuntime::load_mrvm(world, module()).expect("load");
    let mut out = [Val::UNIT];
    VmRuntime::call_slots(world, id, FnId(0), &[], &mut out).expect("init");
    VmRuntime::call_slots(world, id, FnId(1), &[], &mut out).expect("append");

    VmPaintHost::before_paint(world);
    let read = VmRuntime::call_slots_read(world, id, FnId(1), &[], &mut out);
    assert!(
        matches!(read, Err(VmError::ReadOnly(ReadOnlyWrite::Model))),
        "{read:?}"
    );
    let item = VmRuntime::call_slots_read(world, id, FnId(2), &[], &mut out);
    assert!(
        matches!(item, Err(VmError::ReadOnly(ReadOnlyWrite::Model))),
        "{item:?}"
    );
    VmPaintHost::after_paint(world);
}
