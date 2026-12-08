//! End-to-end native-vs-VM conformance, reactive UI `walk`, persistence,
//! hot-reload, and compile-time rejection tests for `ModelList<M>`.

mod support;

use std::cell::RefCell;
use std::rc::Rc;

use mircc::Compiler;
use mirui::app::App;
use mirui::core::persistence::PersistencePlugin;
use mirui::core::storage::{MemoryStorage, Storage, StorageError, WriteOutcome};
use mirui::ecs::Entity;
use mirui::ui::{Children, IdMap};
use mirvm::model::ModelSlotId;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::val::Val;
use support::Headless;
use support::conformance::{compile, dump_tree};

fn read_model_str(app: &Headless, slot: ModelSlotId, field: &str) -> String {
    let val = app.read_model_field(slot, field).unwrap();
    let sid = val
        .as_string_slot()
        .unwrap_or_else(|_| panic!("field `{field}` was not a string slot: {val:?}"));
    app.world
        .resource::<VmRuntime>()
        .unwrap()
        .read_string_slot(sid)
        .unwrap()
        .to_string()
}

// ---------------------------------------------------------------------------
// 1. All 14 ModelList methods + nested owned child / nested list + iterators
// ---------------------------------------------------------------------------

crate::dual_module!(ops_mod {
    use mirui::core::model::{CollectionError, ModelList, ModelListHandle};
    use mirui::ui::widgets::lazy_list::ListItems;

    #[model]
    pub struct Note {
        #[observe]
        pub tag: String,
        #[observe]
        pub weight: i32,
    }

    #[model]
    impl Note {
        pub fn new(tag: &str, weight: i32) -> Self {
            Self {
                tag: String::from(tag),
                weight,
            }
        }

        pub fn bump(&mut self) {
            self.weight += 1;
        }
    }

    #[model]
    pub struct Meta {
        #[observe]
        pub edition: i32,
    }

    #[model]
    impl Meta {
        pub fn new(edition: i32) -> Self {
            Self { edition }
        }

        pub fn next_edition(&mut self) {
            self.edition += 1;
        }
    }

    #[model]
    pub struct Book {
        #[observe]
        pub title: String,
        #[observe]
        pub pages: i32,
        pub scores: Vec<i32>,
        pub meta: model!(owned Meta),
        pub notes: model!(owned ModelList<Note>),
    }

    #[model]
    impl Book {
        pub fn new(title: &str, pages: i32, edition: i32) -> Self {
            Self {
                title: String::from(title),
                pages,
                scores: vec![pages, pages * 2],
                meta: Meta::new(edition).into(),
                notes: ModelList::new().into(),
            }
        }

        pub fn bump(&mut self, delta: i32) {
            self.pages += delta;
            self.meta.next_edition();
        }

        pub fn add_note(&mut self, tag: &str, weight: i32) {
            if self.notes.reserve(1).is_ok() {
                let _ = self.notes.try_push(Note::new(tag, weight));
            }
        }

        pub fn note_sum(&self) -> i32 {
            let mut sum = 0;
            for n in self.notes.iter() {
                sum += n.weight();
            }
            sum
        }

        pub fn summary(&self) -> String {
            format!(
                "{}:{}:e{}:n{}",
                self.title,
                self.pages,
                self.meta.edition(),
                self.note_sum()
            )
        }
    }

    #[model(export)]
    pub struct Shelf {
        #[observe]
        pub trace: String,
        #[observe]
        pub last_count: i32,
        pub books: model!(owned ModelList<Book>),
        pub archive: model!(owned ModelList<Book>),
    }

    #[model]
    impl Shelf {
        pub fn new() -> Self {
            let mut books = ModelList::with_capacity(2);
            let _ = books.try_push(Book::new("alpha", 10, 1));
            let _ = books.try_push(Book::new("beta", 20, 2));
            Self {
                trace: String::new(),
                last_count: 2,
                books: books.into(),
                archive: ModelList::new().into(),
            }
        }

        pub fn run_all_ops(&mut self) {
            let mut log = String::new();

            // Capacity error on full list returns untouched item.
            match self.books.try_push(Book::new("overflow", 99, 1)) {
                Err((CollectionError::Capacity, returned)) => {
                    log.push_str(&format!("cap:{}:{};", returned.title, returned.pages));
                }
                _ => log.push_str("cap:unexpected;"),
            }

            // reserve + try_push + try_insert (valid & Index error).
            self.books.reserve(3).unwrap();
            let id_gamma = match self.books.try_push(Book::new("gamma", 30, 3)) {
                Ok(id) => id,
                Err(_) => panic!("push gamma"),
            };
            match self.books.try_insert(99, Book::new("bad_idx", 1, 1)) {
                Err((CollectionError::Index, returned)) => {
                    log.push_str(&format!("ins_idx:{};", returned.title));
                }
                _ => log.push_str("ins_idx:unexpected;"),
            }
            let id_zero = match self.books.try_insert(0, Book::new("zero", 5, 1)) {
                Ok(id) => id,
                Err(_) => panic!("insert zero"),
            };

            // get, get_mut, get_by_id, get_by_id_mut, entries() (exercises id_of), nested child & list.
            if let Some(first) = self.books.get_mut(0) {
                first.bump(2);
                first.add_note("extra", 3);
            }
            if let Some(g) = self.books.get_by_id_mut(id_gamma) {
                g.bump(5);
            }
            let mut first_id_matches = false;
            for (eid, b) in self.books.entries() {
                if eid == id_zero && b.title() == "zero" {
                    first_id_matches = true;
                }
            }
            let archive_empty = self.archive.is_empty();
            log.push_str(&format!("id_ok:{first_id_matches}:{archive_empty};"));

            // swap (valid & out-of-bounds)
            self.books.swap(0, 1).unwrap();
            let swap_err = matches!(self.books.swap(0, 99), Err(CollectionError::Index));
            log.push_str(&format!("swap_err:{swap_err};"));

            // move_to (valid & Index error)
            self.books.move_to(id_gamma, 0).unwrap();
            let move_idx_err = matches!(
                self.books.move_to(id_gamma, 99),
                Err(CollectionError::Index)
            );
            log.push_str(&format!("move_idx:{move_idx_err};"));

            // rotate_left (valid & out-of-bounds)
            self.books.rotate_left(1).unwrap();
            let rot_err = matches!(self.books.rotate_left(99), Err(CollectionError::Index));
            log.push_str(&format!("rot_err:{rot_err};"));

            // Snapshot order after structural edits via iter().
            log.push_str("order:");
            for b in self.books.iter() {
                log.push_str(&b.summary());
                log.push(',');
            }
            log.push(';');

            // iter_mut() updates all items in place.
            for b in self.books.iter_mut() {
                b.bump(1);
            }

            // remove returns extracted value with String + Vec + nested child intact.
            if let Some(removed) = self.books.remove(id_zero) {
                log.push_str(&format!(
                    "rm:{}:{}:s{}:m{}:n{};",
                    removed.title,
                    removed.pages,
                    removed.scores.len(),
                    removed.meta.edition(),
                    removed.notes.len()
                ));
            }
            // Removing already-removed id returns None, move_to returns Missing.
            let rm_again = self.books.remove(id_zero).is_none();
            let move_missing = matches!(
                self.books.move_to(id_zero, 0),
                Err(CollectionError::Missing)
            );
            log.push_str(&format!("missing:{rm_again}:{move_missing};"));

            // retain keeps items with pages > 15.
            self.books.retain(|b| b.pages() > 15);
            log.push_str(&format!("after_retain:{};", self.books.len()));
            for b in self.books.iter() {
                log.push_str(&format!("{}={},", b.title(), b.pages()));
            }
            log.push(';');

            // clear empties the list.
            self.books.clear();
            log.push_str(&format!(
                "cleared:{}:{};",
                self.books.len(),
                self.books.is_empty()
            ));

            self.last_count = self.books.len() as i32;
            self.trace = log;
        }
    }

    fn exercise_handle(books: ModelListHandle<Book>) -> i32 {
        let _ = books.reserve(4);
        let id1 = match books.try_push(Book::new("handle_a", 42, 1)) {
            Ok(id) => id,
            Err(_) => panic!("handle try_push 1"),
        };
        let id2 = match books.try_insert(0, Book::new("handle_b", 10, 1)) {
            Ok(id) => id,
            Err(_) => panic!("handle try_insert 2"),
        };
        let _ = books.swap(0, 1);
        let _ = books.rotate_left(1);
        let _ = books.move_to(id1, 0);
        if let Some(b) = books.get_by_id(id1) {
            b.bump(1);
        }
        let removed_pages = match books.remove(id2) {
            Ok(Some(b)) => b.pages,
            _ => -1,
        };
        let _ = books.retain(|b| b.pages() > 0);
        let mut handle_count: i32 = 0;
        for (eid, b) in books.entries() {
            if eid == id1 {
                handle_count = b.pages() + removed_pages;
            }
        }
        let _ = books.clear();
        let _ = books.try_push(Book::new("final", handle_count, 1));
        handle_count
    }

    /// Exercise `ModelListHandle<Book>` + `ListItems::from` + `entries()` outside `#[model] impl`.
    #[compose(export)]
    pub fn list_view(shelf: model!(Shelf)) -> Entity {
        let handle_count = exercise_handle(shelf.books());
        ui! {
            Column (id: "root") {
                Text (id: "handle_count", capacity: 16, "{}", handle_count)
                LazyList (
                    id: "lazy",
                    items: ListItems::from(shelf.books()),
                    item_extent: 20,
                    width: 120,
                    height: 60,
                )
            }
        }
    }
});

