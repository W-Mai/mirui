//! Owned model lists of dynamic modules: `ModelList::*` forward to the
//! native list of the owner's tree, inside a mutating method's update or,
//! outside one, as an update of their own, and item handles are weak.
#![cfg(feature = "std")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::rc::Rc;

use mirui::app::App;
use mirui::core::model::CollectionError;
use mirvm::error::{TrapCode, VmError};
use mirvm::format::{
    CapabilityMask, FunctionFlags, FunctionSlots, Inst, ModelFieldSchema, ModelSchema,
    ModuleBuilder, Op,
};
use mirvm::lang::{NAMESPACE, intrinsic_id};
use mirvm::model::ModelSlotId;
use mirvm::runtime::{FnId, ModuleId, VmLimits, VmRuntime};
use mirvm::val::Val;

const OBSERVED: u16 = ModelFieldSchema::FLAG_OBSERVED;

struct CountingAlloc;

thread_local! {
    static TRACK_ALLOCS: Cell<bool> = const { Cell::new(false) };
    static ALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = TRACK_ALLOCS.try_with(|tracking| {
            if tracking.get() {
                let _ = ALLOC_COUNT.try_with(|count| count.set(count.get() + 1));
            }
        });
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL_ALLOC: CountingAlloc = CountingAlloc;

fn count_allocs<R>(f: impl FnOnce() -> R) -> (R, usize) {
    ALLOC_COUNT.with(|c| c.set(0));
    TRACK_ALLOCS.with(|t| t.set(true));
    let result = f();
    TRACK_ALLOCS.with(|t| t.set(false));
    (result, ALLOC_COUNT.with(Cell::get))
}

type Headless =
    App<mirui::surface::framebuf::FramebufSurface<fn(&[u8], mirui::types::PhysicalRect)>>;

const fn slots(param_slots: u16, ret_slots: u16, local_slots: u16) -> FunctionSlots {
    FunctionSlots {
        param_slots,
        ret_slots,
        local_slots,
        max_stack: 8,
    }
}

/// Functions of [`module`].
const ADD: u16 = 0;
const ADD_OUTSIDE: u16 = 1;
const REMOVE: u16 = 2;
const LEN: u16 = 3;
const GET: u16 = 4;
const BUMP: u16 = 5;
const PAGES: u16 = 6;
const CLEAR: u16 = 7;
const ADD_THEN_FAIL: u16 = 8;
const RESERVE: u16 = 9;
const ROTATE: u16 = 10;
const MOVE: u16 = 11;

/// `Shelf { n, books: ModelList<Book> }` and `Book { pages }`.
fn module() -> Rc<[u8]> {
    let id = |name: &str| intrinsic_id(name).unwrap_or_else(|| panic!("no `{name}`"));
    let mut b = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::MODELS.union(CapabilityMask::ECS_SYSTEMS));
    let shelf = b.add_model("Shelf", false, &[("n", OBSERVED, Val::i32(0))]);
    let book = b.add_model("Book", false, &[("pages", OBSERVED, Val::i32(0))]);
    b.set_model_children(shelf, vec![ModelSchema::CHILD_LIST | book]);
    let dep = b.add_native_dependency(NAMESPACE, 0, 0);
    let try_push = b.add_native_import(dep, id("ModelList::try_push"), 4, 2);
    let remove = b.add_native_import(dep, id("ModelList::remove"), 3, 2);
    let len = b.add_native_import(dep, id("ModelList::len"), 2, 1);
    let get = b.add_native_import(dep, id("ModelList::get"), 3, 2);
    let clear = b.add_native_import(dep, id("ModelList::clear"), 2, 2);
    let reserve = b.add_native_import(dep, id("ModelList::reserve"), 3, 2);
    let rotate = b.add_native_import(dep, id("ModelList::rotate_left"), 3, 2);
    let move_to = b.add_native_import(dep, id("ModelList::move_to"), 4, 2);
    let owner = Inst::new(Op::ReadModelBinding, 0, shelf);
    let list = Inst::new(Op::PushSmallI32, 0, 0);
    let push = [
        owner,
        list,
        Inst::new(Op::PushSmallI32, 0, book),
        Inst::new(Op::LoadLocal, 0, 0),
        Inst::new(Op::NativeCall, 0, try_push),
    ];
    // 0: Shelf::add(pages) -> Result<Book, CollectionError>, `n += 1`.
    let mut code = vec![
        Inst::new(Op::ModelLoadFieldUntracked, 0, 0),
        Inst::new(Op::PushSmallI32, 0, 1),
        Inst::new(
            Op::Arith,
            (mirvm::num::ArithOp::Add as u8) << 4 | mirvm::num::NumKind::I32 as u8,
            0,
        ),
        Inst::new(Op::ModelStoreField, 0, 0),
    ];
    code.extend(push);
    code.extend([
        Inst::new(Op::ModelCommit, 0, Inst::COMMIT_RESULT),
        Inst::op(Op::Ret),
    ]);
    b.add_function_slots("Shelf::add", FunctionFlags::NONE, slots(1, 2, 1), code);
    // 1: add_outside(pages): the same push from a plain function.
    let mut code = push.to_vec();
    code.push(Inst::op(Op::Ret));
    b.add_function_slots("add_outside", FunctionFlags::NONE, slots(1, 2, 1), code);
    // 2: remove(book) -> Result<bool, CollectionError>.
    b.add_function_slots(
        "remove",
        FunctionFlags::NONE,
        slots(1, 2, 1),
        vec![
            owner,
            list,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, remove),
            Inst::op(Op::Ret),
        ],
    );
    // 3: len() -> usize.
    b.add_function_slots(
        "len",
        FunctionFlags::NONE,
        slots(0, 1, 0),
        vec![
            owner,
            list,
            Inst::new(Op::NativeCall, 0, len),
            Inst::op(Op::Ret),
        ],
    );
    // 4: get(index) -> Option<Book>.
    b.add_function_slots(
        "get",
        FunctionFlags::NONE,
        slots(1, 2, 1),
        vec![
            owner,
            list,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, get),
            Inst::op(Op::Ret),
        ],
    );
    // 5: Book::bump(self) -> (), a method of the item the handle names.
    b.add_function_slots(
        "Book::bump",
        FunctionFlags::NONE,
        slots(1, 0, 1),
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0x80, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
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
    // 6: pages(book) -> i32.
    b.add_function_slots(
        "pages",
        FunctionFlags::NONE,
        slots(1, 1, 1),
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0x80, 0),
            Inst::op(Op::Ret),
        ],
    );
    // 7: Shelf::clear() -> Result<(), CollectionError>.
    b.add_function_slots(
        "Shelf::clear",
        FunctionFlags::NONE,
        slots(0, 2, 0),
        vec![
            owner,
            list,
            Inst::new(Op::NativeCall, 0, clear),
            Inst::new(Op::ModelCommit, 0, Inst::COMMIT_RESULT),
            Inst::op(Op::Ret),
        ],
    );
    // 8: Shelf::add_then_fail(pages) -> Result<(), ()>: adds, then `Err`.
    let mut code = push.to_vec();
    code.extend([
        Inst::op(Op::Pop),
        Inst::op(Op::Pop),
        Inst::new(Op::PushSmallI32, 0, 1),
        Inst::new(Op::PushSmallI32, 0, 0),
        Inst::new(Op::ModelCommit, 0, Inst::COMMIT_RESULT),
        Inst::op(Op::Ret),
    ]);
    b.add_function_slots(
        "Shelf::add_then_fail",
        FunctionFlags::NONE,
        slots(1, 2, 1),
        code,
    );
    // 9: reserve(additional) -> Result<(), CollectionError>.
    b.add_function_slots(
        "reserve",
        FunctionFlags::NONE,
        slots(1, 2, 1),
        vec![
            owner,
            list,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, reserve),
            Inst::op(Op::Ret),
        ],
    );
    // 10: rotate(amount) -> Result<(), CollectionError>.
    b.add_function_slots(
        "rotate",
        FunctionFlags::NONE,
        slots(1, 2, 1),
        vec![
            owner,
            list,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, rotate),
            Inst::op(Op::Ret),
        ],
    );
    // 11: move(book, index) -> Result<(), CollectionError>.
    b.add_function_slots(
        "move",
        FunctionFlags::NONE,
        slots(2, 2, 2),
        vec![
            owner,
            list,
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::NativeCall, 0, move_to),
            Inst::op(Op::Ret),
        ],
    );
    Rc::from(b.encode())
}

