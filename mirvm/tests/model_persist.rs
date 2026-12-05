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

// ------------------------------------------------------------ owned lists

#[model(persistence)]
#[derive(Default)]
struct Cover {
    #[persist]
    #[observe]
    color: i32,
}

#[model(persistence)]
#[derive(Default)]
struct Note {
    #[persist]
    #[observe]
    text: i32,
}

#[model(persistence)]
struct Book {
    #[persist]
    #[observe]
    pages: i32,
    #[persist]
    cover: model!(owned Cover),
    #[persist]
    notes: model!(owned mirui::core::model::ModelList<Note>),
}

#[model(persistence(key = "shelf"))]
struct Shelf {
    #[persist]
    #[observe]
    n: i32,
    #[persist]
    books: model!(owned mirui::core::model::ModelList<Book>),
}

impl Default for Book {
    fn default() -> Self {
        book(0, 0, &[])
    }
}

#[model]
impl Cover {}
#[model]
impl Note {}
#[model]
impl Book {}
#[model]
impl Shelf {}

fn book(pages: i32, color: i32, notes: &[i32]) -> Book {
    let mut list = mirui::core::model::ModelList::new();
    list.load(notes.iter().map(|&text| Note { text })).unwrap();
    Book {
        pages,
        cover: Cover { color }.into(),
        notes: list.into(),
    }
}

/// The shelf both sides start from: two books, the first with one note.
/// `extra` is a note added to the second book.
fn native_shelf(extra: Option<i32>) -> Shelf {
    let mut books = mirui::core::model::ModelList::new();
    books
        .load([book(100, 7, &[42]), book(5, 1, extra.as_slice())])
        .unwrap();
    Shelf {
        n: 3,
        books: books.into(),
    }
}

/// Functions of [`shelf_module`].
mod shelf_fn {
    pub const SHELF: u16 = 0;
    pub const ADD_BOOK: u16 = 1;
    pub const ADD_NOTE: u16 = 2;
    pub const LEN: u16 = 3;
    pub const GET: u16 = 4;
    pub const CHILD: u16 = 5;
    pub const FIELD0: u16 = 6;
    pub const RESERVE: u16 = 7;
}

/// [`Shelf`] as a dynamic module, its lists empty until functions fill
/// them.
fn shelf_module() -> Module {
    Module::from_mrvm(shelf_bytes_with(0, true)).expect("valid module")
}

