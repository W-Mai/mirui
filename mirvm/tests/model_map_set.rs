//! End-to-end parity tests for dynamic `ModelMap<K, M>` and `ModelSet<K>`:
//! - All `ModelMap::*` and `ModelSet::*` intrinsics and Rust `Ord` key ordering
//!   (`i32`, `u64`, `String`, `Fixed`, and composite `(i32, String)`) vs native;
//! - Reactive observation notifications and Paint-mode `ReadOnly(Access::Model)` rejection;
//! - Byte-for-byte persistence parity (VM <-> native);
//! - Hot-reload state preservation (same-shape and tree-reshaping reloads) and unload cleanup.
#![cfg(all(feature = "std", feature = "persistence"))]

use std::cell::RefCell;
use std::rc::Rc;

use mirui::api::{CallableRef, NativeApi};
use mirui::app::App;
use mirui::core::model::{CollectionError, ModelMap, ModelSet};
use mirui::core::persistence::PersistencePlugin;
use mirui::core::reactive::Computed;
use mirui::core::storage::{MemoryStorage, Storage, StorageError, WriteOutcome};
use mirui::model;
use mirui::types::Fixed;
use mirui::ui::PaintPhaseHost;
use mirui_schema::prop::PropertyEffectRole;
use mirvm::error::{ReadOnlyWrite, TrapCode, VmError};
use mirvm::format::{
    BlueprintOp, CapabilityMask, ExportKind, FunctionFlags, FunctionSlots, Inst, KeyPart,
    ModelFieldSchema, ModelPersistSchema, ModelSchema, ModuleBuilder, Op, PersistFieldSchema,
    PersistForm, persist_ty, verify_module,
};
use mirvm::lang::{NAMESPACE, intrinsic_id};
use mirvm::model::ModelSlotId;
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;
use mirvm::{Module, VmPaintHost};

const OBSERVED: u16 = ModelFieldSchema::FLAG_OBSERVED;

type Headless =
    App<mirui::surface::framebuf::FramebufSurface<fn(&[u8], mirui::types::PhysicalRect)>>;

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
    intrinsic_id(name).unwrap_or_else(|| panic!("missing intrinsic `{name}`"))
}

fn u64_vals(v: u64) -> [Val; 2] {
    [Val::word(v as u32), Val::word((v >> 32) as u32)]
}

fn vals_to_u64(lo: Val, hi: Val) -> u64 {
    u64::from(lo.data) | (u64::from(hi.data) << 32)
}

fn read_str(rt: &VmRuntime, val: Val) -> String {
    let slot = val.as_string_slot().expect("string slot");
    rt.read_string_slot(slot).expect("live string").to_string()
}

fn build_vec_bool_fn(b: &mut ModuleBuilder, bits: &[bool]) -> u16 {
    let mut code = vec![Inst::new(Op::VecNew, 0, 1)];
    for &bit in bits {
        code.push(Inst::op(Op::Dup));
        code.push(Inst::op(if bit { Op::PushTrue } else { Op::PushFalse }));
        code.push(Inst::new(Op::VecPush, 0, 1));
    }
    code.push(Inst::op(Op::Ret));
    b.add_function_slots("make_mask", FunctionFlags::NONE, slots(0, 1, 0, 4), code)
}

// ---------------------------------------------------------------------------
// 1. All ModelMap & ModelSet operations and Rust Ord parity across key types
// ---------------------------------------------------------------------------

#[test]
fn model_map_all_operations_and_identity_parity() {
    let mut b = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::MODELS.union(CapabilityMask::ECS_SYSTEMS));
    let empty_s = Val::const_str(b.add_str(""));
    let root = b.add_model("Store", false, &[("rev", OBSERVED, Val::i32(0))]);
    let item = b.add_model(
        "Item",
        false,
        &[
            ("score", OBSERVED, Val::i32(0)),
            ("label", OBSERVED, empty_s),
        ],
    );
    b.set_model_children(root, vec![ModelSchema::CHILD_MAP | item]);
    b.set_model_collection_key(root, 0, vec![KeyPart::I32]);

    let dep = b.add_native_dependency(NAMESPACE, 0, 0);
    let m_len = b.add_native_import(dep, id("ModelMap::len"), 2, 1);
    let m_is_empty = b.add_native_import(dep, id("ModelMap::is_empty"), 2, 1);
    let m_cap = b.add_native_import(dep, id("ModelMap::capacity"), 2, 1);
    let m_reserve = b.add_native_import(dep, id("ModelMap::reserve"), 3, 2);
    let m_try_insert = b.add_native_import(dep, id("ModelMap::try_insert"), 6, 2);
    let m_insert = b.add_native_import(dep, id("ModelMap::insert"), 6, 2);
    let m_contains = b.add_native_import(dep, id("ModelMap::contains_key"), 3, 1);
    let m_get = b.add_native_import(dep, id("ModelMap::get"), 3, 2);
    let m_get_by_id = b.add_native_import(dep, id("ModelMap::get_by_id"), 3, 2);
    let m_id_of = b.add_native_import(dep, id("ModelMap::id_of"), 3, 2);
    let m_remove = b.add_native_import(dep, id("ModelMap::remove"), 3, 2);
    let m_clear = b.add_native_import(dep, id("ModelMap::clear"), 2, 2);
    let m_retain = b.add_native_import(dep, id("ModelMap::retain"), 3, 2);
    let m_keys = b.add_native_import(dep, id("ModelMap::keys"), 2, 1);
    let m_values = b.add_native_import(dep, id("ModelMap::values"), 2, 1);
    let m_entries = b.add_native_import(dep, id("ModelMap::entries"), 2, 1);
    let m_key_at = b.add_native_import(dep, id("ModelMap::key_at"), 3, 2);
    let m_value_at = b.add_native_import(dep, id("ModelMap::value_at"), 3, 2);
    let m_items = b.add_native_import(dep, id("ModelMap::items"), 2, 1);

    let owner = Inst::new(Op::ReadModelBinding, 0, root);
    let child0 = Inst::new(Op::PushSmallI32, 0, 0);

    let f_len = b.add_function_slots(
        "len",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::NativeCall, 0, m_len),
            Inst::op(Op::Ret),
        ],
    );
    let f_is_empty = b.add_function_slots(
        "is_empty",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::NativeCall, 0, m_is_empty),
            Inst::op(Op::Ret),
        ],
    );
    let f_cap = b.add_function_slots(
        "cap",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::NativeCall, 0, m_cap),
            Inst::op(Op::Ret),
        ],
    );
    let f_reserve = b.add_function_slots(
        "reserve",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, m_reserve),
            Inst::op(Op::Ret),
        ],
    );
    let f_try_insert = b.add_function_slots(
        "try_insert",
        FunctionFlags::NONE,
        slots(3, 2, 3, 8),
        vec![
            owner,
            child0,
            Inst::new(Op::LoadLocal, 0, 0), // key
            Inst::new(Op::PushSmallI32, 0, item),
            Inst::new(Op::LoadLocal, 1, 0), // score
            Inst::new(Op::LoadLocal, 2, 0), // label
            Inst::new(Op::NativeCall, 0, m_try_insert),
            Inst::op(Op::Ret),
        ],
    );
    let f_insert = b.add_function_slots(
        "insert",
        FunctionFlags::NONE,
        slots(3, 2, 3, 8),
        vec![
            owner,
            child0,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushSmallI32, 0, item),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::LoadLocal, 2, 0),
            Inst::new(Op::NativeCall, 0, m_insert),
            Inst::op(Op::Ret),
        ],
    );
    let f_contains = b.add_function_slots(
        "contains",
        FunctionFlags::NONE,
        slots(1, 1, 1, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, m_contains),
            Inst::op(Op::Ret),
        ],
    );
    let f_get = b.add_function_slots(
        "get",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, m_get),
            Inst::op(Op::Ret),
        ],
    );
    let f_id_of = b.add_function_slots(
        "id_of",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, m_id_of),
            Inst::op(Op::Ret),
        ],
    );
    let f_get_by_id = b.add_function_slots(
        "get_by_id",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, m_get_by_id),
            Inst::op(Op::Ret),
        ],
    );
    let f_remove = b.add_function_slots(
        "remove",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, m_remove),
            Inst::op(Op::Ret),
        ],
    );
    let f_clear = b.add_function_slots(
        "clear",
        FunctionFlags::NONE,
        slots(0, 2, 0, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::NativeCall, 0, m_clear),
            Inst::op(Op::Ret),
        ],
    );
    let f_mask_keep_outer = build_vec_bool_fn(&mut b, &[true, false, true]);
    let f_retain_outer = b.add_function_slots(
        "retain_outer",
        FunctionFlags::NONE,
        slots(0, 2, 0, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::Call, 0, f_mask_keep_outer),
            Inst::new(Op::NativeCall, 0, m_retain),
            Inst::op(Op::Ret),
        ],
    );
    let f_keys = b.add_function_slots(
        "keys",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::NativeCall, 0, m_keys),
            Inst::op(Op::Ret),
        ],
    );
    let f_values = b.add_function_slots(
        "values",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::NativeCall, 0, m_values),
            Inst::op(Op::Ret),
        ],
    );
    let f_entries = b.add_function_slots(
        "entries",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::NativeCall, 0, m_entries),
            Inst::op(Op::Ret),
        ],
    );
    let f_key_at = b.add_function_slots(
        "key_at",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, m_key_at),
            Inst::op(Op::Ret),
        ],
    );
    let f_value_at = b.add_function_slots(
        "value_at",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, m_value_at),
            Inst::op(Op::Ret),
        ],
    );
    let f_items = b.add_function_slots(
        "items",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            child0,
            Inst::new(Op::NativeCall, 0, m_items),
            Inst::op(Op::Ret),
        ],
    );
    // Read score field of an Item handle (slot 0)
    let f_score = b.add_function_slots(
        "score",
        FunctionFlags::NONE,
        slots(1, 1, 1, 2),
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0x80, 0),
            Inst::op(Op::Ret),
        ],
    );
    // Mutate Item.score += 10 inside an update
    let f_bump = b.add_function_slots(
        "bump",
        FunctionFlags::NONE,
        slots(1, 0, 1, 4),
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0x80, 0),
            Inst::new(Op::PushSmallI32, 0, 10),
            Inst::new(
                Op::Arith,
                (mirvm::num::ArithOp::Add as u8) << 4 | mirvm::num::NumKind::I32 as u8,
                0,
            ),
            Inst::new(Op::ModelStoreField, 0x80, 0),
            Inst::new(Op::ModelCommit, 0x80, 0),
            Inst::op(Op::Ret),
        ],
    );

    let mut app = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let mod_id = VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode())).expect("load");

    let call1 = |world: &mut mirui::ecs::World, f: u16, args: &[Val]| {
        let mut out = [Val::UNIT];
        VmRuntime::call_slots(world, mod_id, FnId(f), args, &mut out).expect("call1");
        out[0]
    };
    let call2 = |world: &mut mirui::ecs::World, f: u16, args: &[Val]| {
        let mut out = [Val::UNIT; 2];
        VmRuntime::call_slots(world, mod_id, FnId(f), args, &mut out).expect("call2");
        out
    };

    assert_eq!(call1(&mut app.world, f_len, &[]), Val::u32(0));
    assert_eq!(call1(&mut app.world, f_is_empty, &[]), Val::bool(true));
    assert_eq!(call1(&mut app.world, f_cap, &[]), Val::u32(0));

    // try_insert without capacity returns Err(CollectionError::Capacity)
    let cap_err = call2(
        &mut app.world,
        f_try_insert,
        &[Val::i32(10), Val::i32(100), empty_s],
    );
    assert_eq!(cap_err[0], Val::u32(1));
    assert_eq!(cap_err[1].data, CollectionError::Capacity as u32);

    // reserve(2) then try_insert 2 keys out of order
    let res = call2(&mut app.world, f_reserve, &[Val::u32(2)]);
    assert_eq!(res[0], Val::u32(0));
    assert_eq!(call1(&mut app.world, f_cap, &[]), Val::u32(2));

    let ins_pos = call2(
        &mut app.world,
        f_try_insert,
        &[Val::i32(5), Val::i32(50), empty_s],
    );
    assert_eq!(ins_pos[0], Val::u32(0));
    let h5 = ins_pos[1];

    let ins_neg = call2(
        &mut app.world,
        f_try_insert,
        &[Val::i32(-20), Val::i32(200), empty_s],
    );
    assert_eq!(ins_neg[0], Val::u32(0));
    let h_neg20 = ins_neg[1];

    // insert (auto-reserving) adds a 3rd key even though capacity was 2
    let ins_min = call2(
        &mut app.world,
        f_insert,
        &[Val::i32(i32::MIN), Val::i32(1), empty_s],
    );
    assert_eq!(ins_min[0], Val::u32(0));
    let h_min = ins_min[1];

    assert_eq!(call1(&mut app.world, f_len, &[]), Val::u32(3));
    assert_eq!(call1(&mut app.world, f_is_empty, &[]), Val::bool(false));
    assert_eq!(
        call1(&mut app.world, f_contains, &[Val::i32(-20)]),
        Val::bool(true)
    );
    assert_eq!(
        call1(&mut app.world, f_contains, &[Val::i32(99)]),
        Val::bool(false)
    );

    // Verify sorted key order: [i32::MIN, -20, 5] via keys(), values(), entries(), key_at(), value_at()
    let keys_vec = call1(&mut app.world, f_keys, &[]);
    let values_vec = call1(&mut app.world, f_values, &[]);
    let entries_vec = call1(&mut app.world, f_entries, &[]);
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        let ks = rt.vec_slots(mod_id, keys_vec).unwrap();
        assert_eq!(ks, &[Val::i32(i32::MIN), Val::i32(-20), Val::i32(5)]);
        let vs = rt.vec_slots(mod_id, values_vec).unwrap();
        assert_eq!(vs, &[h_min, h_neg20, h5]);
        let es = rt.vec_slots(mod_id, entries_vec).unwrap();
        assert_eq!(
            es,
            &[
                Val::i32(i32::MIN),
                h_min,
                Val::i32(-20),
                h_neg20,
                Val::i32(5),
                h5
            ]
        );
    }
    assert_eq!(
        call2(&mut app.world, f_key_at, &[Val::u32(1)]),
        [Val::u32(1), Val::i32(-20)]
    );
    assert_eq!(
        call2(&mut app.world, f_key_at, &[Val::u32(9)]),
        [Val::u32(0), Val::UNIT]
    );
    assert_eq!(
        call2(&mut app.world, f_value_at, &[Val::u32(2)]),
        [Val::u32(1), h5]
    );
    assert_eq!(
        call2(&mut app.world, f_value_at, &[Val::u32(9)]),
        [Val::u32(0), Val::UNIT]
    );

    // Check ListItems native handle returned by ModelMap::items
    let list_items_handle = call1(&mut app.world, f_items, &[]);
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        assert!(
            rt.native_value(mod_id, list_items_handle)
                .and_then(|v| v
                    .downcast::<mirui::ui::widgets::lazy_list::ListItems>()
                    .ok())
                .is_some()
        );
    }

    // Check get / id_of / get_by_id and replacing existing key preserves identity & handle!
    let id5_opt = call2(&mut app.world, f_id_of, &[h5]);
    assert_eq!(id5_opt[0], Val::u32(1));
    let id5 = id5_opt[1];
    assert_eq!(
        call2(&mut app.world, f_get_by_id, &[id5]),
        [Val::u32(1), h5]
    );
    assert_eq!(
        call2(&mut app.world, f_get, &[Val::i32(5)]),
        [Val::u32(1), h5]
    );

    // Mutate child model directly
    VmRuntime::call_slots(&mut app.world, mod_id, FnId(f_bump), &[h5], &mut []).unwrap();
    assert_eq!(call1(&mut app.world, f_score, &[h5]), Val::i32(60));

    // Replace existing key 5 via try_insert (needs no extra capacity, preserves handle & id!)
    let rep = call2(
        &mut app.world,
        f_try_insert,
        &[Val::i32(5), Val::i32(777), empty_s],
    );
    assert_eq!(rep, [Val::u32(0), h5]);
    assert_eq!(call1(&mut app.world, f_score, &[h5]), Val::i32(777));
    assert_eq!(
        call2(&mut app.world, f_get_by_id, &[id5]),
        [Val::u32(1), h5]
    );
    assert_eq!(call1(&mut app.world, f_len, &[]), Val::u32(3));

    // retain([true, false, true]) drops middle key (-20) and makes h_neg20 stale!
    let ret = call2(&mut app.world, f_retain_outer, &[]);
    assert_eq!(ret[0], Val::u32(0));
    assert_eq!(call1(&mut app.world, f_len, &[]), Val::u32(2));
    assert_eq!(
        call1(&mut app.world, f_contains, &[Val::i32(-20)]),
        Val::bool(false)
    );
    assert!(
        VmRuntime::call_slots(
            &mut app.world,
            mod_id,
            FnId(f_score),
            &[h_neg20],
            &mut [Val::UNIT]
        )
        .is_err(),
        "removed map item handle must be stale"
    );

    // remove present vs absent
    assert_eq!(
        call2(&mut app.world, f_remove, &[Val::i32(5)]),
        [Val::u32(0), Val::bool(true)]
    );
    assert_eq!(
        call2(&mut app.world, f_remove, &[Val::i32(5)]),
        [Val::u32(0), Val::bool(false)]
    );
    assert_eq!(call1(&mut app.world, f_len, &[]), Val::u32(1));

    // clear
    assert_eq!(call2(&mut app.world, f_clear, &[])[0], Val::u32(0));
    assert_eq!(call1(&mut app.world, f_len, &[]), Val::u32(0));
    assert_eq!(call1(&mut app.world, f_is_empty, &[]), Val::bool(true));
}