struct Shelf {
    app: Headless,
    id: ModuleId,
}

impl Shelf {
    fn new() -> Self {
        Self::with_limits(VmLimits::default())
    }

    fn with_limits(limits: VmLimits) -> Self {
        let mut app = App::headless(16, 16);
        app.world
            .insert_resource(VmRuntime::new().with_vm_limits(limits));
        let id = VmRuntime::load_mrvm(&mut app.world, module()).expect("load");
        Self { app, id }
    }

    fn call(&mut self, f: u16, args: &[Val], rets: usize) -> Result<Vec<Val>, VmError> {
        let mut out = vec![Val::UNIT; rets];
        VmRuntime::call_slots(&mut self.app.world, self.id, FnId(f), args, &mut out)?;
        Ok(out)
    }

    fn ok(&mut self, f: u16, args: &[Val]) -> Val {
        let out = self.call(f, args, 2).expect("call");
        assert_eq!(out[0], Val::u32(0), "{out:?}");
        out[1]
    }

    fn err(&mut self, f: u16, args: &[Val]) -> CollectionError {
        let out = self.call(f, args, 2).expect("call");
        assert_eq!(out[0], Val::u32(1), "{out:?}");
        let errors = [
            CollectionError::Capacity,
            CollectionError::Limit,
            CollectionError::Allocation,
            CollectionError::Index,
            CollectionError::Missing,
            CollectionError::IdentityExhausted,
            CollectionError::UnpreparedShape,
            CollectionError::Iterating,
            CollectionError::DuplicateKey,
        ];
        errors[out[1].enum_discriminant().expect("an error") as usize]
    }

    fn len(&mut self) -> u32 {
        self.call(LEN, &[], 1).expect("len")[0]
            .as_u32()
            .expect("usize")
    }

    fn get(&mut self, index: u32) -> Option<Val> {
        let out = self.call(GET, &[Val::u32(index)], 2).expect("get");
        (out[0] == Val::u32(1)).then_some(out[1])
    }

    fn pages(&mut self, book: Val) -> Result<i32, VmError> {
        Ok(self.call(PAGES, &[book], 1)?[0].as_i32().expect("i32"))
    }

    fn rt(&self) -> &VmRuntime {
        self.app.world.resource::<VmRuntime>().expect("runtime")
    }

    /// The shelf's `n` and how often its readers were notified.
    fn n(&self) -> (i32, u32) {
        let rt = self.rt();
        let slot = rt
            .get_model_slot(rt.module_model_slots(self.id).unwrap()[0])
            .unwrap();
        let field = &slot.fields[0];
        (
            field.value.as_i32().unwrap(),
            field
                .signal
                .as_ref()
                .expect("observed field signal")
                .get_untracked(),
        )
    }
}

fn trap(error: VmError) -> TrapCode {
    match error {
        VmError::Trap(info) => info.code,
        other => panic!("not a trap: {other:?}"),
    }
}