#[test]
fn all_fourteen_model_list_operations_match_native() {
    let module = compile(ops_mod::SOURCE).unwrap_or_else(|e| panic!("compile failed: {e}"));

    let mut native: Headless = App::headless(240, 240);
    native.with_default_widgets().with_default_systems();
    let native_root = native.spawn_root().id();
    let shelf = native.add_model(ops_mod::Shelf::new()).finish();
    shelf.run_all_ops();
    let native_trace = shelf.trace();
    native.compose(native_root, ops_mod::list_view(shelf.clone()));
    native.step();
    native.step();

    let mut vm: Headless = App::headless(240, 240);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    let slot = vm.module_model_slot(id, "Shelf").unwrap();
    vm.call_model_method(id, slot, "run_all_ops", &[]).unwrap();
    let vm_trace = read_model_str(&vm, slot, "trace");

    assert_eq!(vm_trace, native_trace);
    assert!(vm_trace.contains("cap:overflow:99;"));
    assert!(vm_trace.contains("ins_idx:bad_idx;"));
    assert!(vm_trace.contains("id_ok:true:true;"));
    assert!(vm_trace.contains("swap_err:true;"));
    assert!(vm_trace.contains("move_idx:true;"));
    assert!(vm_trace.contains("rot_err:true;"));
    assert!(vm_trace.contains("rm:zero:8:s2:m3:n1;"));
    assert!(vm_trace.contains("missing:true:true;"));
    assert!(vm_trace.contains("cleared:0:true;"));

    VmRuntime::mount(&mut vm.world, vm_root, id, "list_view", &[]).unwrap();
    vm.step();
    vm.step();
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root)
    );
}