#[test]
fn ordering_parity_i32_u64_string_fixed_and_composite_keys_vs_native() {
    let mut b = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::MODELS.union(CapabilityMask::ECS_SYSTEMS));
    let root = b.add_model("KeysRoot", false, &[]);
    let entry = b.add_model("Entry", false, &[("v", OBSERVED, Val::i32(0))]);
    // 5 sets + 1 composite-key map
    // child 0: Set<i32>, child 1: Set<u64>, child 2: Set<String>, child 3: Set<Fixed>, child 4: Map<(i32, String), Entry>
    b.set_model_children(
        root,
        vec![
            ModelSchema::CHILD_SET,
            ModelSchema::CHILD_SET,
            ModelSchema::CHILD_SET,
            ModelSchema::CHILD_SET,
            ModelSchema::CHILD_MAP | entry,
        ],
    );
    b.set_model_collection_key(root, 0, vec![KeyPart::I32]);
    b.set_model_collection_key(root, 1, vec![KeyPart::U64]);
    b.set_model_collection_key(root, 2, vec![KeyPart::String]);
    b.set_model_collection_key(root, 3, vec![KeyPart::Fixed]);
    b.set_model_collection_key(root, 4, vec![KeyPart::I32, KeyPart::String]);

    let dep = b.add_native_dependency(NAMESPACE, 0, 0);
    let s_ins_1 = b.add_native_import(dep, id("ModelSet::insert"), 3, 2);
    let s_ins_2 = b.add_native_import(dep, id("ModelSet::insert"), 4, 2);
    let s_try_1 = b.add_native_import(dep, id("ModelSet::try_insert"), 3, 2);
    let s_keys = b.add_native_import(dep, id("ModelSet::keys"), 2, 1);
    let s_vals = b.add_native_import(dep, id("ModelSet::values"), 2, 1);
    let s_contains_1 = b.add_native_import(dep, id("ModelSet::contains"), 3, 1);
    let s_contains_2 = b.add_native_import(dep, id("ModelSet::contains"), 4, 1);
    let s_remove_1 = b.add_native_import(dep, id("ModelSet::remove"), 3, 2);
    let s_len = b.add_native_import(dep, id("ModelSet::len"), 2, 1);
    let s_is_empty = b.add_native_import(dep, id("ModelSet::is_empty"), 2, 1);
    let s_cap = b.add_native_import(dep, id("ModelSet::capacity"), 2, 1);
    let s_reserve = b.add_native_import(dep, id("ModelSet::reserve"), 3, 2);
    let s_retain = b.add_native_import(dep, id("ModelSet::retain"), 3, 2);
    let s_clear = b.add_native_import(dep, id("ModelSet::clear"), 2, 2);
    let s_key_at_1 = b.add_native_import(dep, id("ModelSet::key_at"), 3, 2);
    let m_ins_comp = b.add_native_import(dep, id("ModelMap::insert"), 6, 2);
    let m_keys = b.add_native_import(dep, id("ModelMap::keys"), 2, 1);

    let owner = Inst::new(Op::ReadModelBinding, 0, root);
    let str_consts: Vec<Val> = ["beta", "", "a", "Z", "aa", "α", "β", "a\0b", "a\0"]
        .iter()
        .map(|s| Val::const_str(b.add_str(s)))
        .collect();

    let f_s_ins_1 = b.add_function_slots(
        "s_ins_1",
        FunctionFlags::NONE,
        slots(2, 2, 2, 4),
        vec![
            owner,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::NativeCall, 0, s_ins_1),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_try_1 = b.add_function_slots(
        "s_try_1",
        FunctionFlags::NONE,
        slots(2, 2, 2, 4),
        vec![
            owner,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::NativeCall, 0, s_try_1),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_ins_2 = b.add_function_slots(
        "s_ins_2",
        FunctionFlags::NONE,
        slots(3, 2, 3, 5),
        vec![
            owner,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::LoadLocal, 2, 0),
            Inst::new(Op::NativeCall, 0, s_ins_2),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_keys = b.add_function_slots(
        "s_keys",
        FunctionFlags::NONE,
        slots(1, 1, 1, 4),
        vec![
            owner,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, s_keys),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_vals = b.add_function_slots(
        "s_vals",
        FunctionFlags::NONE,
        slots(1, 1, 1, 4),
        vec![
            owner,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, s_vals),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_contains_1 = b.add_function_slots(
        "s_contains_1",
        FunctionFlags::NONE,
        slots(2, 1, 2, 4),
        vec![
            owner,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::NativeCall, 0, s_contains_1),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_contains_2 = b.add_function_slots(
        "s_contains_2",
        FunctionFlags::NONE,
        slots(3, 1, 3, 5),
        vec![
            owner,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::LoadLocal, 2, 0),
            Inst::new(Op::NativeCall, 0, s_contains_2),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_remove_1 = b.add_function_slots(
        "s_remove_1",
        FunctionFlags::NONE,
        slots(2, 2, 2, 4),
        vec![
            owner,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::NativeCall, 0, s_remove_1),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_len = b.add_function_slots(
        "s_len",
        FunctionFlags::NONE,
        slots(1, 1, 1, 4),
        vec![
            owner,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, s_len),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_is_empty = b.add_function_slots(
        "s_is_empty",
        FunctionFlags::NONE,
        slots(1, 1, 1, 4),
        vec![
            owner,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, s_is_empty),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_cap = b.add_function_slots(
        "s_cap",
        FunctionFlags::NONE,
        slots(1, 1, 1, 4),
        vec![
            owner,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, s_cap),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_reserve = b.add_function_slots(
        "s_reserve",
        FunctionFlags::NONE,
        slots(2, 2, 2, 4),
        vec![
            owner,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::NativeCall, 0, s_reserve),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_key_at_1 = b.add_function_slots(
        "s_key_at_1",
        FunctionFlags::NONE,
        slots(2, 2, 2, 4),
        vec![
            owner,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::NativeCall, 0, s_key_at_1),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_clear = b.add_function_slots(
        "s_clear",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, s_clear),
            Inst::op(Op::Ret),
        ],
    );
    let mask_even = build_vec_bool_fn(&mut b, &[true, false, true, false, true, false, true]);
    let f_s_retain_i32 = b.add_function_slots(
        "s_retain_i32",
        FunctionFlags::NONE,
        slots(0, 2, 0, 4),
        vec![
            owner,
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::new(Op::Call, 0, mask_even),
            Inst::new(Op::NativeCall, 0, s_retain),
            Inst::op(Op::Ret),
        ],
    );
    let f_m_ins_comp = b.add_function_slots(
        "m_ins_comp",
        FunctionFlags::NONE,
        slots(3, 2, 3, 8),
        vec![
            owner,
            Inst::new(Op::PushSmallI32, 0, 4),
            Inst::new(Op::LoadLocal, 0, 0), // i32
            Inst::new(Op::LoadLocal, 1, 0), // str
            Inst::new(Op::PushSmallI32, 0, entry),
            Inst::new(Op::LoadLocal, 2, 0), // v
            Inst::new(Op::NativeCall, 0, m_ins_comp),
            Inst::op(Op::Ret),
        ],
    );
    let f_m_keys = b.add_function_slots(
        "m_keys",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            Inst::new(Op::PushSmallI32, 0, 4),
            Inst::new(Op::NativeCall, 0, m_keys),
            Inst::op(Op::Ret),
        ],
    );

    let mut app = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let mod_id = VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode())).expect("load");

    let call1 = |w: &mut mirui::ecs::World, f: u16, a: &[Val]| {
        let mut o = [Val::UNIT];
        VmRuntime::call_slots(w, mod_id, FnId(f), a, &mut o).unwrap();
        o[0]
    };
    let call2 = |w: &mut mirui::ecs::World, f: u16, a: &[Val]| {
        let mut o = [Val::UNIT; 2];
        VmRuntime::call_slots(w, mod_id, FnId(f), a, &mut o).unwrap();
        o
    };

    // --- Set<i32> parity ---
    // try_insert without capacity traps with Capacity error
    let err = call2(&mut app.world, f_s_try_1, &[Val::u32(0), Val::i32(42)]);
    assert_eq!(err[0], Val::u32(1));
    assert_eq!(err[1].data, CollectionError::Capacity as u32);

    assert_eq!(
        call2(&mut app.world, f_s_reserve, &[Val::u32(0), Val::u32(7)])[0],
        Val::u32(0)
    );
    assert_eq!(call1(&mut app.world, f_s_cap, &[Val::u32(0)]), Val::u32(7));
    assert_eq!(
        call1(&mut app.world, f_s_is_empty, &[Val::u32(0)]),
        Val::bool(true)
    );

    let i32_inputs = [1000, -1, i32::MAX, 0, i32::MIN, 1, -1000];
    let mut native_i32 = ModelSet::with_capacity(i32_inputs.len());
    for &x in &i32_inputs {
        let n_ok = native_i32.try_insert(x).unwrap();
        let vm_ok = call2(&mut app.world, f_s_try_1, &[Val::u32(0), Val::i32(x)]);
        assert_eq!(vm_ok, [Val::u32(0), Val::bool(n_ok)]);
    }
    // Duplicate try_insert when full returns Ok(false) without needing capacity!
    assert_eq!(
        call2(&mut app.world, f_s_try_1, &[Val::u32(0), Val::i32(-1)]),
        [Val::u32(0), Val::bool(false)]
    );
    let vm_i32_vec = call1(&mut app.world, f_s_keys, &[Val::u32(0)]);
    let vm_i32_vals = call1(&mut app.world, f_s_vals, &[Val::u32(0)]);
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        let got: Vec<i32> = rt
            .vec_slots(mod_id, vm_i32_vec)
            .unwrap()
            .iter()
            .map(|v| v.as_i32().unwrap())
            .collect();
        let got_vals: Vec<i32> = rt
            .vec_slots(mod_id, vm_i32_vals)
            .unwrap()
            .iter()
            .map(|v| v.as_i32().unwrap())
            .collect();
        assert_eq!(got, native_i32.to_vec());
        assert_eq!(got_vals, got);
    }
    assert_eq!(
        call2(&mut app.world, f_s_key_at_1, &[Val::u32(0), Val::u32(0)]),
        [Val::u32(1), Val::i32(i32::MIN)]
    );
    assert_eq!(
        call1(
            &mut app.world,
            f_s_contains_1,
            &[Val::u32(0), Val::i32(-1000)]
        ),
        Val::bool(true)
    );
    assert_eq!(call2(&mut app.world, f_s_retain_i32, &[])[0], Val::u32(0));
    assert_eq!(call1(&mut app.world, f_s_len, &[Val::u32(0)]), Val::u32(4));
    assert_eq!(
        call2(
            &mut app.world,
            f_s_remove_1,
            &[Val::u32(0), Val::i32(i32::MIN)]
        ),
        [Val::u32(0), Val::bool(true)]
    );
    assert_eq!(
        call2(
            &mut app.world,
            f_s_remove_1,
            &[Val::u32(0), Val::i32(i32::MIN)]
        ),
        [Val::u32(0), Val::bool(false)]
    );
    assert_eq!(
        call2(&mut app.world, f_s_clear, &[Val::u32(0)])[0],
        Val::u32(0)
    );
    assert_eq!(
        call1(&mut app.world, f_s_is_empty, &[Val::u32(0)]),
        Val::bool(true)
    );

    // --- Set<u64> parity ---
    let u64_inputs = [
        u64::MAX,
        1,
        0,
        u64::from(u32::MAX),
        1u64 << 32,
        (1u64 << 63) + 5,
    ];
    let mut native_u64 = ModelSet::with_capacity(u64_inputs.len());
    for &x in &u64_inputs {
        native_u64.try_insert(x).unwrap();
        let [lo, hi] = u64_vals(x);
        assert_eq!(
            call2(&mut app.world, f_s_ins_2, &[Val::u32(1), lo, hi]),
            [Val::u32(0), Val::bool(true)]
        );
    }
    let [lo, hi] = u64_vals(1u64 << 32);
    assert_eq!(
        call1(&mut app.world, f_s_contains_2, &[Val::u32(1), lo, hi]),
        Val::bool(true)
    );
    let vm_u64_vec = call1(&mut app.world, f_s_keys, &[Val::u32(1)]);
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        let raw = rt.vec_slots(mod_id, vm_u64_vec).unwrap();
        let got: Vec<u64> = raw
            .chunks_exact(2)
            .map(|pair| vals_to_u64(pair[0], pair[1]))
            .collect();
        assert_eq!(got, native_u64.to_vec());
    }

    // --- Set<String> parity ---
    let str_inputs = ["beta", "", "a", "Z", "aa", "α", "β"];
    let mut native_str = ModelSet::with_capacity(str_inputs.len());
    for (i, &s) in str_inputs.iter().enumerate() {
        native_str.try_insert(String::from(s)).unwrap();
        assert_eq!(
            call2(&mut app.world, f_s_ins_1, &[Val::u32(2), str_consts[i]]),
            [Val::u32(0), Val::bool(true)]
        );
    }
    let vm_str_vec = call1(&mut app.world, f_s_keys, &[Val::u32(2)]);
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        let got: Vec<String> = rt
            .vec_slots(mod_id, vm_str_vec)
            .unwrap()
            .iter()
            .map(|&v| read_str(rt, v))
            .collect();
        assert_eq!(got, native_str.to_vec());
    }

    // --- Set<Fixed> parity ---
    let fixed_inputs = [
        Fixed::from_int(2),
        Fixed::from_bits(-1),
        Fixed::from_bits(i32::MAX),
        Fixed::ZERO,
        Fixed::from_bits(i32::MIN),
        Fixed::from_bits(1),
        -Fixed::from_int(2),
    ];
    let mut native_fixed = ModelSet::with_capacity(fixed_inputs.len());
    for &x in &fixed_inputs {
        native_fixed.try_insert(x).unwrap();
        assert_eq!(
            call2(&mut app.world, f_s_ins_1, &[Val::u32(3), Val::fixed(x)]),
            [Val::u32(0), Val::bool(true)]
        );
    }
    let vm_fixed_vec = call1(&mut app.world, f_s_keys, &[Val::u32(3)]);
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        let got: Vec<Fixed> = rt
            .vec_slots(mod_id, vm_fixed_vec)
            .unwrap()
            .iter()
            .map(|v| v.as_fixed().unwrap())
            .collect();
        assert_eq!(got, native_fixed.to_vec());
    }

    // --- Composite key Map<(i32, String), Entry> parity (including embedded NUL bytes) ---
    let comp_inputs = [
        (1, "a\0b", str_consts[7]),
        (1, "a\0", str_consts[8]),
        (1, "a", str_consts[2]),
        (-1, "beta", str_consts[0]),
        (-1, "", str_consts[1]),
        (1, "aa", str_consts[4]),
    ];
    let mut native_comp: Vec<(i32, String)> = comp_inputs
        .iter()
        .map(|&(k0, k1, _)| (k0, String::from(k1)))
        .collect();
    native_comp.sort();
    for (idx, &(k0, _, k1_val)) in comp_inputs.iter().enumerate() {
        assert_eq!(
            call2(
                &mut app.world,
                f_m_ins_comp,
                &[Val::i32(k0), k1_val, Val::i32(idx as i32)]
            )[0],
            Val::u32(0)
        );
    }
    let vm_comp_vec = call1(&mut app.world, f_m_keys, &[]);
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        let got: Vec<(i32, String)> = rt
            .vec_slots(mod_id, vm_comp_vec)
            .unwrap()
            .chunks_exact(2)
            .map(|pair| (pair[0].as_i32().unwrap(), read_str(rt, pair[1])))
            .collect();
        assert_eq!(got, native_comp);
    }
}

// ---------------------------------------------------------------------------
// 2. Reactive observation notifications & Paint-mode ReadOnly(Access::Model)
// ---------------------------------------------------------------------------

#[test]
fn reactive_notifications_and_paint_read_only_rejection() {
    let mut b = ModuleBuilder::new().with_capabilities(
        CapabilityMask::MODELS
            .union(CapabilityMask::ECS_SYSTEMS)
            .union(CapabilityMask::UI_TREE)
            .union(CapabilityMask::HOST_WRITE),
    );
    // Untracked counters `map_runs` (field 0) and `set_runs` (field 1) record reactive effect runs.
    let root = b.add_model(
        "ReactiveRoot",
        false,
        &[("map_runs", 0, Val::i32(0)), ("set_runs", 0, Val::i32(0))],
    );
    let entry = b.add_model("Entry", false, &[("v", OBSERVED, Val::i32(0))]);
    b.set_model_children(
        root,
        vec![ModelSchema::CHILD_MAP | entry, ModelSchema::CHILD_SET],
    );
    b.set_model_collection_key(root, 0, vec![KeyPart::I32]);
    b.set_model_collection_key(root, 1, vec![KeyPart::I32]);

    let desc = mirui::api::Mirui::description();
    let m_dep = b.add_native_dependency(desc.namespace, desc.version, desc.fingerprint);
    let view_spawn_id = desc
        .callables()
        .find_map(|(cid, c)| match c {
            CallableRef::WidgetSpawn(w) if w.name == "View" => Some(cid),
            _ => None,
        })
        .expect("View WidgetSpawn");
    let view_spawn_imp = b.add_native_import(m_dep, view_spawn_id, 1, 1);

    let dep = b.add_native_dependency(NAMESPACE, 0, 0);
    let m_len = b.add_native_import(dep, id("ModelMap::len"), 2, 1);
    let m_get = b.add_native_import(dep, id("ModelMap::get"), 3, 2);
    let m_contains = b.add_native_import(dep, id("ModelMap::contains_key"), 3, 1);
    let m_keys = b.add_native_import(dep, id("ModelMap::keys"), 2, 1);
    let m_insert = b.add_native_import(dep, id("ModelMap::insert"), 5, 2);
    let m_try_insert = b.add_native_import(dep, id("ModelMap::try_insert"), 5, 2);
    let m_remove = b.add_native_import(dep, id("ModelMap::remove"), 3, 2);
    let m_clear = b.add_native_import(dep, id("ModelMap::clear"), 2, 2);
    let m_reserve = b.add_native_import(dep, id("ModelMap::reserve"), 3, 2);
    let s_len = b.add_native_import(dep, id("ModelSet::len"), 2, 1);
    let s_contains = b.add_native_import(dep, id("ModelSet::contains"), 3, 1);
    let s_keys = b.add_native_import(dep, id("ModelSet::keys"), 2, 1);
    let s_insert = b.add_native_import(dep, id("ModelSet::insert"), 3, 2);
    let s_try_insert = b.add_native_import(dep, id("ModelSet::try_insert"), 3, 2);
    let s_remove = b.add_native_import(dep, id("ModelSet::remove"), 3, 2);
    let s_clear = b.add_native_import(dep, id("ModelSet::clear"), 2, 2);
    let s_reserve = b.add_native_import(dep, id("ModelSet::reserve"), 3, 2);

    let owner = Inst::new(Op::ReadModelBinding, 0, root);
    let map_idx = Inst::new(Op::PushSmallI32, 0, 0);
    let set_idx = Inst::new(Op::PushSmallI32, 0, 1);
    let add_i32 = (mirvm::num::ArithOp::Add as u8) << 4 | mirvm::num::NumKind::I32 as u8;

    let f_m_len = b.add_function_slots(
        "m_len",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            map_idx,
            Inst::new(Op::NativeCall, 0, m_len),
            Inst::op(Op::Ret),
        ],
    );
    let f_m_get = b.add_function_slots(
        "m_get",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            map_idx,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, m_get),
            Inst::op(Op::Ret),
        ],
    );
    let f_m_contains = b.add_function_slots(
        "m_contains",
        FunctionFlags::NONE,
        slots(1, 1, 1, 4),
        vec![
            owner,
            map_idx,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, m_contains),
            Inst::op(Op::Ret),
        ],
    );
    let f_m_keys = b.add_function_slots(
        "m_keys",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 1, 0, 4),
        vec![
            owner,
            map_idx,
            Inst::new(Op::NativeCall, 0, m_keys),
            Inst::op(Op::Ret),
        ],
    );
    let f_m_insert = b.add_function_slots(
        "m_insert",
        FunctionFlags::NONE,
        slots(2, 2, 2, 6),
        vec![
            owner,
            map_idx,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushSmallI32, 0, entry),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::NativeCall, 0, m_insert),
            Inst::op(Op::Ret),
        ],
    );
    let f_m_try_insert = b.add_function_slots(
        "m_try_insert",
        FunctionFlags::NONE,
        slots(2, 2, 2, 6),
        vec![
            owner,
            map_idx,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushSmallI32, 0, entry),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::NativeCall, 0, m_try_insert),
            Inst::op(Op::Ret),
        ],
    );
    let f_m_remove = b.add_function_slots(
        "m_remove",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            map_idx,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, m_remove),
            Inst::op(Op::Ret),
        ],
    );
    let f_m_clear = b.add_function_slots(
        "m_clear",
        FunctionFlags::NONE,
        slots(0, 2, 0, 4),
        vec![
            owner,
            map_idx,
            Inst::new(Op::NativeCall, 0, m_clear),
            Inst::op(Op::Ret),
        ],
    );
    let f_m_reserve = b.add_function_slots(
        "m_reserve",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            map_idx,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, m_reserve),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_len = b.add_function_slots(
        "s_len",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            set_idx,
            Inst::new(Op::NativeCall, 0, s_len),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_contains = b.add_function_slots(
        "s_contains",
        FunctionFlags::NONE,
        slots(1, 1, 1, 4),
        vec![
            owner,
            set_idx,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, s_contains),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_keys = b.add_function_slots(
        "s_keys",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 1, 0, 4),
        vec![
            owner,
            set_idx,
            Inst::new(Op::NativeCall, 0, s_keys),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_insert = b.add_function_slots(
        "s_insert",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            set_idx,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, s_insert),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_try_insert = b.add_function_slots(
        "s_try_insert",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            set_idx,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, s_try_insert),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_remove = b.add_function_slots(
        "s_remove",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            set_idx,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, s_remove),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_clear = b.add_function_slots(
        "s_clear",
        FunctionFlags::NONE,
        slots(0, 2, 0, 4),
        vec![
            owner,
            set_idx,
            Inst::new(Op::NativeCall, 0, s_clear),
            Inst::op(Op::Ret),
        ],
    );
    let f_s_reserve = b.add_function_slots(
        "s_reserve",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            set_idx,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, s_reserve),
            Inst::op(Op::Ret),
        ],
    );
    let f_spawn_view = b.add_function(
        "spawn_view",
        FunctionFlags::NONE,
        1,
        1,
        2,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, view_spawn_imp),
            Inst::op(Op::ReturnVal),
        ],
    );
    // Effect A: reads `ModelMap::len` (subscribing to map structure) and bumps `map_runs`
    let f_obs_map = b.add_function_slots(
        "obs_map",
        FunctionFlags::NONE,
        slots(2, 0, 2, 4),
        vec![
            owner,
            map_idx,
            Inst::new(Op::NativeCall, 0, m_len),
            Inst::op(Op::Pop),
            Inst::new(Op::ModelLoadFieldUntracked, 0, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::Arith, add_i32, 0),
            Inst::new(Op::ModelStoreField, 0, 0),
            Inst::op(Op::Ret),
        ],
    );
    // Effect B: reads `ModelSet::contains(42)` (subscribing to set version) and bumps `set_runs`
    let f_obs_set = b.add_function_slots(
        "obs_set",
        FunctionFlags::NONE,
        slots(2, 0, 2, 4),
        vec![
            owner,
            set_idx,
            Inst::new(Op::PushSmallI32, 0, 42),
            Inst::new(Op::NativeCall, 0, s_contains),
            Inst::op(Op::Pop),
            Inst::new(Op::ModelLoadFieldUntracked, 0, 1),
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::Arith, add_i32, 0),
            Inst::new(Op::ModelStoreField, 0, 1),
            Inst::op(Op::Ret),
        ],
    );
    let bp = b.add_blueprint(vec![
        BlueprintOp::SpawnNative {
            fn_idx: f_spawn_view,
        },
        BlueprintOp::BindNativeProp {
            fn_idx: f_obs_map,
            role: PropertyEffectRole::Ordinary,
        },
        BlueprintOp::BindNativeProp {
            fn_idx: f_obs_set,
            role: PropertyEffectRole::Ordinary,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);
    let f_compose = b.add_function(
        "panel",
        FunctionFlags::COMPOSE,
        1,
        1,
        2,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, bp),
            Inst::op(Op::ReturnVal),
        ],
    );
    b.add_export(ExportKind::Compose, "panel", f_compose, 0);

    let mut app = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let ui_root = app.spawn_root().id();
    let mod_id = VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode())).expect("load");

    // Seed initial entries before mounting reactive effects.
    let mut ins_out = [Val::UNIT; 2];
    VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(f_m_insert),
        &[Val::i32(7), Val::i32(10)],
        &mut ins_out,
    )
    .unwrap();
    assert_eq!(ins_out[0], Val::u32(0));
    let item_slot = ModelSlotId(ins_out[1].data & 0xffff);
    let field_sig = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .get_model_slot(item_slot)
        .unwrap()
        .fields[0]
        .signal
        .as_ref()
        .expect("observed field signal")
        .clone();
    let root_slot = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .module_model_slots(mod_id)
        .unwrap()[0];

    let mut set_out = [Val::UNIT; 2];
    VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(f_s_insert),
        &[Val::i32(42)],
        &mut set_out,
    )
    .unwrap();
    assert_eq!(set_out, [Val::u32(0), Val::bool(true)]);

    // Mount reactive blueprint effects observing ModelMap::len and ModelSet::contains(42).
    VmRuntime::mount(&mut app.world, ui_root, mod_id, "panel", &[]).unwrap();
    app.step();

    let runs = |w: &mirui::ecs::World| {
        let rt = w.resource::<VmRuntime>().unwrap();
        let slot = rt.get_model_slot(root_slot).unwrap();
        (
            slot.load_untracked(0).unwrap().as_i32().unwrap(),
            slot.load_untracked(1).unwrap().as_i32().unwrap(),
        )
    };
    assert_eq!(runs(&app.world), (1, 1));

    // Observe item's field Signal directly and verify in-place replacement notifies it!
    let field_evals = Rc::new(std::cell::Cell::new(0u32));
    let fe = field_evals.clone();
    let field_rev_c = Computed::new(move || {
        fe.set(fe.get() + 1);
        field_sig.get()
    });
    assert_eq!(field_rev_c.get(), 0);
    assert_eq!(field_evals.get(), 1);

    VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(f_m_try_insert),
        &[Val::i32(7), Val::i32(99)],
        &mut ins_out,
    )
    .unwrap();
    assert_eq!(ins_out[0], Val::u32(0));
    assert_eq!(
        field_rev_c.get(),
        1,
        "in-place map replacement notifies observed item field Signal"
    );
    assert_eq!(field_evals.get(), 2);

    // Duplicate ModelSet insert (42 already present) and absent remove (999) MUST NOT notify!
    VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(f_s_insert),
        &[Val::i32(42)],
        &mut set_out,
    )
    .unwrap();
    assert_eq!(set_out, [Val::u32(0), Val::bool(false)]);
    VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(f_s_remove),
        &[Val::i32(999)],
        &mut set_out,
    )
    .unwrap();
    assert_eq!(set_out, [Val::u32(0), Val::bool(false)]);
    app.step();
    assert_eq!(
        runs(&app.world),
        (1, 1),
        "no-op set edits must not trigger reactive effects"
    );

    // Real ModelSet insert (100) notifies ONLY the set observer!
    VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(f_s_insert),
        &[Val::i32(100)],
        &mut set_out,
    )
    .unwrap();
    assert_eq!(set_out, [Val::u32(0), Val::bool(true)]);
    app.step();
    assert_eq!(
        runs(&app.world),
        (1, 2),
        "real set edit notifies set observer only"
    );

    // Real ModelMap insert (9) notifies ONLY the map observer!
    VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(f_m_insert),
        &[Val::i32(9), Val::i32(5)],
        &mut ins_out,
    )
    .unwrap();
    assert_eq!(ins_out[0], Val::u32(0));
    app.step();
    assert_eq!(
        runs(&app.world),
        (2, 2),
        "real map edit notifies map observer only"
    );

    // Enter Paint phase: reads MUST succeed, ALL writes MUST fail with ReadOnly(ReadOnlyWrite::Model)!
    VmPaintHost::before_paint(&mut app.world);

    let mut out1 = [Val::UNIT];
    let mut out2 = [Val::UNIT; 2];
    assert_eq!(
        VmRuntime::call_slots_read(&app.world, mod_id, FnId(f_m_len), &[], &mut out1),
        Ok(1)
    );
    assert_eq!(out1[0], Val::u32(2));
    assert_eq!(
        VmRuntime::call_slots_read(&app.world, mod_id, FnId(f_m_get), &[Val::i32(7)], &mut out2),
        Ok(2)
    );
    assert_eq!(out2[0], Val::u32(1));
    assert_eq!(
        VmRuntime::call_slots_read(
            &app.world,
            mod_id,
            FnId(f_m_contains),
            &[Val::i32(7)],
            &mut out1
        ),
        Ok(1)
    );
    assert_eq!(out1[0], Val::bool(true));
    assert_eq!(
        VmRuntime::call_slots_read(&app.world, mod_id, FnId(f_m_keys), &[], &mut out1),
        Ok(1)
    );
    assert_eq!(
        VmRuntime::call_slots_read(&app.world, mod_id, FnId(f_s_len), &[], &mut out1),
        Ok(1)
    );
    assert_eq!(out1[0], Val::u32(2));
    assert_eq!(
        VmRuntime::call_slots_read(
            &app.world,
            mod_id,
            FnId(f_s_contains),
            &[Val::i32(42)],
            &mut out1
        ),
        Ok(1)
    );
    assert_eq!(out1[0], Val::bool(true));
    assert_eq!(
        VmRuntime::call_slots_read(&app.world, mod_id, FnId(f_s_keys), &[], &mut out1),
        Ok(1)
    );

    for (fn_id, args) in [
        (f_m_insert, &[Val::i32(8), Val::i32(1)][..]),
        (f_m_try_insert, &[Val::i32(8), Val::i32(1)][..]),
        (f_m_remove, &[Val::i32(7)][..]),
        (f_m_clear, &[][..]),
        (f_m_reserve, &[Val::u32(4)][..]),
        (f_s_insert, &[Val::i32(99)][..]),
        (f_s_try_insert, &[Val::i32(99)][..]),
        (f_s_remove, &[Val::i32(42)][..]),
        (f_s_clear, &[][..]),
        (f_s_reserve, &[Val::u32(4)][..]),
    ] {
        let err = VmRuntime::call_slots_read(&app.world, mod_id, FnId(fn_id), args, &mut out2)
            .expect_err("write must be refused in Paint mode");
        assert_eq!(
            err,
            VmError::ReadOnly(ReadOnlyWrite::Model),
            "fn {fn_id} must trap ReadOnly(Model), got {err:?}"
        );
    }

    VmPaintHost::after_paint(&mut app.world);
}