#[test]
fn items_are_added_read_and_removed_through_the_native_list() {
    let mut shelf = Shelf::new();
    assert_eq!(shelf.err(ADD, &[Val::i32(3)]), CollectionError::Capacity);
    assert_eq!(shelf.n(), (1, 0), "the method's Err rejects its update");
    assert_eq!(shelf.len(), 0);

    shelf.ok(RESERVE, &[Val::u32(2)]);
    let first = shelf.ok(ADD, &[Val::i32(3)]);
    assert_eq!(shelf.n(), (2, 1));
    let second = shelf.ok(ADD_OUTSIDE, &[Val::i32(5)]);
    assert_eq!(shelf.len(), 2);
    assert_eq!(shelf.get(0), Some(first));
    assert_eq!(shelf.get(1), Some(second));
    assert_eq!(shelf.get(2), None);
    assert_eq!(shelf.pages(first), Ok(3));
    assert_eq!(shelf.pages(second), Ok(5));
    assert_eq!(shelf.err(ADD, &[Val::i32(7)]), CollectionError::Capacity);

    // An item's method updates the item, inside its owner's tree.
    shelf.call(BUMP, &[second], 0).expect("bump");
    assert_eq!(shelf.pages(second), Ok(6));

    shelf.ok(ROTATE, &[Val::u32(1)]);
    assert_eq!(shelf.get(0), Some(second));
    assert_eq!(shelf.err(ROTATE, &[Val::u32(3)]), CollectionError::Index);

    assert_eq!(shelf.ok(REMOVE, &[second]), Val::bool(true));
    assert_eq!(shelf.len(), 1);
    assert_eq!(
        shelf.ok(REMOVE, &[second]),
        Val::bool(false),
        "already gone"
    );
    assert!(
        shelf.pages(second).is_err(),
        "a removed item's handle is stale"
    );

    // `Err` keeps the method's writes (the added item) and publishes none.
    let n = shelf.n();
    shelf.call(ADD_THEN_FAIL, &[Val::i32(9)], 2).expect("call");
    assert_eq!(shelf.len(), 2);
    assert_eq!(shelf.n(), n);

    let cleared = shelf.call(CLEAR, &[], 2).expect("clear");
    assert_eq!(cleared[0], Val::u32(0));
    assert_eq!(shelf.len(), 0);
    assert!(shelf.pages(first).is_err());
}

#[test]
fn a_reused_item_slot_never_answers_an_old_handle() {
    let mut shelf = Shelf::new();
    shelf.ok(RESERVE, &[Val::u32(1)]);
    let old = shelf.ok(ADD_OUTSIDE, &[Val::i32(1)]);
    shelf.ok(REMOVE, &[old]);
    let new = shelf.ok(ADD_OUTSIDE, &[Val::i32(2)]);
    assert_eq!(old.data & 0xffff, new.data & 0xffff, "the slot is reused");
    assert_ne!(old, new);
    // Each operation on a stale item answers as native does for an
    // identity no list holds.
    assert!(shelf.pages(old).is_err());
    assert_eq!(shelf.pages(new), Ok(2));
    assert_eq!(shelf.ok(REMOVE, &[old]), Val::bool(false));
    assert_eq!(
        shelf.err(MOVE, &[old, Val::u32(0)]),
        CollectionError::Missing
    );
    assert!(shelf.call(BUMP, &[old], 0).is_err());
    shelf.ok(MOVE, &[new, Val::u32(0)]);
    assert_eq!(shelf.err(MOVE, &[new, Val::u32(1)]), CollectionError::Index);
}

#[test]
fn item_slots_are_bounded_and_retire_before_their_generation_wraps() {
    // Two declarations and one item.
    let mut shelf = Shelf::with_limits(VmLimits {
        model_slots: 3,
        item_generations: 2,
        ..VmLimits::default()
    });
    shelf.ok(RESERVE, &[Val::u32(2)]);
    let a = shelf.ok(ADD_OUTSIDE, &[Val::i32(1)]);
    assert_eq!(
        shelf.err(ADD_OUTSIDE, &[Val::i32(2)]),
        CollectionError::Allocation
    );
    assert_eq!(shelf.len(), 1);

    shelf.ok(REMOVE, &[a]);
    let b = shelf.ok(ADD_OUTSIDE, &[Val::i32(2)]);
    assert_eq!(a.data & 0xffff, b.data & 0xffff);
    shelf.ok(REMOVE, &[b]);
    // The slot reached its last generation: it retires, and the limit
    // counts it.
    assert_eq!(
        shelf.err(ADD_OUTSIDE, &[Val::i32(3)]),
        CollectionError::Allocation
    );
    assert!(shelf.pages(a).is_err());
    assert!(shelf.pages(b).is_err());
    let slot = ModelSlotId(b.data & 0xffff);
    assert!(
        shelf
            .rt()
            .get_model_slot(slot)
            .unwrap()
            .owner_module
            .is_none()
    );
}

#[test]
fn list_edits_outside_an_update_trap_where_native_ones_panic() {
    let mut shelf = Shelf::new();
    let error = mirui::core::model::with_model_read_only(|| shelf.call(RESERVE, &[Val::u32(1)], 2))
        .unwrap_err();
    assert_eq!(trap(error), TrapCode::ModelNotWritable);
    assert_eq!(shelf.len(), 0);
}

/// Functions of [`nested`].
mod nested_fn {
    pub const ADD_BOOK: u16 = 0;
    pub const CHILD: u16 = 1;
    pub const PAGES: u16 = 2;
    pub const FIELD0: u16 = 3;
    pub const ADD_NOTE: u16 = 4;
    pub const RESERVE: u16 = 5;
    pub const LEN: u16 = 6;
    pub const REMOVE: u16 = 7;
    pub const GET: u16 = 8;
    pub const SHELF: u16 = 9;
    pub const ITEMS: u16 = 10;
    pub const GET_BY_ID: u16 = 11;
    pub const ID_OF: u16 = 12;
}