// ---------------------------------------------------------------------------
// 2. Reactive UI `walk` over ModelList + row identity preservation
// ---------------------------------------------------------------------------

crate::dual_module!(walk_mod {
    use mirui::core::model::ModelList;

    #[model]
    pub struct Task {
        #[observe]
        pub label: String,
        #[observe]
        pub count: i32,
    }

    #[model]
    impl Task {
        pub fn new(label: &str, count: i32) -> Self {
            Self {
                label: String::from(label),
                count,
            }
        }

        pub fn bump(&mut self) {
            self.count += 1;
        }
    }

    #[model(export)]
    pub struct Board {
        pub tasks: model!(owned ModelList<Task>),
    }

    #[model]
    impl Board {
        pub fn new() -> Self {
            Self {
                tasks: ModelList::from([Task::new("a", 1), Task::new("b", 2)]).into(),
            }
        }

        pub fn push_task(&mut self, count: i32) {
            let _ = self.tasks.reserve(1);
            let label = format!("t{count}");
            let _ = self.tasks.try_push(Task::new(&label, count));
        }

        pub fn insert_front(&mut self, count: i32) {
            let _ = self.tasks.reserve(1);
            let label = format!("f{count}");
            let _ = self.tasks.try_insert(0, Task::new(&label, count));
        }

        pub fn swap_first_two(&mut self) {
            let _ = self.tasks.swap(0, 1);
        }

        pub fn rotate_one(&mut self) {
            let _ = self.tasks.rotate_left(1);
        }

        pub fn move_last_to_front(&mut self) {
            let n = self.tasks.len();
            if n > 1 {
                let mut target = None;
                let mut i = 0;
                for (id, _) in self.tasks.entries() {
                    if i + 1 == n {
                        target = Some(id);
                    }
                    i += 1;
                }
                if let Some(id) = target {
                    let _ = self.tasks.move_to(id, 0);
                }
            }
        }

        pub fn bump_at(&mut self, idx: i32) {
            if let Some(item) = self.tasks.get_mut(idx as usize) {
                item.bump();
            }
        }

        pub fn remove_first(&mut self) {
            let mut first_id = None;
            for (id, _) in self.tasks.entries() {
                first_id = Some(id);
                break;
            }
            if let Some(id) = first_id {
                let _ = self.tasks.remove(id);
            }
        }

        pub fn retain_even(&mut self) {
            self.tasks.retain(|t| t.count() % 2 == 0);
        }
    }

    #[compose]
    pub fn task_row(task: model!(Task)) -> Entity {
        ui! {
            Row (height: 24) {
                Text (capacity: 32, "{}:{}", $ task.label(), $ task.count())
            }
        }
    }

    #[compose(export)]
    pub fn board_view(board: model!(Board)) -> Entity {
        ui! {
            Column (id: "board") {
                Column (id: "entries_rows") {
                    walk ${ board.tasks().entries() } with entry by entry.0 {
                        task_row(entry.1)
                    }
                }
                Column (id: "inline_rows") {
                    walk ${ board.tasks().entries() } with entry by entry.0 {
                        View (width: ${ 10 + entry.1.count() }, height: 10)
                    }
                }
            }
        }
    }
});