// ---------------------------------------------------------------------------
// 3. Byte-for-byte persistence parity (VM <-> native)
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct SharedStore(Rc<RefCell<MemoryStorage>>);

impl Storage for SharedStore {
    fn read(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
        self.0.borrow().read(key)
    }
    fn write(&mut self, key: &str, value: &[u8]) -> Result<WriteOutcome, StorageError> {
        self.0.borrow_mut().write(key, value)
    }
    fn remove(&mut self, key: &str) -> Result<(), StorageError> {
        self.0.borrow_mut().remove(key)
    }
}

#[model(persistence)]
#[derive(Default)]
struct NativeEntry {
    #[persist]
    #[observe]
    value: i32,
}

#[model]
impl NativeEntry {
    fn new(value: i32) -> Self {
        Self { value }
    }
}

type CollectionsSnapshot = (Vec<(String, i32)>, Vec<String>, Vec<(u64, i32)>, Vec<i32>);

#[model(persistence(key = "collections"))]
struct NativeCollections {
    #[persist]
    items: model!(owned ModelMap<String, NativeEntry>),
    #[persist]
    labels: model!(owned ModelSet<String>),
    #[persist]
    nums: model!(owned ModelMap<u64, NativeEntry>),
    #[persist]
    tags: model!(owned ModelSet<i32>),
}

