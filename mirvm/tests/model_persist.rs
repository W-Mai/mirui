//! Dynamic Model persistence writes and reads the records a generated Model
//! with the same declaration does: slot-layout fields (`i64`, arrays,
//! vectors) included.
#![cfg(all(feature = "std", feature = "persistence"))]

use std::cell::RefCell;
use std::rc::Rc;

use mirui::app::App;

type HeadlessApp =
    App<mirui::surface::framebuf::FramebufSurface<fn(&[u8], mirui::types::PhysicalRect)>>;
use mirui::core::persistence::PersistencePlugin;
use mirui::core::storage::{MemoryStorage, Storage, StorageError, WriteOutcome};
use mirui::ecs::World;
use mirui::model;
use mirvm::format::{
    CapabilityMask, FunctionFlags, FunctionSlots, Inst, ModelFieldSchema, ModelPersistSchema,
    ModuleBuilder, Op, PersistFieldSchema, PersistForm, persist_ty,
};
use mirvm::model::ModelSlotId;
use mirvm::runtime::{FnId, ModuleId, VmRuntime};
use mirvm::val::ValTag;
use mirvm::{Module, Val};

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

#[model(persistence(key = "prefs"))]
struct Prefs {
    #[persist]
    count: i32,
    #[persist]
    name: String,
    #[persist]
    limit: Option<u32>,
    #[persist]
    big: i64,
    #[persist]
    grid: [u16; 3],
    #[persist]
    list: Vec<i32>,
    #[persist]
    tags: Vec<String>,
    #[persist]
    flag: bool,
    transient: u8,
}

type Snapshot = (i32, Vec<i32>, Vec<String>, [u16; 3], i64);

#[model]
impl Prefs {
    fn snapshot(&self) -> Snapshot {
        let _ = self.transient;
        (
            self.count,
            self.list.clone(),
            self.tags.clone(),
            self.grid,
            self.big,
        )
    }
}

fn native_prefs() -> Prefs {
    Prefs {
        count: 7,
        name: "hi".into(),
        limit: Some(9),
        big: -5,
        grid: [1, 2, 3],
        list: vec![4, 5],
        tags: vec!["a".into(), "b".into()],
        flag: true,
        transient: 3,
    }
}

const BIG: i64 = -5;