fn children_of_id(app: &Headless, id: &str) -> Vec<Entity> {
    let entity = app
        .world
        .resource::<IdMap>()
        .and_then(|map| map.get(id))
        .unwrap_or_else(|| panic!("widget `{id}` not found"));
    app.world
        .get::<Children>(entity)
        .map(|c| c.0.clone())
        .unwrap_or_default()
}

#[test]
fn reactive_list_walk_matches_native_and_preserves_sibling_entities() {
    let module = compile(walk_mod::SOURCE).unwrap_or_else(|e| panic!("compile failed: {e}"));
    assert!(
        module
            .view()
            .unwrap()
            .find_function("board_view#list_owner")
            .is_some(),
        "list walk lowered to BindListWalk"
    );

    let mut native: Headless = App::headless(320, 480);
    native.with_default_widgets().with_default_systems();
    let native_root = native.spawn_root().id();
    let board = native.add_model(walk_mod::Board::new()).finish();
    native.compose(native_root, walk_mod::board_view(board.clone()));

    let mut vm: Headless = App::headless(320, 480);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    let slot = vm.module_model_slot(id, "Board").unwrap();
    VmRuntime::mount(&mut vm.world, vm_root, id, "board_view", &[]).unwrap();

    let step_both = |n: &mut Headless, v: &mut Headless| {
        for _ in 0..2 {
            n.step();
            v.step();
        }
    };
    step_both(&mut native, &mut vm);
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root),
        "initial render"
    );

    // Record initial row entities before mutations.
    let initial_rows = children_of_id(&vm, "entries_rows");
    assert_eq!(initial_rows.len(), 2);

    // 1. In-place mutation of item 0 must NOT recreate row 0 or sibling row 1.
    board.bump_at(0);
    vm.call_model_method(id, slot, "bump_at", &[Val::i32(0)])
        .unwrap();
    step_both(&mut native, &mut vm);
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root),
        "after in-place bump"
    );
    assert_eq!(
        children_of_id(&vm, "entries_rows"),
        initial_rows,
        "in-place item mutation must preserve row entities"
    );

    // 2. Push & insert keep existing row entities intact.
    board.push_task(3);
    vm.call_model_method(id, slot, "push_task", &[Val::i32(3)])
        .unwrap();
    step_both(&mut native, &mut vm);
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root),
        "after push_task"
    );
    let after_push = children_of_id(&vm, "entries_rows");
    assert_eq!(after_push.len(), 3);
    assert_eq!(&after_push[..2], &initial_rows[..]);

    board.insert_front(4);
    vm.call_model_method(id, slot, "insert_front", &[Val::i32(4)])
        .unwrap();
    step_both(&mut native, &mut vm);
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root),
        "after insert_front"
    );
    let after_insert = children_of_id(&vm, "entries_rows");
    assert_eq!(after_insert.len(), 4);
    assert_eq!(&after_insert[1..], &after_push[..]);

    // 3. Reorder via swap, rotate_left, move_to reuses the exact same entities.
    board.swap_first_two();
    vm.call_model_method(id, slot, "swap_first_two", &[])
        .unwrap();
    step_both(&mut native, &mut vm);
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root),
        "after swap"
    );
    let after_swap = children_of_id(&vm, "entries_rows");
    assert_eq!(after_swap[0], after_insert[1]);
    assert_eq!(after_swap[1], after_insert[0]);

    board.rotate_one();
    vm.call_model_method(id, slot, "rotate_one", &[]).unwrap();
    step_both(&mut native, &mut vm);
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root),
        "after rotate_left"
    );

    board.move_last_to_front();
    vm.call_model_method(id, slot, "move_last_to_front", &[])
        .unwrap();
    step_both(&mut native, &mut vm);
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root),
        "after move_to"
    );

    // 4. Remove & retain drop only removed rows and match native.
    board.remove_first();
    vm.call_model_method(id, slot, "remove_first", &[]).unwrap();
    step_both(&mut native, &mut vm);
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root),
        "after remove_first"
    );

    board.retain_even();
    vm.call_model_method(id, slot, "retain_even", &[]).unwrap();
    step_both(&mut native, &mut vm);
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root),
        "after retain_even"
    );
}