#[model]
impl NativeCollections {
    fn empty() -> Self {
        Self {
            items: ModelMap::new().into(),
            labels: ModelSet::new().into(),
            nums: ModelMap::new().into(),
            tags: ModelSet::new().into(),
        }
    }

    fn populate(&mut self) {
        self.items.reserve(2).unwrap();
        self.items
            .try_insert("zeta".into(), NativeEntry::new(20))
            .unwrap_or_else(|_| panic!("insert zeta"));
        self.items
            .try_insert("alpha".into(), NativeEntry::new(10))
            .unwrap_or_else(|_| panic!("insert alpha"));
        self.labels.reserve(2).unwrap();
        self.labels.try_insert("warm".into()).unwrap();
        self.labels.try_insert("cool".into()).unwrap();
        self.nums.reserve(2).unwrap();
        self.nums
            .try_insert((1u64 << 40) + 7, NativeEntry::new(99))
            .unwrap_or_else(|_| panic!("insert big u64"));
        self.nums
            .try_insert(3, NativeEntry::new(33))
            .unwrap_or_else(|_| panic!("insert 3"));
        self.tags.reserve(3).unwrap();
        self.tags.try_insert(5).unwrap();
        self.tags.try_insert(-10).unwrap();
        self.tags.try_insert(0).unwrap();
    }