/// `Shelf { books: ModelList<Book> }`, `Book { [isbn,] pages, cover: Cover,
/// notes: ModelList<Note>[, stamp: Stamp] }`, `Cover { color }`,
/// `Note { text }`, `Stamp { mark: 5 }`.
fn nested(isbn: bool, stamp: bool) -> Rc<[u8]> {
    let id = |name: &str| intrinsic_id(name).unwrap_or_else(|| panic!("no `{name}`"));
    let mut b = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::MODELS.union(CapabilityMask::ECS_SYSTEMS));
    let shelf = b.add_model("Shelf", false, &[("n", OBSERVED, Val::i32(0))]);
    let mut book_fields = vec![("pages", OBSERVED, Val::i32(0))];
    if isbn {
        book_fields.insert(0, ("isbn", OBSERVED, Val::i32(-1)));
    }
    let book = b.add_model("Book", false, &book_fields);
    let cover = b.add_model("Cover", false, &[("color", OBSERVED, Val::i32(0))]);
    let note = b.add_model("Note", false, &[("text", OBSERVED, Val::i32(0))]);
    b.set_model_children(shelf, vec![ModelSchema::CHILD_LIST | book]);
    if stamp {
        let stamp = b.add_model("Stamp", false, &[("mark", OBSERVED, Val::i32(5))]);
        b.set_model_children(book, vec![cover, ModelSchema::CHILD_LIST | note, stamp]);
    } else {
        b.set_model_children(book, vec![cover, ModelSchema::CHILD_LIST | note]);
    }
    let dep = b.add_native_dependency(NAMESPACE, 0, 0);
    let book_slots = 2 + u16::from(isbn);
    let push_book = b.add_native_import(dep, id("ModelList::try_push"), 3 + book_slots, 2);
    let push_note = b.add_native_import(dep, id("ModelList::try_push"), 4, 2);
    let child = b.add_native_import(dep, id("Model::child"), 2, 1);
    let reserve = b.add_native_import(dep, id("ModelList::reserve"), 3, 2);
    let len = b.add_native_import(dep, id("ModelList::len"), 2, 1);
    let remove = b.add_native_import(dep, id("ModelList::remove"), 3, 2);
    let get = b.add_native_import(dep, id("ModelList::get"), 3, 2);
    let items = b.add_native_import(dep, id("ModelList::items"), 2, 1);
    let get_by_id = b.add_native_import(dep, id("ModelList::get_by_id"), 3, 2);
    let id_of = b.add_native_import(dep, id("ModelList::id_of"), 3, 2);
    let local = |i: u8| Inst::new(Op::LoadLocal, i, 0);
    let call = |import| [Inst::new(Op::NativeCall, 0, import), Inst::op(Op::Ret)];
    let mut code = vec![
        Inst::new(Op::ReadModelBinding, 0, shelf),
        Inst::new(Op::PushSmallI32, 0, 0),
        Inst::new(Op::PushSmallI32, 0, book),
    ];
    if isbn {
        code.push(Inst::new(Op::PushSmallI32, 0, 978));
    }
    code.extend([local(0), local(1)]);
    code.extend(call(push_book));
    b.add_function_slots("add_book", FunctionFlags::NONE, slots(2, 2, 2), code);
    let mut code = vec![local(0), local(1)];
    code.extend(call(child));
    b.add_function_slots("child", FunctionFlags::NONE, slots(2, 1, 2), code);
    b.add_function_slots(
        "pages",
        FunctionFlags::NONE,
        slots(1, 1, 1),
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0x80, u16::from(isbn)),
            Inst::op(Op::Ret),
        ],
    );
    b.add_function_slots(
        "field0",
        FunctionFlags::NONE,
        slots(1, 1, 1),
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0x80, 0),
            Inst::op(Op::Ret),
        ],
    );
    let mut code = vec![
        local(0),
        Inst::new(Op::PushSmallI32, 0, 1),
        Inst::new(Op::PushSmallI32, 0, note),
        local(1),
    ];
    code.extend(call(push_note));
    b.add_function_slots("add_note", FunctionFlags::NONE, slots(2, 2, 2), code);
    let mut code = vec![local(0), local(1), local(2)];
    code.extend(call(reserve));
    b.add_function_slots("reserve", FunctionFlags::NONE, slots(3, 2, 3), code);
    let mut code = vec![local(0), local(1)];
    code.extend(call(len));
    b.add_function_slots("len", FunctionFlags::NONE, slots(2, 1, 2), code);
    let mut code = vec![local(0), local(1), local(2)];
    code.extend(call(remove));
    b.add_function_slots("remove", FunctionFlags::NONE, slots(3, 2, 3), code);
    let mut code = vec![local(0), local(1), local(2)];
    code.extend(call(get));
    b.add_function_slots("get", FunctionFlags::NONE, slots(3, 2, 3), code);
    b.add_function_slots(
        "shelf",
        FunctionFlags::NONE,
        slots(0, 1, 0),
        vec![Inst::new(Op::ReadModelBinding, 0, shelf), Inst::op(Op::Ret)],
    );
    for (name, import, params, rets) in [
        ("items", items, 2, 1),
        ("get_by_id", get_by_id, 3, 2),
        ("id_of", id_of, 3, 2),
    ] {
        let mut code: Vec<Inst> = (0..params).map(local).collect();
        code.extend(call(import));
        b.add_function_slots(
            name,
            FunctionFlags::NONE,
            slots(params.into(), rets, params.into()),
            code,
        );
    }
    Rc::from(b.encode())
}