/// [`shelf_module`]'s bytes, `books` saved from the shelf's child `books`
/// and `Book` saved (`book_saved`) or not.
fn shelf_bytes_with(books: u16, book_saved: bool) -> Vec<u8> {
    use mirvm::format::ModelSchema;
    use mirvm::lang::{NAMESPACE, intrinsic_id};
    let id = |name: &str| intrinsic_id(name).unwrap_or_else(|| panic!("no `{name}`"));
    let observed = ModelFieldSchema::FLAG_OBSERVED;
    let mut b = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::MODELS.union(CapabilityMask::ECS_SYSTEMS));
    let shelf = b.add_model("Shelf", false, &[("n", observed, Val::i32(3))]);
    let book = b.add_model("Book", false, &[("pages", observed, Val::i32(0))]);
    let cover = b.add_model("Cover", false, &[("color", observed, Val::i32(0))]);
    let note = b.add_model("Note", false, &[("text", observed, Val::i32(0))]);
    b.set_model_children(shelf, vec![ModelSchema::CHILD_LIST | book]);
    b.set_model_children(book, vec![cover, ModelSchema::CHILD_LIST | note]);
    let field = |b: &mut ModuleBuilder, name: &str, slot: u16, ty: Vec<u8>| PersistFieldSchema {
        name_str_idx: b.add_str(name),
        slot,
        form: PersistForm::Value,
        ty,
    };
    let of = |code: u8, model: u16| {
        let mut ty = vec![code];
        ty.extend_from_slice(&model.to_le_bytes());
        ty
    };
    let fields = vec![
        field(&mut b, "books", books, of(persist_ty::MODEL_LIST, book)),
        field(&mut b, "n", 0, vec![persist_ty::I32]),
    ];
    let key = b.add_str("shelf");
    b.add_model_persist(ModelPersistSchema {
        model: shelf,
        key_str_idx: key,
        root: true,
        fields,
    });
    let fields = vec![
        field(&mut b, "cover", 0, of(persist_ty::RECORD, cover)),
        field(&mut b, "notes", 1, of(persist_ty::MODEL_LIST, note)),
        field(&mut b, "pages", 0, vec![persist_ty::I32]),
    ];
    let book_entry = book_saved.then_some((book, fields));
    for (model, fields) in book_entry.into_iter().chain([
        (
            cover,
            vec![field(&mut b, "color", 0, vec![persist_ty::I32])],
        ),
        (note, vec![field(&mut b, "text", 0, vec![persist_ty::I32])]),
    ]) {
        b.add_model_persist(ModelPersistSchema {
            model,
            key_str_idx: ModelPersistSchema::NO_KEY,
            root: false,
            fields,
        });
    }
    let dep = b.add_native_dependency(NAMESPACE, 0, 0);
    let push_book = b.add_native_import(dep, id("ModelList::try_push"), 5, 2);
    let push_note = b.add_native_import(dep, id("ModelList::try_push"), 4, 2);
    let len = b.add_native_import(dep, id("ModelList::len"), 2, 1);
    let get = b.add_native_import(dep, id("ModelList::get"), 3, 2);
    let child = b.add_native_import(dep, id("Model::child"), 2, 1);
    let reserve = b.add_native_import(dep, id("ModelList::reserve"), 3, 2);
    let slots = |params: u16, rets: u16| FunctionSlots {
        param_slots: params,
        ret_slots: rets,
        local_slots: params,
        max_stack: 8,
    };
    let local = |i: u8| Inst::new(Op::LoadLocal, i, 0);
    let call = |import| [Inst::new(Op::NativeCall, 0, import), Inst::op(Op::Ret)];
    b.add_function_slots(
        "shelf",
        FunctionFlags::NONE,
        slots(0, 1),
        vec![Inst::new(Op::ReadModelBinding, 0, shelf), Inst::op(Op::Ret)],
    );
    let mut code = vec![
        Inst::new(Op::ReadModelBinding, 0, shelf),
        Inst::new(Op::PushSmallI32, 0, 0),
        Inst::new(Op::PushSmallI32, 0, book),
        local(0),
        local(1),
    ];
    code.extend(call(push_book));
    b.add_function_slots("add_book", FunctionFlags::NONE, slots(2, 2), code);
    let mut code = vec![
        local(0),
        Inst::new(Op::PushSmallI32, 0, 1),
        Inst::new(Op::PushSmallI32, 0, note),
        local(1),
    ];
    code.extend(call(push_note));
    b.add_function_slots("add_note", FunctionFlags::NONE, slots(2, 2), code);
    for (name, import, params, rets) in [
        ("len", len, 2, 1),
        ("get", get, 3, 2),
        ("child", child, 2, 1),
    ] {
        let mut code: Vec<Inst> = (0..params).map(|i| local(i as u8)).collect();
        code.extend(call(import));
        b.add_function_slots(name, FunctionFlags::NONE, slots(params, rets), code);
    }
    b.add_function_slots(
        "field0",
        FunctionFlags::NONE,
        slots(1, 1),
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0x80, 0),
            Inst::op(Op::Ret),
        ],
    );
    let mut code: Vec<Inst> = (0..3).map(local).collect();
    code.extend(call(reserve));
    b.add_function_slots("reserve", FunctionFlags::NONE, slots(3, 2), code);
    b.encode()
}

#[test]
fn verification_rejects_a_saved_list_that_names_no_saved_list() {
    use mirvm::error::VerifyError;
    use mirvm::format::{VerifyLimits, verify_module};
    let verify = |bytes: Vec<u8>| verify_module(&bytes, &VerifyLimits::default()).map(|_| ());
    assert_eq!(verify(shelf_bytes_with(0, true)), Ok(()));
    assert!(matches!(
        verify(shelf_bytes_with(1, true)),
        Err(VerifyError::InvalidModelPersist { .. })
    ));
    assert!(matches!(
        verify(shelf_bytes_with(0, false)),
        Err(VerifyError::InvalidModelPersist { .. })
    ));
}

fn call(app: &mut HeadlessApp, id: ModuleId, f: u16, args: &[Val], rets: usize) -> Vec<Val> {
    let mut out = vec![Val::UNIT; rets];
    VmRuntime::call_slots(&mut app.world, id, FnId(f), args, &mut out).expect("call");
    out
}

fn shelf_bytes(store: &SharedStore) -> Vec<u8> {
    store.read("shelf").unwrap().expect("a stored shelf")
}

fn saved_native_shelf(extra: Option<i32>) -> Vec<u8> {
    let store = SharedStore::default();
    let mut native_app = app(&store);
    native_app.add_model(native_shelf(extra)).finish();
    native_app.persistence().save_all().unwrap();
    shelf_bytes(&store)
}