    fn snapshot(&self) -> CollectionsSnapshot {
        (
            self.items
                .iter()
                .map(|(k, v)| (k.clone(), v.value()))
                .collect(),
            self.labels.to_vec(),
            self.nums.iter().map(|(k, v)| (*k, v.value())).collect(),
            self.tags.to_vec(),
        )
    }
}

fn persist_vm_module(populate_in_fn: bool) -> (Module, [u16; 6]) {
    let mut b = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::MODELS.union(CapabilityMask::ECS_SYSTEMS));
    let root = b.add_model("VmCollections", false, &[]);
    let entry = b.add_model("VmEntry", false, &[("value", OBSERVED, Val::i32(0))]);
    // Children in alphabetical persist order:
    // 0: items (Map<String, VmEntry>), 1: labels (Set<String>), 2: nums (Map<u64, VmEntry>), 3: tags (Set<i32>)
    b.set_model_children(
        root,
        vec![
            ModelSchema::CHILD_MAP | entry,
            ModelSchema::CHILD_SET,
            ModelSchema::CHILD_MAP | entry,
            ModelSchema::CHILD_SET,
        ],
    );
    b.set_model_collection_key(root, 0, vec![KeyPart::String]);
    b.set_model_collection_key(root, 1, vec![KeyPart::String]);
    b.set_model_collection_key(root, 2, vec![KeyPart::U64]);
    b.set_model_collection_key(root, 3, vec![KeyPart::I32]);

    let key_str = b.add_str("collections");
    let f_items = b.add_str("items");
    let f_labels = b.add_str("labels");
    let f_nums = b.add_str("nums");
    let f_tags = b.add_str("tags");
    let f_value = b.add_str("value");
    let entry_le = entry.to_le_bytes();

    b.add_model_persist(ModelPersistSchema {
        model: entry,
        key_str_idx: ModelPersistSchema::NO_KEY,
        root: false,
        fields: vec![PersistFieldSchema {
            name_str_idx: f_value,
            slot: 0,
            form: PersistForm::Value,
            ty: vec![persist_ty::I32],
        }],
    });
    b.add_model_persist(ModelPersistSchema {
        model: root,
        key_str_idx: key_str,
        root: true,
        fields: vec![
            PersistFieldSchema {
                name_str_idx: f_items,
                slot: 0,
                form: PersistForm::Slots,
                ty: vec![
                    persist_ty::MODEL_MAP,
                    entry_le[0],
                    entry_le[1],
                    persist_ty::STRING,
                ],
            },
            PersistFieldSchema {
                name_str_idx: f_labels,
                slot: 1,
                form: PersistForm::Slots,
                ty: vec![persist_ty::MODEL_SET, persist_ty::STRING],
            },
            PersistFieldSchema {
                name_str_idx: f_nums,
                slot: 2,
                form: PersistForm::Slots,
                ty: vec![
                    persist_ty::MODEL_MAP,
                    entry_le[0],
                    entry_le[1],
                    persist_ty::U64,
                ],
            },
            PersistFieldSchema {
                name_str_idx: f_tags,
                slot: 3,
                form: PersistForm::Slots,
                ty: vec![persist_ty::MODEL_SET, persist_ty::I32],
            },
        ],
    });

    let dep = b.add_native_dependency(NAMESPACE, 0, 0);
    let m_ins_1 = b.add_native_import(dep, id("ModelMap::insert"), 5, 2);
    let m_ins_2 = b.add_native_import(dep, id("ModelMap::insert"), 6, 2);
    let s_ins_1 = b.add_native_import(dep, id("ModelSet::insert"), 3, 2);
    let m_entries = b.add_native_import(dep, id("ModelMap::entries"), 2, 1);
    let s_keys = b.add_native_import(dep, id("ModelSet::keys"), 2, 1);

    let owner = Inst::new(Op::ReadModelBinding, 0, root);
    let s_zeta = b.add_str("zeta");
    let c_zeta = b.add_const(Val::const_str(s_zeta));
    let s_alpha = b.add_str("alpha");
    let c_alpha = b.add_const(Val::const_str(s_alpha));
    let s_warm = b.add_str("warm");
    let c_warm = b.add_const(Val::const_str(s_warm));
    let s_cool = b.add_str("cool");
    let c_cool = b.add_const(Val::const_str(s_cool));
    let [big_lo, big_hi] = u64_vals((1u64 << 40) + 7);
    let c_big_lo = b.add_const(big_lo);
    let c_big_hi = b.add_const(big_hi);
    let [three_lo, three_hi] = u64_vals(3);
    let c_three_lo = b.add_const(three_lo);
    let c_three_hi = b.add_const(three_hi);

    // 0: populate()
    let mut pop_code = Vec::new();
    if populate_in_fn {
        pop_code.extend([
            owner,
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::new(Op::PushConst, 0, c_zeta),
            Inst::new(Op::PushSmallI32, 0, entry),
            Inst::new(Op::PushSmallI32, 0, 20),
            Inst::new(Op::NativeCall, 0, m_ins_1),
            Inst::op(Op::Pop),
            Inst::op(Op::Pop),
            owner,
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::new(Op::PushConst, 0, c_alpha),
            Inst::new(Op::PushSmallI32, 0, entry),
            Inst::new(Op::PushSmallI32, 0, 10),
            Inst::new(Op::NativeCall, 0, m_ins_1),
            Inst::op(Op::Pop),
            Inst::op(Op::Pop),
            owner,
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::PushConst, 0, c_warm),
            Inst::new(Op::NativeCall, 0, s_ins_1),
            Inst::op(Op::Pop),
            Inst::op(Op::Pop),
            owner,
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::PushConst, 0, c_cool),
            Inst::new(Op::NativeCall, 0, s_ins_1),
            Inst::op(Op::Pop),
            Inst::op(Op::Pop),
            owner,
            Inst::new(Op::PushSmallI32, 0, 2),
            Inst::new(Op::PushConst, 0, c_big_lo),
            Inst::new(Op::PushConst, 0, c_big_hi),
            Inst::new(Op::PushSmallI32, 0, entry),
            Inst::new(Op::PushSmallI32, 0, 99),
            Inst::new(Op::NativeCall, 0, m_ins_2),
            Inst::op(Op::Pop),
            Inst::op(Op::Pop),
            owner,
            Inst::new(Op::PushSmallI32, 0, 2),
            Inst::new(Op::PushConst, 0, c_three_lo),
            Inst::new(Op::PushConst, 0, c_three_hi),
            Inst::new(Op::PushSmallI32, 0, entry),
            Inst::new(Op::PushSmallI32, 0, 33),
            Inst::new(Op::NativeCall, 0, m_ins_2),
            Inst::op(Op::Pop),
            Inst::op(Op::Pop),
            owner,
            Inst::new(Op::PushSmallI32, 0, 3),
            Inst::new(Op::PushSmallI32, 0, 5),
            Inst::new(Op::NativeCall, 0, s_ins_1),
            Inst::op(Op::Pop),
            Inst::op(Op::Pop),
            owner,
            Inst::new(Op::PushSmallI32, 0, 3),
            Inst::new(Op::PushSmallI32, 0, (-10i16) as u16),
            Inst::new(Op::NativeCall, 0, s_ins_1),
            Inst::op(Op::Pop),
            Inst::op(Op::Pop),
            owner,
            Inst::new(Op::PushSmallI32, 0, 3),
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::new(Op::NativeCall, 0, s_ins_1),
            Inst::op(Op::Pop),
            Inst::op(Op::Pop),
        ]);
    }
    pop_code.push(Inst::op(Op::Ret));
    let f_pop = b.add_function_slots("populate", FunctionFlags::NONE, slots(0, 0, 0, 8), pop_code);
    let f_items_entries = b.add_function_slots(
        "items_entries",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::new(Op::NativeCall, 0, m_entries),
            Inst::op(Op::Ret),
        ],
    );
    let f_labels_keys = b.add_function_slots(
        "labels_keys",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::NativeCall, 0, s_keys),
            Inst::op(Op::Ret),
        ],
    );
    let f_nums_entries = b.add_function_slots(
        "nums_entries",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            Inst::new(Op::PushSmallI32, 0, 2),
            Inst::new(Op::NativeCall, 0, m_entries),
            Inst::op(Op::Ret),
        ],
    );
    let f_tags_keys = b.add_function_slots(
        "tags_keys",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            Inst::new(Op::PushSmallI32, 0, 3),
            Inst::new(Op::NativeCall, 0, s_keys),
            Inst::op(Op::Ret),
        ],
    );
    let f_read_entry = b.add_function_slots(
        "read_entry",
        FunctionFlags::NONE,
        slots(1, 1, 1, 2),
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0x80, 0),
            Inst::op(Op::Ret),
        ],
    );

    let module = Module::from_mrvm(b.encode()).expect("valid persistent collection module");
    (
        module,
        [
            f_pop,
            f_items_entries,
            f_labels_keys,
            f_nums_entries,
            f_tags_keys,
            f_read_entry,
        ],
    )
}