/// `Prefs` as a dynamic module. Its initialiser creates the vectors and,
/// with `values`, writes the values of [`native_prefs`]. Function 0 commits
/// the Model without changing it; function 1 sets `count` to 11.
fn module(values: bool) -> Module {
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::MODELS);
    let empty = Val::const_str(b.add_str(""));
    // Typed modules tag vector fields, so hot reload keeps their handles.
    let vec_field = ModelFieldSchema::with_type_meta(0, false, ValTag::Vec as u8, 0);
    let model = b.add_model(
        "Prefs",
        false,
        &[
            ("count", 0, Val::i32(0)),
            ("name", 0, empty),
            ("limit", 0, Val::NONE),
            ("big", 0, Val::word(0)),
            ("big#1", 0, Val::word(0)),
            ("grid", 0, Val::u32(0)),
            ("grid#1", 0, Val::u32(0)),
            ("grid#2", 0, Val::u32(0)),
            ("list", vec_field, Val::UNIT),
            ("tags", vec_field, Val::UNIT),
            ("flag", 0, Val::bool(false)),
            ("transient", 0, Val::u32(0)),
        ],
    );
    let field = |name: &str, slot: u16, form: PersistForm, ty: &[u8], b: &mut ModuleBuilder| {
        PersistFieldSchema {
            name_str_idx: b.add_str(name),
            slot,
            form,
            ty: ty.to_vec(),
        }
    };
    let fields = vec![
        field("big", 3, PersistForm::Slots, &[persist_ty::I64], &mut b),
        field("count", 0, PersistForm::Value, &[persist_ty::I32], &mut b),
        field("flag", 10, PersistForm::Value, &[persist_ty::BOOL], &mut b),
        field(
            "grid",
            5,
            PersistForm::Slots,
            &[persist_ty::ARRAY, 3, 0, 0, 0, persist_ty::U16],
            &mut b,
        ),
        field(
            "limit",
            2,
            PersistForm::Value,
            &[persist_ty::OPTION, persist_ty::U32],
            &mut b,
        ),
        field(
            "list",
            8,
            PersistForm::Slots,
            &[persist_ty::SEQUENCE, persist_ty::I32],
            &mut b,
        ),
        field("name", 1, PersistForm::Value, &[persist_ty::STRING], &mut b),
        field(
            "tags",
            9,
            PersistForm::Slots,
            &[persist_ty::SEQUENCE, persist_ty::STRING],
            &mut b,
        ),
    ];
    let key = b.add_str("prefs");
    b.add_model_persist(ModelPersistSchema {
        model,
        key_str_idx: key,
        root: true,
        fields,
    });

    let constant = |b: &mut ModuleBuilder, val: Val| Inst::new(Op::PushConst, 0, b.add_const(val));
    let store = |field: u16| Inst::new(Op::ModelStoreField, 0, field);
    let mut code = vec![
        Inst::new(Op::VecNew, 0, 1),
        Inst::new(Op::StoreLocal, 0, 0),
        Inst::new(Op::VecNew, 1, 1),
        Inst::new(Op::StoreLocal, 1, 0),
    ];
    if values {
        let hi = Val::const_str(b.add_str("hi"));
        let a = Val::const_str(b.add_str("a"));
        let bb = Val::const_str(b.add_str("b"));
        let bits = BIG as u64;
        code.extend([
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushSmallI32, 0, 4),
            Inst::new(Op::VecPush, 0, 1),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushSmallI32, 0, 5),
            Inst::new(Op::VecPush, 0, 1),
            Inst::new(Op::LoadLocal, 1, 0),
            constant(&mut b, a),
            Inst::new(Op::VecPush, 0, 1),
            Inst::new(Op::LoadLocal, 1, 0),
            constant(&mut b, bb),
            Inst::new(Op::VecPush, 0, 1),
            Inst::new(Op::PushSmallI32, 0, 7),
            store(0),
            constant(&mut b, hi),
            store(1),
            constant(&mut b, Val::u32(9)),
            store(2),
            constant(&mut b, Val::word(bits as u32)),
            store(3),
            constant(&mut b, Val::word((bits >> 32) as u32)),
            store(4),
            constant(&mut b, Val::u32(1)),
            store(5),
            constant(&mut b, Val::u32(2)),
            store(6),
            constant(&mut b, Val::u32(3)),
            store(7),
            constant(&mut b, Val::bool(true)),
            store(10),
        ]);
    }
    code.extend([
        Inst::new(Op::LoadLocal, 0, 0),
        store(8),
        Inst::new(Op::LoadLocal, 1, 0),
        store(9),
        Inst::op(Op::Return),
    ]);
    let slots = FunctionSlots {
        param_slots: 0,
        ret_slots: 0,
        local_slots: 2,
        max_stack: 4,
    };
    let touch = b.add_function_slots(
        "touch",
        FunctionFlags::NONE,
        FunctionSlots {
            local_slots: 0,
            ..slots
        },
        vec![Inst::new(Op::ModelCommit, 0, 0), Inst::op(Op::Return)],
    );
    assert_eq!(touch, 0);
    let eleven = constant(&mut b, Val::i32(11));
    b.add_function_slots(
        "set_count",
        FunctionFlags::NONE,
        FunctionSlots {
            local_slots: 0,
            ..slots
        },
        vec![
            eleven,
            store(0),
            Inst::new(Op::ModelCommit, 0, 0),
            Inst::op(Op::Return),
        ],
    );
    let init = b.add_function_slots("Prefs::init", FunctionFlags::NONE, slots, code);
    b.set_model_init(model, init);
    Module::from_mrvm(b.encode()).expect("valid module")
}

fn app(store: &SharedStore) -> HeadlessApp {
    let mut app = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(store.clone()));
    app
}

fn stored(store: &SharedStore) -> Vec<u8> {
    store.read("prefs").unwrap().expect("a stored record")
}

fn field(world: &World, id: ModuleId, name: &str) -> Val {
    let slot: ModelSlotId = world
        .resource::<VmRuntime>()
        .unwrap()
        .module_model_slots(id)
        .unwrap()[0];
    VmRuntime::read_model_field_named(world, slot, name).unwrap()
}

#[test]
fn a_dynamic_model_saves_the_record_a_generated_one_saves() {
    let native = SharedStore::default();
    let mut native_app = app(&native);
    native_app.add_model(native_prefs()).finish();
    native_app.persistence().save_all().unwrap();

    let dynamic = SharedStore::default();
    let mut vm_app = app(&dynamic);
    VmRuntime::instantiate_module(&mut vm_app.world, &module(true)).unwrap();
    vm_app.persistence().save_all().unwrap();

    assert_eq!(stored(&dynamic), stored(&native));
}