#[test]
fn items_own_instances_and_lists_of_their_own() {
    use nested_fn::*;
    let mut app: Headless = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let id = VmRuntime::load_mrvm(&mut app.world, nested(false, false)).expect("load");
    let call = |app: &mut Headless, f: u16, args: &[Val], rets: usize| {
        let mut out = vec![Val::UNIT; rets];
        VmRuntime::call_slots(&mut app.world, id, FnId(f), args, &mut out).map(|_| out)
    };
    let shelf = call(&mut app, SHELF, &[], 1).unwrap()[0];
    call(&mut app, RESERVE, &[shelf, Val::u32(0), Val::u32(1)], 2).unwrap();
    let added = call(&mut app, ADD_BOOK, &[Val::i32(100), Val::i32(7)], 2).unwrap();
    assert_eq!(added[0], Val::u32(0));
    let book = added[1];
    let cover = call(&mut app, CHILD, &[book, Val::u32(0)], 1).unwrap()[0];
    assert_eq!(call(&mut app, FIELD0, &[cover], 1).unwrap()[0], Val::i32(7));
    assert!(
        call(&mut app, CHILD, &[book, Val::u32(1)], 1).is_err(),
        "a list"
    );

    // The book's own list, the book as its owner.
    call(&mut app, RESERVE, &[book, Val::u32(1), Val::u32(2)], 2).unwrap();
    let note = call(&mut app, ADD_NOTE, &[book, Val::i32(42)], 2).unwrap()[1];
    assert_eq!(
        call(&mut app, LEN, &[book, Val::u32(1)], 1).unwrap()[0],
        Val::u32(1)
    );
    assert_eq!(call(&mut app, FIELD0, &[note], 1).unwrap()[0], Val::i32(42));
    let got = call(&mut app, GET, &[book, Val::u32(1), Val::u32(0)], 2).unwrap();
    assert_eq!(got, [Val::u32(1), note]);

    // A reload that adds a field keeps the items, their values and handles.
    let reloaded = mirvm::Module::from_mrvm(nested(true, false).to_vec()).expect("module");
    VmRuntime::reload_module(&mut app.world, id, &reloaded).expect("reload");
    assert_eq!(call(&mut app, PAGES, &[book], 1).unwrap()[0], Val::i32(100));
    assert_eq!(call(&mut app, FIELD0, &[book], 1).unwrap()[0], Val::i32(-1));
    assert_eq!(call(&mut app, FIELD0, &[note], 1).unwrap()[0], Val::i32(42));
    let second = call(&mut app, ADD_BOOK, &[Val::i32(5), Val::i32(1)], 2).unwrap();
    assert_eq!(
        second[0],
        Val::u32(1),
        "the reserved capacity is the list's"
    );

    // Removing the book drops what it owns.
    let removed = call(&mut app, REMOVE, &[shelf, Val::u32(0), book], 2).unwrap();
    assert_eq!(removed, [Val::u32(0), Val::bool(true)]);
    for gone in [book, cover, note] {
        assert!(call(&mut app, FIELD0, &[gone], 1).is_err());
    }
    // A removed item owns no list any more: using it as an owner traps,
    // as a native handle to it panics.
    for (f, args, rets) in [
        (LEN, &[book, Val::u32(1)][..], 1),
        (RESERVE, &[book, Val::u32(1), Val::u32(1)][..], 2),
        (ADD_NOTE, &[book, Val::i32(1)][..], 2),
        (CHILD, &[book, Val::u32(0)][..], 1),
    ] {
        let error = call(&mut app, f, args, rets).unwrap_err();
        assert!(matches!(error, VmError::Trap(_)), "{error:?}");
    }
    let rt = app.world.resource::<VmRuntime>().unwrap();
    let live = (0..64)
        .filter_map(|i| rt.get_model_slot(ModelSlotId(i)))
        .filter(|slot| slot.owner_module.is_some())
        .count();
    assert_eq!(
        live, 4,
        "the four declarations; every item slot is released"
    );

    assert!(VmRuntime::unload(&mut app.world, id));
    let rt = app.world.resource::<VmRuntime>().unwrap();
    assert!(
        (0..64)
            .filter_map(|i| rt.get_model_slot(ModelSlotId(i)))
            .all(|slot| slot.owner_module.is_none())
    );
}