#[test]
fn persistence_byte_for_byte_parity_between_vm_and_native() {
    // 1. Save in native -> capture bytes
    let native_store = SharedStore::default();
    let mut native_app: Headless = App::headless(16, 16);
    native_app.add_plugin(PersistencePlugin::new(native_store.clone()));
    let native_handle = native_app.add_model(NativeCollections::empty()).finish();
    native_handle.populate();
    native_app.persistence().save_all().unwrap();
    let native_bytes = native_store
        .read("collections")
        .unwrap()
        .expect("native persisted bytes");
    let expected_snapshot = native_handle.snapshot();

    // 2. Save in VM -> verify BYTE-FOR-BYTE EQUAL to native archive!
    let vm_store = SharedStore::default();
    let mut vm_app: Headless = App::headless(16, 16);
    vm_app.add_plugin(PersistencePlugin::new(vm_store.clone()));
    vm_app.world.insert_resource(VmRuntime::new());
    let (vm_mod, fns) = persist_vm_module(true);
    let mod_id = VmRuntime::instantiate_module(&mut vm_app.world, &vm_mod).unwrap();
    VmRuntime::call_slots(&mut vm_app.world, mod_id, FnId(fns[0]), &[], &mut []).unwrap();
    vm_app.persistence().save_all().unwrap();
    let vm_bytes = vm_store
        .read("collections")
        .unwrap()
        .expect("vm persisted bytes");
    assert_eq!(
        vm_bytes, native_bytes,
        "VM and native ModelMap/ModelSet archives must be byte-for-byte identical"
    );

    // 3. Load VM-saved bytes into a fresh native app -> verify exact snapshot!
    let mut native_restore_app: Headless = App::headless(16, 16);
    native_restore_app.add_plugin(PersistencePlugin::new(vm_store));
    let restored_native = native_restore_app
        .add_model(NativeCollections::empty())
        .finish();
    assert_eq!(restored_native.snapshot(), expected_snapshot);

    // 4. Load native-saved bytes into a fresh VM app -> verify exact contents & key order!
    let mut vm_restore_app: Headless = App::headless(16, 16);
    vm_restore_app.add_plugin(PersistencePlugin::new(native_store));
    vm_restore_app.world.insert_resource(VmRuntime::new());
    let (empty_vm_mod, rfns) = persist_vm_module(false);
    let rmod = VmRuntime::instantiate_module(&mut vm_restore_app.world, &empty_vm_mod).unwrap();

    let call1 = |w: &mut mirui::ecs::World, f: u16, a: &[Val]| {
        let mut o = [Val::UNIT];
        VmRuntime::call_slots(w, rmod, FnId(f), a, &mut o).unwrap();
        o[0]
    };
    let items_vec = call1(&mut vm_restore_app.world, rfns[1], &[]);
    let labels_vec = call1(&mut vm_restore_app.world, rfns[2], &[]);
    let nums_vec = call1(&mut vm_restore_app.world, rfns[3], &[]);
    let tags_vec = call1(&mut vm_restore_app.world, rfns[4], &[]);

    let (items_raw, labels_raw, nums_raw, tags_raw) = {
        let rt = vm_restore_app.world.resource::<VmRuntime>().unwrap();
        let items_raw: Vec<(String, Val)> = rt
            .vec_slots(rmod, items_vec)
            .unwrap()
            .chunks_exact(2)
            .map(|pair| (read_str(rt, pair[0]), pair[1]))
            .collect();
        let labels_raw: Vec<String> = rt
            .vec_slots(rmod, labels_vec)
            .unwrap()
            .iter()
            .map(|&v| read_str(rt, v))
            .collect();
        let nums_raw: Vec<(u64, Val)> = rt
            .vec_slots(rmod, nums_vec)
            .unwrap()
            .chunks_exact(3)
            .map(|tri| (vals_to_u64(tri[0], tri[1]), tri[2]))
            .collect();
        let tags_raw: Vec<i32> = rt
            .vec_slots(rmod, tags_vec)
            .unwrap()
            .iter()
            .map(|v| v.as_i32().unwrap())
            .collect();
        (items_raw, labels_raw, nums_raw, tags_raw)
    };
    let items_got: Vec<(String, i32)> = items_raw
        .into_iter()
        .map(|(k, h)| {
            (
                k,
                call1(&mut vm_restore_app.world, rfns[5], &[h])
                    .as_i32()
                    .unwrap(),
            )
        })
        .collect();
    let nums_got: Vec<(u64, i32)> = nums_raw
        .into_iter()
        .map(|(k, h)| {
            (
                k,
                call1(&mut vm_restore_app.world, rfns[5], &[h])
                    .as_i32()
                    .unwrap(),
            )
        })
        .collect();
    assert_eq!(
        (items_got, labels_raw, nums_got, tags_raw),
        expected_snapshot
    );
}