// ---------------------------------------------------------------------------
// 3. Persistence round-trip (native <-> VM byte-for-byte parity)
// ---------------------------------------------------------------------------

crate::dual_module!(persist_mod {
    use mirui::core::model::ModelList;

    #[model(persistence)]
    #[derive(Default)]
    pub struct Tag {
        #[persist]
        #[observe]
        pub name: String,
    }

    #[model]
    impl Tag {
        pub fn new(name: &str) -> Self {
            Self {
                name: String::from(name),
            }
        }
    }

    #[model(persistence)]
    #[derive(Default)]
    pub struct EntryMeta {
        #[persist]
        #[observe]
        pub rev: u32,
    }

    #[model]
    impl EntryMeta {
        pub fn new(rev: u32) -> Self {
            Self { rev }
        }
    }

    #[model(persistence)]
    pub struct Entry {
        #[persist]
        #[observe]
        pub title: String,
        #[persist]
        #[observe]
        pub pages: i32,
        #[persist]
        pub meta: model!(owned EntryMeta),
        #[persist]
        pub tags: model!(owned ModelList<Tag>),
        pub ephemeral: i32,
    }

    impl Default for Entry {
        fn default() -> Self {
            Self {
                title: String::new(),
                pages: 0,
                meta: EntryMeta::new(0).into(),
                tags: ModelList::new().into(),
                ephemeral: 0,
            }
        }
    }

    #[model]
    impl Entry {
        pub fn new(title: &str, pages: i32, rev: u32) -> Self {
            Self {
                title: String::from(title),
                pages,
                meta: EntryMeta::new(rev).into(),
                tags: ModelList::new().into(),
                ephemeral: 77,
            }
        }

        pub fn add_tag(&mut self, tag: &str) {
            self.tags.reserve(1).unwrap();
            let _ = self.tags.try_push(Tag::new(tag));
        }

        pub fn describe(&self) -> String {
            let mut out = format!("{}:{}:r{}", self.title, self.pages, self.meta.rev());
            for t in self.tags.iter() {
                out.push('#');
                out.push_str(&t.name());
            }
            out
        }
    }

    #[model(persistence(key = "library"))]
    pub struct Library {
        #[persist]
        #[observe]
        pub owner: String,
        #[persist]
        pub entries: model!(owned ModelList<Entry>),
        #[observe]
        pub digest_out: String,
    }

    #[model]
    impl Library {
        pub fn new() -> Self {
            Self {
                owner: String::from("default"),
                entries: ModelList::new().into(),
                digest_out: String::new(),
            }
        }

        pub fn populate(&mut self) {
            self.owner = String::from("ada");
            self.entries.reserve(2).unwrap();
            let id1 = match self.entries.try_push(Entry::new("first", 120, 1)) {
                Ok(id) => id,
                Err(_) => panic!("push first"),
            };
            if let Some(e) = self.entries.get_by_id_mut(id1) {
                e.add_tag("rust");
            }
            let id2 = match self.entries.try_push(Entry::new("second", 240, 2)) {
                Ok(id) => id,
                Err(_) => panic!("push second"),
            };
            if let Some(e) = self.entries.get_by_id_mut(id2) {
                e.add_tag("ui");
            }
        }

        pub fn compute_digest(&mut self) {
            let mut out = format!("{}|", self.owner);
            for e in self.entries.iter() {
                out.push_str(&e.describe());
                out.push(';');
            }
            self.digest_out = out;
        }
    }
});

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