#[test]
fn a_reload_that_reshapes_the_trees_carries_the_items_over() {
    use nested_fn::*;
    let mut app: Headless = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let id = VmRuntime::load_mrvm(&mut app.world, nested(false, false)).expect("load");
    let call = |app: &mut Headless, f: u16, args: &[Val], rets: usize| {
        let mut out = vec![Val::UNIT; rets];
        VmRuntime::call_slots(&mut app.world, id, FnId(f), args, &mut out).map(|_| out)
    };
    let reload = |app: &mut Headless, stamp: bool| {
        let module = mirvm::Module::from_mrvm(nested(false, stamp).to_vec()).expect("module");
        VmRuntime::reload_module(&mut app.world, id, &module).expect("reload");
    };
    let live = |app: &Headless| {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        (0..64)
            .filter_map(|i| rt.get_model_slot(ModelSlotId(i)))
            .filter(|slot| slot.owner_module.is_some())
            .count()
    };
    let shelf = call(&mut app, SHELF, &[], 1).unwrap()[0];
    call(&mut app, RESERVE, &[shelf, Val::u32(0), Val::u32(2)], 2).unwrap();
    let book = call(&mut app, ADD_BOOK, &[Val::i32(100), Val::i32(7)], 2).unwrap()[1];
    let other = call(&mut app, ADD_BOOK, &[Val::i32(3), Val::i32(1)], 2).unwrap()[1];
    call(&mut app, RESERVE, &[book, Val::u32(1), Val::u32(1)], 2).unwrap();
    let note = call(&mut app, ADD_NOTE, &[book, Val::i32(42)], 2).unwrap()[1];
    let cover = call(&mut app, CHILD, &[book, Val::u32(0)], 1).unwrap()[0];
    assert_eq!(live(&app), 4 + 2 * 2 + 1);

    // Each book gains an owned stamp: the lists keep their items, in
    // order, with their handles, values and what they own.
    reload(&mut app, true);
    assert_eq!(
        call(&mut app, LEN, &[shelf, Val::u32(0)], 1).unwrap()[0],
        Val::u32(2)
    );
    let got = call(&mut app, GET, &[shelf, Val::u32(0), Val::u32(1)], 2).unwrap();
    assert_eq!(got, [Val::u32(1), other]);
    assert_eq!(call(&mut app, PAGES, &[book], 1).unwrap()[0], Val::i32(100));
    assert_eq!(
        call(&mut app, CHILD, &[book, Val::u32(0)], 1).unwrap()[0],
        cover
    );
    assert_eq!(call(&mut app, FIELD0, &[cover], 1).unwrap()[0], Val::i32(7));
    let stamp = call(&mut app, CHILD, &[book, Val::u32(2)], 1).unwrap()[0];
    assert_eq!(call(&mut app, FIELD0, &[stamp], 1).unwrap()[0], Val::i32(5));
    let got = call(&mut app, GET, &[book, Val::u32(1), Val::u32(0)], 2).unwrap();
    assert_eq!(got, [Val::u32(1), note]);
    assert_eq!(call(&mut app, FIELD0, &[note], 1).unwrap()[0], Val::i32(42));
    assert_eq!(live(&app), 5 + 2 * 3 + 1);

    // The stamps go again with their model; the rest stays.
    reload(&mut app, false);
    assert!(call(&mut app, FIELD0, &[stamp], 1).is_err());
    assert_eq!(call(&mut app, FIELD0, &[note], 1).unwrap()[0], Val::i32(42));
    assert_eq!(
        call(&mut app, LEN, &[shelf, Val::u32(0)], 1).unwrap()[0],
        Val::u32(2)
    );
    assert_eq!(live(&app), 4 + 2 * 2 + 1);
    let removed = call(&mut app, REMOVE, &[shelf, Val::u32(0), book], 2).unwrap();
    assert_eq!(removed, [Val::u32(0), Val::bool(true)]);
    assert_eq!(live(&app), 4 + 2);
}

#[test]
fn rows_and_identities_come_from_the_native_list() {
    use mirui::core::model::ModelItemId;
    use mirui::ui::widgets::ListItems;
    use nested_fn::*;
    let mut app: Headless = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let id = VmRuntime::load_mrvm(&mut app.world, nested(false, false)).expect("load");
    let call = |app: &mut Headless, f: u16, args: &[Val], rets: usize| {
        let mut out = vec![Val::UNIT; rets];
        VmRuntime::call_slots(&mut app.world, id, FnId(f), args, &mut out).map(|_| out)
    };
    let native = |app: &Headless, value: Val| {
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_value(id, value)
            .expect("a native value")
    };
    let shelf = call(&mut app, SHELF, &[], 1).unwrap()[0];
    call(&mut app, RESERVE, &[shelf, Val::u32(0), Val::u32(3)], 2).unwrap();
    let first = call(&mut app, ADD_BOOK, &[Val::i32(1), Val::i32(0)], 2).unwrap()[1];
    let second = call(&mut app, ADD_BOOK, &[Val::i32(2), Val::i32(0)], 2).unwrap()[1];

    // The rows a LazyList reads are the native list's, live.
    let rows = call(&mut app, ITEMS, &[shelf, Val::u32(0)], 1).unwrap()[0];
    let rows = native(&app, rows);
    let rows = rows.downcast_ref::<ListItems>().expect("ListItems");
    assert_eq!(rows.len(), 2);
    let again = call(&mut app, ITEMS, &[shelf, Val::u32(0)], 1).unwrap()[0];
    assert!(
        native(&app, again).downcast_ref::<ListItems>() == Some(rows),
        "the same source"
    );
    call(&mut app, ADD_BOOK, &[Val::i32(3), Val::i32(0)], 2).unwrap();
    assert_eq!(rows.len(), 3);

    // Identities: each item's own, and an item by its identity.
    let ids: Vec<ModelItemId> = [first, second]
        .iter()
        .map(|&item| {
            let got = call(&mut app, ID_OF, &[shelf, Val::u32(0), item], 2).unwrap();
            assert_eq!(got[0], Val::u32(1), "Some");
            *native(&app, got[1]).downcast_ref::<ModelItemId>().unwrap()
        })
        .collect();
    assert_ne!(ids[0], ids[1]);
    let first_id = call(&mut app, ID_OF, &[shelf, Val::u32(0), first], 2).unwrap()[1];
    let got = call(&mut app, GET_BY_ID, &[shelf, Val::u32(0), first_id], 2).unwrap();
    assert_eq!(got, [Val::u32(1), first]);

    // A reorder keeps identities; a removed item has none, and its
    // identity names nothing, as native `get_by_id` returns `None`.
    call(&mut app, REMOVE, &[shelf, Val::u32(0), second], 2).unwrap();
    assert_eq!(rows.len(), 2);
    let got = call(&mut app, ID_OF, &[shelf, Val::u32(0), second], 2).unwrap();
    assert_eq!(got[0], Val::u32(0), "None");
    let got = call(&mut app, GET_BY_ID, &[shelf, Val::u32(0), first_id], 2).unwrap();
    assert_eq!(got, [Val::u32(1), first]);
    call(&mut app, REMOVE, &[shelf, Val::u32(0), first], 2).unwrap();
    let got = call(&mut app, GET_BY_ID, &[shelf, Val::u32(0), first_id], 2).unwrap();
    assert_eq!(got[0], Val::u32(0), "None");
    // An item's identity is of its own list only.
    let book = call(&mut app, GET, &[shelf, Val::u32(0), Val::u32(0)], 2).unwrap()[1];
    let got = call(&mut app, ID_OF, &[book, Val::u32(1), book], 2).unwrap();
    assert_eq!(got[0], Val::u32(0), "None");
}