#[test]
fn verifier_rejects_missing_or_mismatched_collection_metadata() {
    // Missing ModelCollections entry for a CHILD_SET child
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::MODELS);
    let root = b.add_model("Root", false, &[]);
    b.set_model_children(root, vec![ModelSchema::CHILD_SET]);
    assert!(verify_module(&b.encode(), &Default::default()).is_err());

    // Mismatched persist key scalar vs ModelCollections key schema
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::MODELS);
    let root = b.add_model("Root", false, &[]);
    b.set_model_children(root, vec![ModelSchema::CHILD_SET]);
    b.set_model_collection_key(root, 0, vec![KeyPart::I32]);
    let k = b.add_str("k");
    let f = b.add_str("tags");
    b.add_model_persist(ModelPersistSchema {
        model: root,
        key_str_idx: k,
        root: true,
        fields: vec![PersistFieldSchema {
            name_str_idx: f,
            slot: 0,
            form: PersistForm::Slots,
            ty: vec![persist_ty::MODEL_SET, persist_ty::STRING], // mismatch: schema is I32!
        }],
    });
    assert!(verify_module(&b.encode(), &Default::default()).is_err());
}

// ---------------------------------------------------------------------------
// 4. Hot-reload preservation (same-shape + tree-reshaping) and unload cleanup
// ---------------------------------------------------------------------------

fn reload_module(v2_reshape: bool) -> Module {
    let mut b = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::MODELS.union(CapabilityMask::ECS_SYSTEMS));
    let root = b.add_model(
        "ReloadRoot",
        false,
        &[("ver", OBSERVED, Val::i32(if v2_reshape { 2 } else { 1 }))],
    );
    let item = if v2_reshape {
        b.add_model(
            "Entry",
            false,
            &[
                ("score", OBSERVED, Val::i32(0)),
                ("bonus", OBSERVED, Val::i32(7)),
            ],
        )
    } else {
        b.add_model("Entry", false, &[("score", OBSERVED, Val::i32(0))])
    };
    if v2_reshape {
        // Reorder children and add an extra Set<u32> child to force tree re-registration!
        b.set_model_children(
            root,
            vec![
                ModelSchema::CHILD_SET,        // child 0: new Set<u32>
                ModelSchema::CHILD_SET,        // child 1: old Set<String>
                ModelSchema::CHILD_MAP | item, // child 2: old Map<i32, Entry>
            ],
        );
        b.set_model_collection_key(root, 0, vec![KeyPart::U32]);
        b.set_model_collection_key(root, 1, vec![KeyPart::String]);
        b.set_model_collection_key(root, 2, vec![KeyPart::I32]);
    } else {
        b.set_model_children(
            root,
            vec![ModelSchema::CHILD_MAP | item, ModelSchema::CHILD_SET],
        );
        b.set_model_collection_key(root, 0, vec![KeyPart::I32]);
        b.set_model_collection_key(root, 1, vec![KeyPart::String]);
    }

    let map_child: i16 = if v2_reshape { 2 } else { 0 };
    let set_child: i16 = 1;

    let dep = b.add_native_dependency(NAMESPACE, 0, 0);
    let m_ins = b.add_native_import(
        dep,
        id("ModelMap::insert"),
        if v2_reshape { 6 } else { 5 },
        2,
    );
    let m_get = b.add_native_import(dep, id("ModelMap::get"), 3, 2);
    let m_len = b.add_native_import(dep, id("ModelMap::len"), 2, 1);
    let s_ins = b.add_native_import(dep, id("ModelSet::insert"), 3, 2);
    let s_keys = b.add_native_import(dep, id("ModelSet::keys"), 2, 1);
    let owner = Inst::new(Op::ReadModelBinding, 0, root);

    // 0: map_insert(key, score) -> Result<item, CollectionError>
    let mut ins_code = vec![
        owner,
        Inst::new(Op::PushSmallI32, 0, map_child as u16),
        Inst::new(Op::LoadLocal, 0, 0),
        Inst::new(Op::PushSmallI32, 0, item),
        Inst::new(Op::LoadLocal, 1, 0),
    ];
    if v2_reshape {
        ins_code.push(Inst::new(Op::PushSmallI32, 0, 7));
    }
    ins_code.extend([Inst::new(Op::NativeCall, 0, m_ins), Inst::op(Op::Ret)]);
    b.add_function_slots(
        "map_insert",
        FunctionFlags::NONE,
        slots(2, 2, 2, 8),
        ins_code,
    );

    // 1: map_get(key) -> Option<item>
    b.add_function_slots(
        "map_get",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            Inst::new(Op::PushSmallI32, 0, map_child as u16),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, m_get),
            Inst::op(Op::Ret),
        ],
    );
    // 2: map_len() -> usize
    b.add_function_slots(
        "map_len",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            Inst::new(Op::PushSmallI32, 0, map_child as u16),
            Inst::new(Op::NativeCall, 0, m_len),
            Inst::op(Op::Ret),
        ],
    );
    // 3: set_insert(str) -> Result<bool, CollectionError>
    b.add_function_slots(
        "set_insert",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            Inst::new(Op::PushSmallI32, 0, set_child as u16),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, s_ins),
            Inst::op(Op::Ret),
        ],
    );
    // 4: set_keys() -> Vec<String>
    b.add_function_slots(
        "set_keys",
        FunctionFlags::NONE,
        slots(0, 1, 0, 4),
        vec![
            owner,
            Inst::new(Op::PushSmallI32, 0, set_child as u16),
            Inst::new(Op::NativeCall, 0, s_keys),
            Inst::op(Op::Ret),
        ],
    );
    // 5: read_score(item) -> i32
    b.add_function_slots(
        "read_score",
        FunctionFlags::NONE,
        slots(1, 1, 1, 2),
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0x80, 0),
            Inst::op(Op::Ret),
        ],
    );
    // 6: read_bonus(item) -> i32 (field 1 in v2, field 0 in v1)
    b.add_function_slots(
        "read_bonus",
        FunctionFlags::NONE,
        slots(1, 1, 1, 2),
        vec![
            Inst::new(
                Op::ModelLoadFieldUntracked,
                0x80,
                if v2_reshape { 1 } else { 0 },
            ),
            Inst::op(Op::Ret),
        ],
    );
    // 7: insert_const_tags() -> ()
    let s_b = b.add_str("bravo");
    let c_b = b.add_const(Val::const_str(s_b));
    let s_a = b.add_str("alpha");
    let c_a = b.add_const(Val::const_str(s_a));
    b.add_function_slots(
        "seed_tags",
        FunctionFlags::NONE,
        slots(0, 0, 0, 4),
        vec![
            owner,
            Inst::new(Op::PushSmallI32, 0, set_child as u16),
            Inst::new(Op::PushConst, 0, c_b),
            Inst::new(Op::NativeCall, 0, s_ins),
            Inst::op(Op::Pop),
            Inst::op(Op::Pop),
            owner,
            Inst::new(Op::PushSmallI32, 0, set_child as u16),
            Inst::new(Op::PushConst, 0, c_a),
            Inst::new(Op::NativeCall, 0, s_ins),
            Inst::op(Op::Pop),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ],
    );

    Module::from_mrvm(b.encode()).expect("valid reload module")
}

#[test]
fn hot_reload_preserves_map_entries_child_models_and_set_keys() {
    let mut app = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let v1 = reload_module(false);
    let mod_id = VmRuntime::instantiate_module(&mut app.world, &v1).unwrap();

    // Seed map entries (-5 => 55, 10 => 110) and set keys ("alpha", "bravo")
    let mut o2 = [Val::UNIT; 2];
    VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(0),
        &[Val::i32(-5), Val::i32(55)],
        &mut o2,
    )
    .unwrap();
    assert_eq!(o2[0], Val::u32(0));
    VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(0),
        &[Val::i32(10), Val::i32(110)],
        &mut o2,
    )
    .unwrap();
    assert_eq!(o2[0], Val::u32(0));
    VmRuntime::call_slots(&mut app.world, mod_id, FnId(7), &[], &mut []).unwrap();

    // 1. Same-shape reload (v1 -> v1): keeps map entries, child models, and set keys in place
    VmRuntime::reload_module(&mut app.world, mod_id, &v1).expect("same-shape reload");

    let mut o1 = [Val::UNIT];
    VmRuntime::call_slots(&mut app.world, mod_id, FnId(2), &[], &mut o1).unwrap();
    assert_eq!(o1[0], Val::u32(2));

    // 2. Tree-reshaping reload (v1 -> v2: reordered children, new Set<u32>, new Entry.bonus field!)
    let v2 = reload_module(true);
    VmRuntime::reload_module(&mut app.world, mod_id, &v2).expect("reshaping reload");

    VmRuntime::call_slots(&mut app.world, mod_id, FnId(2), &[], &mut o1).unwrap();
    assert_eq!(
        o1[0],
        Val::u32(2),
        "map length preserved across reshaping reload"
    );

    // Verify both entries kept their migrated `score` AND received new default `bonus = 7`!
    for (key, expected_score) in [(-5, 55), (10, 110)] {
        VmRuntime::call_slots(&mut app.world, mod_id, FnId(1), &[Val::i32(key)], &mut o2).unwrap();
        assert_eq!(o2[0], Val::u32(1));
        let handle = o2[1];
        VmRuntime::call_slots(&mut app.world, mod_id, FnId(5), &[handle], &mut o1).unwrap();
        assert_eq!(o1[0], Val::i32(expected_score));
        VmRuntime::call_slots(&mut app.world, mod_id, FnId(6), &[handle], &mut o1).unwrap();
        assert_eq!(o1[0], Val::i32(7));
    }

    // Verify Set<String> keys carried over in exact sorted order!
    VmRuntime::call_slots(&mut app.world, mod_id, FnId(4), &[], &mut o1).unwrap();
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        let keys: Vec<String> = rt
            .vec_slots(mod_id, o1[0])
            .unwrap()
            .iter()
            .map(|&v| read_str(rt, v))
            .collect();
        assert_eq!(keys, vec!["alpha", "bravo"]);
    }

    // Unload releases everything cleanly
    assert!(VmRuntime::unload(&mut app.world, mod_id));
    let rt = app.world.resource::<VmRuntime>().unwrap();
    assert_eq!(rt.string_slots_used(mod_id), 0);
    assert_eq!(rt.heap_bytes_used(mod_id), 0);

    // Keep TrapCode import used for completeness
    let _ = TrapCode::ModelNotWritable;
}