fn persisted_app(store: &SharedStore) -> Headless {
    let mut app: Headless = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(store.clone()));
    app
}

#[test]
fn model_list_persistence_matches_native_byte_for_byte_and_round_trips() {
    let module = compile(persist_mod::SOURCE).unwrap_or_else(|e| panic!("compile failed: {e}"));

    // 1. Native save
    let native_store = SharedStore::default();
    let mut native_app = persisted_app(&native_store);
    let native_lib = native_app.add_model(persist_mod::Library::new()).finish();
    native_lib.populate();
    native_lib.compute_digest();
    let expected_digest = native_lib.digest_out();
    native_app.persistence().save_all().unwrap();
    let native_bytes = native_store.read("library").unwrap().expect("native bytes");

    // 2. VM save
    let vm_store = SharedStore::default();
    let mut vm_app = persisted_app(&vm_store);
    let vm_id = vm_app.load_module(&module).unwrap().id();
    let slot = vm_app.module_model_slot(vm_id, "Library").unwrap();
    vm_app
        .call_model_method(vm_id, slot, "populate", &[])
        .unwrap();
    vm_app.persistence().save_all().unwrap();
    let vm_bytes = vm_store.read("library").unwrap().expect("vm bytes");

    assert_eq!(vm_bytes, native_bytes, "serialized bytes must match native");

    // 3. VM restores native-saved record
    let mut vm_restore = persisted_app(&native_store);
    let vm_id2 = vm_restore.load_module(&module).unwrap().id();
    let slot2 = vm_restore.module_model_slot(vm_id2, "Library").unwrap();
    vm_restore
        .call_model_method(vm_id2, slot2, "compute_digest", &[])
        .unwrap();
    let vm_restored_digest = read_model_str(&vm_restore, slot2, "digest_out");
    assert_eq!(vm_restored_digest, expected_digest);

    // 4. Native restores VM-saved record
    let mut native_restore = persisted_app(&vm_store);
    let native_lib2 = native_restore
        .add_model(persist_mod::Library::new())
        .finish();
    native_lib2.compute_digest();
    assert_eq!(native_lib2.digest_out(), expected_digest);
}