#[test]
fn edits_and_reads_of_existing_items_allocate_nothing() {
    let mut shelf = Shelf::new();
    shelf.ok(RESERVE, &[Val::u32(2)]);
    let a = shelf.ok(ADD, &[Val::i32(1)]);
    shelf.ok(ADD_OUTSIDE, &[Val::i32(2)]);
    let id = shelf.id;
    let world = &mut shelf.app.world;
    let mut run = |f: u16, args: &[Val], out: &mut [Val]| {
        VmRuntime::call_slots(world, id, FnId(f), args, out).expect("call");
    };
    let (mut one, mut two) = ([Val::UNIT; 1], [Val::UNIT; 2]);
    // Warm the runtime's buffers once.
    run(BUMP, &[a], &mut []);
    run(ROTATE, &[Val::u32(1)], &mut two);
    run(REMOVE, &[Val::UNIT], &mut two);
    let ((), allocs) = count_allocs(|| {
        run(BUMP, &[a], &mut []);
        run(LEN, &[], &mut one);
        run(GET, &[Val::u32(1)], &mut two);
        run(PAGES, &[a], &mut one);
        run(ROTATE, &[Val::u32(1)], &mut two);
        run(RESERVE, &[Val::u32(0)], &mut two);
    });
    assert_eq!(allocs, 0);
}

/// Functions of [`walk_module`].
mod walk_fn {
    pub const ADD: u16 = 2;
    pub const ROTATE: u16 = 3;
    pub const BUMP: u16 = 4;
    pub const REMOVE: u16 = 5;
    pub const RESERVE: u16 = 6;
}