/// Replacing an existing `ModelMap` key validates the complete recursive item
/// tree and all payloads BEFORE mutating any parent fields or releasing old
/// values: a trap on a nested child leaves the existing parent & child fields
/// completely untouched (no partial commit, no dangling slot, no leaked
/// temporary values), and a succeeding replace reclaims overwritten opaque
/// native handles (such as `Signal<String>`) as well as strings and vectors.
#[test]
fn map_existing_key_replace_is_atomic_on_nested_child_trap_and_reclaims_handles() {
    let mut b = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::MODELS.union(CapabilityMask::ECS_SYSTEMS));
    let root = b.add_model("Root", false, &[("dummy", OBSERVED, Val::i32(0))]);
    let child = b.add_model("Child", false, &[("note", OBSERVED, Val::const_str(0))]);
    let parent = b.add_model(
        "Parent",
        false,
        &[
            ("label", OBSERVED, Val::const_str(0)),
            ("sig", OBSERVED, Val::UNIT),
        ],
    );
    b.set_model_children(root, vec![ModelSchema::CHILD_MAP | parent]);
    b.set_model_collection_key(root, 0, vec![KeyPart::I32]);
    b.set_model_children(parent, vec![child]);

    let mut add_str_const = |s: &str| {
        let idx = b.add_str(s);
        b.add_const(Val::const_str(idx))
    };
    let c_init_label = add_str_const("initial_label");
    let c_init_sig = add_str_const("initial_sig");
    let c_init_note = add_str_const("initial_note");
    let c_bad_label = add_str_const("SHOULD_NOT_COMMIT");
    let c_bad_sig = add_str_const("SHOULD_NOT_COMMIT_SIG");
    let c_upd_label = add_str_const("updated_label");
    let c_upd_sig = add_str_const("updated_sig");
    let c_upd_note = add_str_const("updated_note");

    let dep = b.add_native_dependency(NAMESPACE, 0, 0);
    // Args: (owner, map_idx, key, item_model, parent.label, parent.sig, child.note) = 7 slots
    let m_ins = b.add_native_import(dep, id("ModelMap::insert"), 7, 2);
    let m_get = b.add_native_import(dep, id("ModelMap::get"), 3, 2);
    let m_child = b.add_native_import(dep, id("Model::child"), 2, 1);
    let sig_new = b.add_native_import(dep, id("Signal::new_any"), 1, 1);
    let sig_get = b.add_native_import(dep, id("Signal::get_untracked_any"), 1, 1);
    let owner = Inst::new(Op::ReadModelBinding, 0, root);

    // 0: insert_valid(key, label_const, sig_const, note_const) -> Result<item, CollectionError>
    b.add_function_slots(
        "insert_valid",
        FunctionFlags::SCOPED_STRINGS,
        slots(4, 2, 4, 12),
        vec![
            owner,
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushSmallI32, 0, parent),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::op(Op::StrNew),
            Inst::new(Op::LoadLocal, 2, 0),
            Inst::op(Op::StrNew),
            Inst::new(Op::NativeCall, 0, sig_new),
            Inst::new(Op::LoadLocal, 3, 0),
            Inst::op(Op::StrNew),
            Inst::new(Op::NativeCall, 0, m_ins),
            Inst::op(Op::Ret),
        ],
    );

    // 1: insert_trapping_child(key, label_const, sig_const, bad_child_val) -> Result<item, CollectionError>
    b.add_function_slots(
        "insert_trapping_child",
        FunctionFlags::SCOPED_STRINGS,
        slots(4, 2, 4, 12),
        vec![
            owner,
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushSmallI32, 0, parent),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::op(Op::StrNew),
            Inst::new(Op::LoadLocal, 2, 0),
            Inst::op(Op::StrNew),
            Inst::new(Op::NativeCall, 0, sig_new),
            Inst::new(Op::LoadLocal, 3, 0), // invalid/dangling string slot passed as child.note!
            Inst::new(Op::NativeCall, 0, m_ins),
            Inst::op(Op::Ret),
        ],
    );

    // 2: map_get(key) -> Option<item>
    b.add_function_slots(
        "map_get",
        FunctionFlags::NONE,
        slots(1, 2, 1, 4),
        vec![
            owner,
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, m_get),
            Inst::op(Op::Ret),
        ],
    );

    // 3: read_parent_label(item) -> String
    b.add_function_slots(
        "read_parent_label",
        FunctionFlags::NONE,
        slots(1, 1, 1, 2),
        vec![Inst::new(Op::ModelLoadField, 0x80, 0), Inst::op(Op::Ret)],
    );

    // 4: read_parent_sig_str(item) -> String (cloned out of Signal<String>)
    b.add_function_slots(
        "read_parent_sig_str",
        FunctionFlags::NONE,
        slots(1, 1, 1, 2),
        vec![
            Inst::new(Op::ModelLoadField, 0x80, 1),
            Inst::new(Op::NativeCall, 0, sig_get),
            Inst::op(Op::Ret),
        ],
    );

    // 5: read_child_note(item) -> String
    b.add_function_slots(
        "read_child_note",
        FunctionFlags::NONE,
        slots(1, 1, 2, 4),
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::new(Op::NativeCall, 0, m_child),
            Inst::new(Op::StoreLocal, 1, 0),
            Inst::new(Op::ModelLoadField, 0x81, 0),
            Inst::op(Op::Ret),
        ],
    );

    let module = Module::from_mrvm(b.encode()).expect("verify atomic replace module");
    let mut app: Headless = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let mod_id = VmRuntime::instantiate_module(&mut app.world, &module).unwrap();

    let view = module.view().unwrap();
    let v_init_label = view.get_const(c_init_label).unwrap();
    let v_init_sig = view.get_const(c_init_sig).unwrap();
    let v_init_note = view.get_const(c_init_note).unwrap();
    let v_bad_label = view.get_const(c_bad_label).unwrap();
    let v_bad_sig = view.get_const(c_bad_sig).unwrap();
    let v_upd_label = view.get_const(c_upd_label).unwrap();
    let v_upd_sig = view.get_const(c_upd_sig).unwrap();
    let v_upd_note = view.get_const(c_upd_note).unwrap();

    // 1. Insert initial item at key 1.
    let mut o2 = [Val::UNIT; 2];
    VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(0),
        &[Val::i32(1), v_init_label, v_init_sig, v_init_note],
        &mut o2,
    )
    .unwrap();
    assert_eq!(o2[0], Val::u32(0));

    let (handles_after_init, strings_after_init) = {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        (rt.native_handle_counts().0, rt.string_slots_used(mod_id))
    };
    assert_eq!(handles_after_init, 1);
    assert_eq!(strings_after_init, 3);

    // 2. Existing-key replace that traps on nested child field (dangling string slot 9999):
    //    must fail atomically without modifying parent fields or leaking newly allocated values.
    let bad_child_slot = Val::string_slot(9999);
    let err = VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(1),
        &[Val::i32(1), v_bad_label, v_bad_sig, bad_child_slot],
        &mut o2,
    )
    .unwrap_err();
    assert!(
        matches!(err, VmError::Trap(_)),
        "expected trap on bad nested child payload, got {err:?}"
    );

    // Existing item MUST remain 100% intact with zero leaked strings or handles!
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        assert_eq!(rt.native_handle_counts().0, handles_after_init);
        assert_eq!(rt.string_slots_used(mod_id), strings_after_init);
    }
    VmRuntime::call_slots(&mut app.world, mod_id, FnId(2), &[Val::i32(1)], &mut o2).unwrap();
    assert_eq!(o2[0], Val::u32(1));
    let item = o2[1];

    let mut o1 = [Val::UNIT];
    VmRuntime::call_slots(&mut app.world, mod_id, FnId(3), &[item], &mut o1).unwrap();
    assert_eq!(
        read_str(app.world.resource::<VmRuntime>().unwrap(), o1[0]),
        "initial_label"
    );
    VmRuntime::call_slots(&mut app.world, mod_id, FnId(5), &[item], &mut o1).unwrap();
    assert_eq!(
        read_str(app.world.resource::<VmRuntime>().unwrap(), o1[0]),
        "initial_note"
    );
    VmRuntime::call_slots(&mut app.world, mod_id, FnId(4), &[item], &mut o1).unwrap();
    let cloned_sig_str = o1[0];
    assert_eq!(
        read_str(app.world.resource::<VmRuntime>().unwrap(), cloned_sig_str),
        "initial_sig"
    );

    // 3. Replace existing key 50 times with valid new values: overwritten Signal<String> handles
    //    and their inner string payloads MUST be reclaimed on every overwrite!
    for _ in 0..50 {
        VmRuntime::call_slots(
            &mut app.world,
            mod_id,
            FnId(0),
            &[Val::i32(1), v_upd_label, v_upd_sig, v_upd_note],
            &mut o2,
        )
        .unwrap();
        assert_eq!(o2[0], Val::u32(0));
    }
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        assert_eq!(
            rt.native_handle_counts().0,
            handles_after_init,
            "overwritten Signal<String> handles must be reclaimed"
        );
        // 3 live item strings + 1 unscoped clone from read_parent_sig_str above = 4
        assert_eq!(
            rt.string_slots_used(mod_id),
            strings_after_init + 1,
            "overwritten strings and Signal<String> inner strings must be reclaimed"
        );
    }
    VmRuntime::call_slots(&mut app.world, mod_id, FnId(3), &[item], &mut o1).unwrap();
    assert_eq!(
        read_str(app.world.resource::<VmRuntime>().unwrap(), o1[0]),
        "updated_label"
    );
    VmRuntime::call_slots(&mut app.world, mod_id, FnId(5), &[item], &mut o1).unwrap();
    assert_eq!(
        read_str(app.world.resource::<VmRuntime>().unwrap(), o1[0]),
        "updated_note"
    );
    VmRuntime::call_slots(&mut app.world, mod_id, FnId(4), &[item], &mut o1).unwrap();
    assert_eq!(
        read_str(app.world.resource::<VmRuntime>().unwrap(), o1[0]),
        "updated_sig"
    );
}