#[test]
fn a_dynamic_model_restores_a_generated_record_and_back() {
    let store = SharedStore::default();
    let mut native_app = app(&store);
    native_app.add_model(native_prefs()).finish();
    native_app.persistence().save_all().unwrap();
    let native_bytes = stored(&store);

    // The dynamic Model starts from its stored record.
    let mut vm_app = app(&store);
    let id = VmRuntime::instantiate_module(&mut vm_app.world, &module(false)).unwrap();
    assert_eq!(field(&vm_app.world, id, "count"), Val::i32(7));
    assert_eq!(field(&vm_app.world, id, "limit"), Val::u32(9));
    assert_eq!(field(&vm_app.world, id, "big"), Val::word(BIG as u32));
    assert_eq!(field(&vm_app.world, id, "grid#2"), Val::u32(3));
    assert_eq!(field(&vm_app.world, id, "flag"), Val::bool(true));

    // A restored record is not pending; a mutation is, and saves the
    // restored values as they were read.
    vm_app.persistence().save_all().unwrap();
    store.0.borrow_mut().remove("prefs").unwrap();
    vm_app.persistence().save_all().unwrap();
    assert!(store.read("prefs").unwrap().is_none());
    VmRuntime::call(&mut vm_app.world, id, FnId(0), &[]).unwrap();
    vm_app.persistence().save_all().unwrap();
    assert_eq!(stored(&store), native_bytes);

    // A generated Model restores what the dynamic one saved.
    VmRuntime::call(&mut vm_app.world, id, FnId(1), &[]).unwrap();
    vm_app.persistence().save_all().unwrap();
    let mut native_app = app(&store);
    let mut empty = native_prefs();
    empty.count = 0;
    empty.list.clear();
    let restored = native_app.add_model(empty).finish();
    assert_eq!(
        restored.snapshot(),
        (
            11,
            vec![4, 5],
            vec![String::from("a"), String::from("b")],
            [1, 2, 3],
            BIG
        )
    );
}

#[test]
fn a_dynamic_model_without_storage_keeps_its_initial_values() {
    let store = SharedStore::default();
    let mut vm_app = app(&store);
    let id = VmRuntime::instantiate_module(&mut vm_app.world, &module(true)).unwrap();
    assert_eq!(field(&vm_app.world, id, "count"), Val::i32(7));
    // A new registration is pending until its first save.
    vm_app.persistence().save_all().unwrap();
    assert!(store.read("prefs").unwrap().is_some());
}

#[test]
fn hot_reload_keeps_a_registration_and_unload_ends_it() {
    let store = SharedStore::default();
    let mut vm_app = app(&store);
    let id = VmRuntime::instantiate_module(&mut vm_app.world, &module(true)).unwrap();
    vm_app.persistence().save_all().unwrap();
    VmRuntime::call(&mut vm_app.world, id, FnId(1), &[]).unwrap();

    // Same key: the live instance keeps its values and its registration,
    // and is saved again after the reload.
    VmRuntime::reload_module(&mut vm_app.world, id, &module(false)).unwrap();
    assert_eq!(field(&vm_app.world, id, "count"), Val::i32(11));
    store.0.borrow_mut().remove("prefs").unwrap();
    vm_app.persistence().save_all().unwrap();
    assert!(store.read("prefs").unwrap().is_some());

    // A generated Model can take the key once the module is gone.
    assert!(VmRuntime::unload(&mut vm_app.world, id));
    store.0.borrow_mut().remove("prefs").unwrap();
    vm_app.persistence().save_all().unwrap();
    assert!(store.read("prefs").unwrap().is_none());
    let native = vm_app.add_model(native_prefs()).finish();
    vm_app.persistence().save_all().unwrap();
    assert_eq!(native.snapshot().0, 7);
    assert!(store.read("prefs").unwrap().is_some());
}

#[test]
fn verification_rejects_malformed_persistence_entries() {
    use mirvm::error::VerifyError;
    use mirvm::format::{VerifyLimits, verify_module};
    let build = |names: [&str; 2], slot: u16, ty: &[u8]| {
        let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::MODELS);
        let model = b.add_model("M", false, &[("a", 0, Val::i32(0)), ("b", 0, Val::i32(0))]);
        let fields = names
            .iter()
            .enumerate()
            .map(|(i, name)| PersistFieldSchema {
                name_str_idx: b.add_str(name),
                slot: if i == 0 { 0 } else { slot },
                form: PersistForm::Slots,
                ty: ty.to_vec(),
            })
            .collect();
        b.add_model_persist(ModelPersistSchema {
            model,
            key_str_idx: ModelPersistSchema::NO_KEY,
            root: true,
            fields,
        });
        verify_module(&b.encode(), &VerifyLimits::default()).map(|_| ())
    };
    assert_eq!(build(["a", "b"], 1, &[persist_ty::I32]), Ok(()));
    let invalid = Err(VerifyError::InvalidModelPersist { index: 0 });
    assert_eq!(build(["b", "a"], 1, &[persist_ty::I32]), invalid);
    assert_eq!(build(["a", "b"], 1, &[persist_ty::I64]), invalid);
    assert_eq!(build(["a", "b"], 1, &[6]), invalid, "no 128-bit integers");
}