/// `Shelf { rows: ModelList<Row> }`, `Row { value }`, and a compose
/// `list` of a `Column` walking the rows by identity, each row a `View`
/// whose width is its row's value.
fn walk_module() -> Rc<[u8]> {
    use mirui::api::{ApiType, NativeApi};
    use mirui::types::Dimension;
    use mirui_schema::api::CallableRef;
    use mirui_schema::prop::PropertyEffectRole;
    use mirvm::format::BlueprintOp;
    let id = |name: &str| intrinsic_id(name).unwrap_or_else(|| panic!("no `{name}`"));
    let mut b = ModuleBuilder::new().with_capabilities(
        CapabilityMask::UI_TREE
            .union(CapabilityMask::MODELS)
            .union(CapabilityMask::ECS_SYSTEMS)
            .union(CapabilityMask::HOST_WRITE),
    );
    let shelf = b.add_model("Shelf", false, &[("n", OBSERVED, Val::i32(0))]);
    let row = b.add_model("Row", false, &[("value", OBSERVED, Val::i32(0))]);
    b.set_model_children(shelf, vec![ModelSchema::CHILD_LIST | row]);
    let dep = b.add_native_dependency(NAMESPACE, 0, 0);
    let try_push = b.add_native_import(dep, id("ModelList::try_push"), 4, 2);
    let rotate = b.add_native_import(dep, id("ModelList::rotate_left"), 3, 2);
    let remove = b.add_native_import(dep, id("ModelList::remove"), 3, 2);
    let reserve = b.add_native_import(dep, id("ModelList::reserve"), 3, 2);
    let mirui_desc = mirui::api::Mirui::description();
    let mirui_dep = b.add_native_dependency("mirui", mirui_desc.version, mirui_desc.fingerprint);
    let widget_spawn_id = |name: &str| {
        mirui_desc
            .callables()
            .find_map(|(id, c)| match c {
                CallableRef::WidgetSpawn(w) if w.name == name => Some(id),
                _ => None,
            })
            .unwrap()
    };
    let dim_slots = <Dimension as ApiType>::SLOTS as u16;
    let dim_px_id = mirui_desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::Method { owner, item }
                if owner.self_ty == <Dimension as ApiType>::TY && item.name == "px" =>
            {
                Some(id)
            }
            _ => None,
        })
        .unwrap();
    let width_apply_id = mirui_desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::CommonPropApply(p) if p.name == "width" => Some(id),
            _ => None,
        })
        .unwrap();
    let dim_px = b.add_native_import(mirui_dep, dim_px_id, 1, dim_slots);
    let width_apply = b.add_native_import(mirui_dep, width_apply_id, 2 + dim_slots, 0);
    let view_spawn_imp = b.add_native_import(mirui_dep, widget_spawn_id("View"), 1, 1);
    let col_spawn_imp = b.add_native_import(mirui_dep, widget_spawn_id("Column"), 1, 1);
    let owner = Inst::new(Op::ReadModelBinding, 0, shelf);
    let list = Inst::new(Op::PushSmallI32, 0, 0);
    let local = |i: u8| Inst::new(Op::LoadLocal, i, 0);
    let owner_fn = b.add_function_slots(
        "owner",
        FunctionFlags::NONE,
        slots(0, 1, 0),
        vec![owner, Inst::op(Op::Ret)],
    );
    let width = b.add_function_slots(
        "width",
        FunctionFlags::EFFECT,
        slots(2, 0, 3),
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LoadComposeArg, 0, 0),
            Inst::new(Op::StoreLocal, 2, 0),
            Inst::new(Op::ModelLoadField, 0x80 | 2, 0),
            Inst::new(Op::NativeCall, 0, dim_px),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::NativeCall, 0, width_apply),
            Inst::op(Op::Ret),
        ],
    );
    let edit = |import, args: &[Inst]| {
        let mut code = vec![owner, list];
        code.extend_from_slice(args);
        code.extend([Inst::new(Op::NativeCall, 0, import), Inst::op(Op::Ret)]);
        code
    };
    b.add_function_slots(
        "add",
        FunctionFlags::NONE,
        slots(1, 2, 1),
        edit(try_push, &[Inst::new(Op::PushSmallI32, 0, row), local(0)]),
    );
    b.add_function_slots(
        "rotate",
        FunctionFlags::NONE,
        slots(0, 2, 0),
        edit(rotate, &[Inst::new(Op::PushSmallI32, 0, 1)]),
    );
    b.add_function_slots(
        "Row::bump",
        FunctionFlags::NONE,
        slots(1, 0, 1),
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0x80, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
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
    b.add_function_slots(
        "remove",
        FunctionFlags::NONE,
        slots(1, 2, 1),
        edit(remove, &[local(0)]),
    );
    b.add_function_slots(
        "reserve",
        FunctionFlags::NONE,
        slots(1, 2, 1),
        edit(reserve, &[local(0)]),
    );
    let spawn_view = b.add_function(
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
    let spawn_col = b.add_function(
        "spawn_col",
        FunctionFlags::NONE,
        1,
        1,
        2,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, col_spawn_imp),
            Inst::op(Op::ReturnVal),
        ],
    );
    let row_bp = b.add_blueprint(vec![
        BlueprintOp::SpawnNative { fn_idx: spawn_view },
        BlueprintOp::BindNativeProp {
            fn_idx: width,
            role: PropertyEffectRole::Ordinary,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);
    let list_bp = b.add_blueprint(vec![
        BlueprintOp::SpawnNative { fn_idx: spawn_col },
        BlueprintOp::BindListWalk {
            owner_fn_idx: owner_fn,
            list: 0,
            item_bp_idx: row_bp,
            var_arg_idx: 0,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);
    b.add_function(
        "list",
        FunctionFlags::COMPOSE,
        1,
        1,
        1,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, list_bp),
            Inst::op(Op::ReturnVal),
        ],
    );
    Rc::from(b.encode())
}

#[test]
fn a_list_walk_keeps_rows_by_identity_through_the_native_keyed_rows() {
    use mirui::core::reactive::flush_signal_dirty;
    use mirui::types::Dimension;
    use mirui::ui::{Children, Parent, Style};
    use walk_fn::*;
    let mut app: Headless = App::headless(32, 32);
    let root = app.spawn_root().id();
    let id = VmRuntime::load_mrvm(&mut app.world, walk_module()).expect("load");
    let call = |app: &mut Headless, f: u16, args: &[Val], rets: usize| {
        let mut out = vec![Val::UNIT; rets];
        VmRuntime::call_slots(&mut app.world, id, FnId(f), args, &mut out).map(|_| out)
    };
    call(&mut app, RESERVE, &[Val::u32(4)], 2).unwrap();
    let items: Vec<Val> = (1..=3)
        .map(|value| call(&mut app, ADD, &[Val::i32(value)], 2).unwrap()[1])
        .collect();
    VmRuntime::mount(&mut app.world, root, id, "list", &[]).unwrap();
    flush_signal_dirty(&mut app.world);
    let list = app.world.get::<Children>(root).unwrap().0[0];
    let children = |app: &Headless| app.world.get::<Children>(list).unwrap().0.clone();
    let width = |app: &Headless, row| app.world.get::<Style>(row).unwrap().layout.width;
    let original = children(&app);
    assert_eq!(original.len(), 3);
    for (row, value) in original.iter().zip(1..) {
        assert_eq!(width(&app, *row), Dimension::px(value));
    }

    // Reorders and in-place edits keep every row and allocate nothing.
    let mut out = [Val::UNIT; 2];
    let (_, allocations) = count_allocs(|| {
        for _ in 0..12 {
            VmRuntime::call_slots(&mut app.world, id, FnId(ROTATE), &[], &mut out).unwrap();
            flush_signal_dirty(&mut app.world);
        }
    });
    assert_eq!(allocations, 0);
    assert_eq!(children(&app), original);
    call(&mut app, ROTATE, &[], 2).unwrap();
    flush_signal_dirty(&mut app.world);
    assert_eq!(children(&app), [original[1], original[2], original[0]]);
    // The first edit sizes the update's buffers.
    call(&mut app, BUMP, &[items[0]], 0).unwrap();
    flush_signal_dirty(&mut app.world);
    let (_, allocations) = count_allocs(|| {
        VmRuntime::call_slots(&mut app.world, id, FnId(BUMP), &[items[0]], &mut []).unwrap();
        flush_signal_dirty(&mut app.world);
    });
    assert_eq!(allocations, 0);
    assert_eq!(width(&app, original[0]), Dimension::px(3));

    // A removed item's row retires; a new item gets a new row in place.
    call(&mut app, REMOVE, &[items[1]], 2).unwrap();
    flush_signal_dirty(&mut app.world);
    assert!(!app.world.is_alive(original[1]));
    assert_eq!(children(&app), [original[2], original[0]]);
    call(&mut app, ADD, &[Val::i32(9)], 2).unwrap();
    flush_signal_dirty(&mut app.world);
    let now = children(&app);
    assert_eq!(&now[..2], [original[2], original[0]]);
    assert!(!original.contains(&now[2]));
    assert_eq!(width(&app, now[2]), Dimension::px(9));
    for row in &now {
        assert_eq!(app.world.get::<Parent>(*row).unwrap().0, list);
    }
}