// ---------------------------------------------------------------------------
// 4. Hot-reload state preservation
// ---------------------------------------------------------------------------

#[test]
fn hot_reload_preserves_model_list_items_and_fields() {
    let v1 = r#"
use mirui::core::model::ModelList;

#[model]
pub struct Book {
    #[observe]
    pub title: String,
    #[observe]
    pub pages: i32,
}

#[model]
impl Book {
    pub fn new(title: &str, pages: i32) -> Self {
        Self { title: String::from(title), pages }
    }
    pub fn bump(&mut self) {
        self.pages += 10;
    }
}

#[model(export)]
pub struct Shelf {
    #[observe]
    pub snap: String,
    pub books: model!(owned ModelList<Book>),
}

#[model]
impl Shelf {
    pub fn new() -> Self {
        Self {
            snap: String::new(),
            books: ModelList::from([Book::new("dune", 400)]).into(),
        }
    }
    pub fn add(&mut self) {
        self.books.reserve(1).unwrap();
        let _ = self.books.try_push(Book::new("foundation", 250));
        if let Some(first) = self.books.get_mut(0) {
            first.bump();
        }
    }
    pub fn snapshot(&mut self) {
        let mut s = String::new();
        for b in self.books.iter() {
            s.push_str(&format!("{}:{},", b.title(), b.pages()));
        }
        self.snap = s;
    }
}
"#;

    let v2 = r#"
use mirui::core::model::ModelList;

#[model]
pub struct Book {
    #[observe]
    pub title: String,
    #[observe]
    pub pages: i32,
    #[observe]
    pub edition: i32,
}

#[model]
impl Book {
    pub fn new(title: &str, pages: i32) -> Self {
        Self { title: String::from(title), pages, edition: 1 }
    }
}

#[model(export)]
pub struct Shelf {
    #[observe]
    pub snap: String,
    pub books: model!(owned ModelList<Book>),
}

#[model]
impl Shelf {
    pub fn new() -> Self {
        Self {
            snap: String::new(),
            books: ModelList::new().into(),
        }
    }
    pub fn snapshot(&mut self) {
        let mut s = String::new();
        for b in self.books.iter() {
            s.push_str(&format!("{}:{}:e{},", b.title(), b.pages(), b.edition()));
        }
        self.snap = s;
    }
}
"#;

    let mod_v1 = compile(v1).unwrap_or_else(|e| panic!("v1 compile failed: {e}"));
    let mod_v2 = compile(v2).unwrap_or_else(|e| panic!("v2 compile failed: {e}"));

    let mut app: Headless = App::headless(16, 16);
    let id = app.load_module(&mod_v1).unwrap().id();
    let slot = app.module_model_slot(id, "Shelf").unwrap();
    app.call_model_method(id, slot, "add", &[]).unwrap();
    app.call_model_method(id, slot, "snapshot", &[]).unwrap();
    assert_eq!(
        read_model_str(&app, slot, "snap"),
        "dune:410,foundation:250,"
    );

    VmRuntime::reload_module(&mut app.world, id, &mod_v2).expect("hot reload");
    let slot_after = app.module_model_slot(id, "Shelf").unwrap();
    app.call_model_method(id, slot_after, "snapshot", &[])
        .unwrap();
    assert_eq!(
        read_model_str(&app, slot_after, "snap"),
        "dune:410:e0,foundation:250:e0,"
    );
}

// ---------------------------------------------------------------------------
// 5. Compile-time rejection diagnostics
// ---------------------------------------------------------------------------