#[test]
fn a_dynamic_owned_list_saves_the_items_a_generated_one_saves() {
    use shelf_fn::*;
    let store = SharedStore::default();
    let mut vm_app = app(&store);
    let id = VmRuntime::instantiate_module(&mut vm_app.world, &shelf_module()).unwrap();
    let shelf = call(&mut vm_app, id, SHELF, &[], 1)[0];
    call(
        &mut vm_app,
        id,
        RESERVE,
        &[shelf, Val::u32(0), Val::u32(2)],
        2,
    );
    let first = call(&mut vm_app, id, ADD_BOOK, &[Val::i32(100), Val::i32(7)], 2);
    assert_eq!(first[0], Val::u32(0));
    call(
        &mut vm_app,
        id,
        RESERVE,
        &[first[1], Val::u32(1), Val::u32(1)],
        2,
    );
    call(&mut vm_app, id, ADD_NOTE, &[first[1], Val::i32(42)], 2);
    call(&mut vm_app, id, ADD_BOOK, &[Val::i32(5), Val::i32(1)], 2);
    vm_app.persistence().save_all().unwrap();
    assert_eq!(shelf_bytes(&store), saved_native_shelf(None));
}

#[test]
fn a_dynamic_owned_list_restores_generated_items_and_back() {
    use shelf_fn::*;
    let store = SharedStore::default();
    store
        .0
        .borrow_mut()
        .write("shelf", &saved_native_shelf(None))
        .unwrap();

    // The dynamic shelf starts with the stored books and what they own.
    let mut vm_app = app(&store);
    let id = VmRuntime::instantiate_module(&mut vm_app.world, &shelf_module()).unwrap();
    let shelf = call(&mut vm_app, id, SHELF, &[], 1)[0];
    assert_eq!(
        call(&mut vm_app, id, LEN, &[shelf, Val::u32(0)], 1)[0],
        Val::u32(2)
    );
    let first = call(&mut vm_app, id, GET, &[shelf, Val::u32(0), Val::u32(0)], 2);
    assert_eq!(first[0], Val::u32(1));
    let first = first[1];
    assert_eq!(call(&mut vm_app, id, FIELD0, &[first], 1)[0], Val::i32(100));
    let cover = call(&mut vm_app, id, CHILD, &[first, Val::u32(0)], 1)[0];
    assert_eq!(call(&mut vm_app, id, FIELD0, &[cover], 1)[0], Val::i32(7));
    assert_eq!(
        call(&mut vm_app, id, LEN, &[first, Val::u32(1)], 1)[0],
        Val::u32(1)
    );
    let note = call(&mut vm_app, id, GET, &[first, Val::u32(1), Val::u32(0)], 2)[1];
    assert_eq!(call(&mut vm_app, id, FIELD0, &[note], 1)[0], Val::i32(42));
    let second = call(&mut vm_app, id, GET, &[shelf, Val::u32(0), Val::u32(1)], 2)[1];
    assert_eq!(call(&mut vm_app, id, FIELD0, &[second], 1)[0], Val::i32(5));

    // A restored list is not pending; an edit is, and saves what a
    // generated Model with the same edit saves.
    store.0.borrow_mut().remove("shelf").unwrap();
    vm_app.persistence().save_all().unwrap();
    assert!(store.read("shelf").unwrap().is_none());
    call(
        &mut vm_app,
        id,
        RESERVE,
        &[second, Val::u32(1), Val::u32(1)],
        2,
    );
    let added = call(&mut vm_app, id, ADD_NOTE, &[second, Val::i32(9)], 2);
    assert_eq!(added[0], Val::u32(0), "Ok");
    vm_app.persistence().save_all().unwrap();
    assert_eq!(shelf_bytes(&store), saved_native_shelf(Some(9)));

    // A generated Model restores what the dynamic one saved.
    let mut native_app = app(&store);
    let empty = Shelf {
        n: 0,
        books: mirui::core::model::ModelList::new().into(),
    };
    let restored = native_app.add_model(empty).finish();
    let books = restored.books();
    assert_eq!(restored.n(), 3);
    assert_eq!(books.len(), 2);
    assert_eq!(books.get(0).unwrap().cover().color(), 7);
    assert_eq!(books.get(0).unwrap().notes().get(0).unwrap().text(), 42);
    assert_eq!(books.get(1).unwrap().pages(), 5);
    assert_eq!(books.get(1).unwrap().notes().get(0).unwrap().text(), 9);

    // Unloading releases every restored item slot.
    assert!(VmRuntime::unload(&mut vm_app.world, id));
    let rt = vm_app.world.resource::<VmRuntime>().unwrap();
    assert!(
        (0..64)
            .filter_map(|i| rt.get_model_slot(ModelSlotId(i)))
            .all(|slot| slot.owner_module.is_none())
    );
}