#[test]
fn rejects_mutating_model_list_methods_from_shared_self() {
    for (name, body) in [
        ("try_push", "let _ = self.items.try_push(Item { v: 1 });"),
        (
            "try_insert",
            "let _ = self.items.try_insert(0, Item { v: 1 });",
        ),
        ("clear", "self.items.clear();"),
        ("reserve", "let _ = self.items.reserve(1);"),
        ("swap", "let _ = self.items.swap(0, 1);"),
        ("rotate_left", "let _ = self.items.rotate_left(1);"),
        ("retain", "self.items.retain(|x| x.v() > 0);"),
        ("get_mut", "let _ = self.items.get_mut(0);"),
        ("iter_mut", "for x in self.items.iter_mut() { x.v += 1; }"),
        (
            "remove",
            "if let Some(x) = self.items.get(0) { if let Some(id) = self.items.id_of(x) { let _ = self.items.remove(id); } }",
        ),
        (
            "move_to",
            "if let Some(x) = self.items.get(0) { if let Some(id) = self.items.id_of(x) { let _ = self.items.move_to(id, 0); } }",
        ),
    ] {
        let src = format!(
            r#"
use mirui::core::model::ModelList;

#[model]
pub struct Item {{
    pub v: i32,
}}

#[model]
pub struct BoxModel {{
    pub items: model!(owned ModelList<Item>),
}}

#[model]
impl BoxModel {{
    pub fn bad(&self) {{
        {body}
    }}
}}
"#
        );
        let Err(err) = Compiler::new().compile_str(&src) else {
            panic!("expected `{name}` from `&self` to be rejected");
        };
        let msg = err.to_string();
        assert!(
            msg.contains("&self") || msg.contains("cannot mutate") || msg.contains("mutable"),
            "unexpected diagnostic for `{name}`: {msg}"
        );
    }
}

#[test]
fn rejects_invalid_element_types_plain_fields_reassignment_cycles_and_unpersisted_items() {
    let cases = [
        (
            "primitive element type",
            r#"
use mirui::core::model::ModelList;
#[model]
pub struct Bad {
    pub items: model!(owned ModelList<i32>),
}
"#,
            "#[model]",
        ),
        (
            "plain struct element type",
            r#"
use mirui::core::model::ModelList;
pub struct Plain { pub x: i32 }
#[model]
pub struct Bad {
    pub items: model!(owned ModelList<Plain>),
}
"#,
            "#[model]",
        ),
        (
            "ModelList field without model!(owned ...)",
            r#"
use mirui::core::model::ModelList;
#[model]
pub struct Item { pub x: i32 }
#[model]
pub struct Bad {
    pub items: ModelList<Item>,
}
"#,
            "model!(owned",
        ),
        (
            "reassigning owned ModelList field",
            r#"
use mirui::core::model::ModelList;
#[model]
pub struct Item { pub x: i32 }
#[model]
pub struct Bad {
    pub items: model!(owned ModelList<Item>),
}
#[model]
impl Bad {
    pub fn reset(&mut self) {
        self.items = ModelList::new();
    }
}
"#,
            "reassign",
        ),
        (
            "cyclic owned ModelList",
            r#"
use mirui::core::model::ModelList;
#[model]
pub struct Node {
    pub children: model!(owned ModelList<Node>),
}
"#,
            "cyclic",
        ),
        (
            "persist on non-persistent item model",
            r#"
use mirui::core::model::ModelList;
#[model]
pub struct PlainItem { pub x: i32 }
#[model(persistence(key = "bad"))]
pub struct Store {
    #[persist]
    pub items: model!(owned ModelList<PlainItem>),
}
"#,
            "PersistValue",
        ),
    ];

    for (label, src, expected) in cases {
        let Err(err) = Compiler::new().compile_str(src) else {
            panic!("expected `{label}` to be rejected");
        };
        let msg = err.to_string();
        assert!(
            msg.contains(expected),
            "expected `{expected}` in diagnostic for `{label}`, got: {msg}"
        );
    }
}
