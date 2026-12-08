//! End-to-end native-vs-VM conformance, reactive UI `walk`, persistence,
//! hot-reload, and compile-time rejection tests for `ModelMap<K, M>` and
//! `ModelSet<K>`.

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
// 1. Native-vs-VM parity: ModelMap & ModelSet ops + Ord ordering across keys
//    (`i32`, `u64`, `String`, `Fixed`, and unit `enum`)
// ---------------------------------------------------------------------------

crate::dual_module!(ops_mod {
    use mirui::core::model::{
        CollectionError, ModelMap, ModelMapHandle, ModelSet, ModelSetHandle,
    };
    use mirui::types::Fixed;
    use mirui::ui::widgets::lazy_list::ListItems;

    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Priority {
        Low,
        Medium,
        High,
    }

    impl Priority {
        pub fn label(self) -> &'static str {
            match self {
                Priority::Low => "low",
                Priority::Medium => "med",
                Priority::High => "high",
            }
        }
    }

    #[model]
    pub struct Entry {
        #[observe]
        pub name: String,
        #[observe]
        pub score: i32,
        pub tags: model!(owned ModelSet<String>),
    }

    #[model]
    impl Entry {
        pub fn new(name: &str, score: i32) -> Self {
            Self {
                name: String::from(name),
                score,
                tags: ModelSet::new().into(),
            }
        }

        pub fn bump(&mut self, delta: i32) {
            self.score += delta;
        }

        pub fn add_tag(&mut self, tag: &str) {
            if self.tags.reserve(1).is_ok() {
                let _ = self.tags.try_insert(String::from(tag));
            }
        }

        pub fn summary(&self) -> String {
            let mut out = format!("{}:{}", self.name, self.score);
            for t in self.tags.to_vec() {
                out.push('#');
                out.push_str(&t);
            }
            out
        }
    }

    #[model(export)]
    pub struct Registry {
        #[observe]
        pub trace: String,
        #[observe]
        pub handle_trace: String,
        pub by_i32: model!(owned ModelMap<i32, Entry>),
        pub by_u64: model!(owned ModelMap<u64, Entry>),
        pub by_str: model!(owned ModelMap<String, Entry>),
        pub by_fixed: model!(owned ModelMap<Fixed, Entry>),
        pub by_enum: model!(owned ModelMap<Priority, Entry>),
        pub set_i32: model!(owned ModelSet<i32>),
        pub set_u64: model!(owned ModelSet<u64>),
        pub set_str: model!(owned ModelSet<String>),
        pub set_fixed: model!(owned ModelSet<Fixed>),
        pub set_enum: model!(owned ModelSet<Priority>),
    }

    #[model]
    impl Registry {
        pub fn new() -> Self {
            let mut by_i32 = ModelMap::with_capacity(2);
            let _ = by_i32.try_insert(10, Entry::new("ten", 10));
            let _ = by_i32.try_insert(-5, Entry::new("neg", -5));
            let mut set_i32 = ModelSet::with_capacity(2);
            let _ = set_i32.try_insert(7);
            let _ = set_i32.try_insert(-3);
            Self {
                trace: String::new(),
                handle_trace: String::new(),
                by_i32: by_i32.into(),
                by_u64: ModelMap::new().into(),
                by_str: ModelMap::new().into(),
                by_fixed: ModelMap::new().into(),
                by_enum: ModelMap::new().into(),
                set_i32: set_i32.into(),
                set_u64: ModelSet::new().into(),
                set_str: ModelSet::new().into(),
                set_fixed: ModelSet::new().into(),
                set_enum: ModelSet::new().into(),
            }
        }

        pub fn run_all_ops(&mut self) {
            let mut log = String::new();

            // 1. Capacity error on full ModelMap returns untouched (err, key, value).
            match self.by_i32.try_insert(99, Entry::new("overflow", 99)) {
                Err((CollectionError::Capacity, k, v)) => {
                    log.push_str(&format!("mcap:{}:{}:{};", k, v.name, v.score));
                }
                _ => log.push_str("mcap:unexpected;"),
            }

            // 2. Replacing an existing key preserves ModelItemId and returns Some(old).
            let orig_id = {
                let mut found = None;
                for (id, item) in self.by_i32.entries() {
                    if item.name() == "ten" {
                        found = Some(id);
                    }
                }
                found.unwrap()
            };
            match self.by_i32.try_insert(10, Entry::new("ten_v2", 100)) {
                Ok((id, Some(old))) => {
                    log.push_str(&format!(
                        "rep:{}:{}:{};",
                        id == orig_id,
                        old.name,
                        old.score
                    ));
                }
                _ => log.push_str("rep:unexpected;"),
            }

            // 3. Reserve, insert unsorted keys, verify i32 Ord order (-5, 0, 10, 42).
            self.by_i32.reserve(4).unwrap();
            let _ = self.by_i32.try_insert(42, Entry::new("forty_two", 42));
            let id_zero = match self.by_i32.try_insert(0, Entry::new("zero", 0)) {
                Ok((id, None)) => id,
                _ => panic!("insert 0"),
            };

            // 4. get, get_mut, contains_key, get_by_id, get_by_id_mut, nested set.
            let has_zero = self.by_i32.contains_key(&0);
            let has_missing = self.by_i32.contains_key(&123);
            if let Some(e) = self.by_i32.get_mut(&0) {
                e.bump(5);
                e.add_tag("beta");
                e.add_tag("alpha");
            }
            if let Some(e) = self.by_i32.get_by_id_mut(id_zero) {
                e.bump(1);
            }
            let by_id_score = match self.by_i32.get_by_id(id_zero) {
                Some(e) => e.score(),
                None => -999,
            };
            log.push_str(&format!("get:{has_zero}:{has_missing}:{by_id_score};"));

            // 5. iter() and values() follow sorted i32 key order.
            log.push_str("i32:");
            for (k, v) in self.by_i32.iter() {
                log.push_str(&format!("{}=>{},", *k, v.summary()));
            }
            log.push(';');

            // 6. iter_mut() updates all values in place.
            for (_, v) in self.by_i32.iter_mut() {
                v.bump(1);
            }

            // 7. for_each reads sorted entries.
            log.push_str("fe:");
            self.by_i32.for_each(|k, v| {
                log.push_str(&format!("{}:{},", *k, v.score()));
            });
            log.push(';');

            // 8. remove extracts owned Entry with nested tags intact.
            if let Some(rm) = self.by_i32.remove(&0) {
                log.push_str(&format!(
                    "rm:{}:{}:t{};",
                    rm.name,
                    rm.score,
                    rm.tags.len()
                ));
            }
            let rm_missing = self.by_i32.remove(&0).is_none();
            log.push_str(&format!("rm2:{rm_missing};"));

            // 9. retain keeps only positive keys.
            self.by_i32.retain(|k, _| *k > 0);
            log.push_str(&format!("ret:{}:", self.by_i32.len()));
            for v in self.by_i32.values() {
                log.push_str(&format!("{},", v.name()));
            }
            log.push(';');

            self.trace = log;
        }

        pub fn run_key_ord_ops(&mut self) {
            let mut log = String::new();

            // 10. u64 keys (testing >32-bit high-word ordering!).
            self.by_u64.reserve(4).unwrap();
            let _ = self.by_u64.try_insert(0x0000_0002_0000_0001u64, Entry::new("hi2", 2));
            let _ = self.by_u64.try_insert(0x0000_0001_FFFF_FFFFu64, Entry::new("hi1", 1));
            let _ = self.by_u64.try_insert(0u64, Entry::new("zero", 0));
            let _ = self.by_u64.try_insert(u64::MAX, Entry::new("max", 9));
            log.push_str("u64:");
            for (k, v) in self.by_u64.iter() {
                log.push_str(&format!("{}={},", *k, v.name()));
            }
            log.push(';');

            // 11. String keys (borrowed &str lookup + lexicographic ordering).
            self.by_str.reserve(4).unwrap();
            let _ = self.by_str.try_insert(String::from("zebra"), Entry::new("z", 3));
            let _ = self.by_str.try_insert(String::from("apple"), Entry::new("a", 1));
            let _ = self.by_str.try_insert(String::from("apricot"), Entry::new("ap", 2));
            let has_apple = self.by_str.contains_key("apple");
            let ap_score = match self.by_str.get("apricot") {
                Some(e) => e.score(),
                None => -1,
            };
            log.push_str(&format!("str:{has_apple}:{ap_score}:"));
            for (k, v) in self.by_str.iter() {
                log.push_str(&format!("{}={},", k, v.name()));
            }
            log.push(';');

            // 12. Fixed keys (including negative & fractional ordering).
            self.by_fixed.reserve(4).unwrap();
            let _ = self.by_fixed.try_insert(Fixed::from_ratio(5, 2), Entry::new("p25", 3));
            let _ = self.by_fixed.try_insert(Fixed::from_ratio(-3, 2), Entry::new("n15", 1));
            let _ = self.by_fixed.try_insert(Fixed::from_ratio(1, 4), Entry::new("p025", 2));
            let _ = self.by_fixed.try_insert(Fixed::from_int(-10), Entry::new("n10", 0));
            log.push_str("fix:");
            for (_, v) in self.by_fixed.iter() {
                log.push_str(&format!("{},", v.name()));
            }
            log.push(';');

            // 13. Enum keys (declaration-order Ord).
            self.by_enum.reserve(3).unwrap();
            let _ = self.by_enum.try_insert(Priority::High, Entry::new("h", 3));
            let _ = self.by_enum.try_insert(Priority::Low, Entry::new("l", 1));
            let _ = self.by_enum.try_insert(Priority::Medium, Entry::new("m", 2));
            log.push_str("enum:");
            for (k, v) in self.by_enum.iter() {
                log.push_str(&format!("{}={},", k.label(), v.name()));
            }
            log.push(';');

            self.trace.push_str(&log);
        }

        pub fn run_set_ops(&mut self) {
            let mut log = String::new();

            // 14. ModelSet operations across i32, u64, String, Fixed, Enum.
            match self.set_i32.try_insert(100) {
                Err((CollectionError::Capacity, k)) => {
                    log.push_str(&format!("scap:{k};"));
                }
                _ => log.push_str("scap:unexpected;"),
            }
            let dup = self.set_i32.try_insert(7).unwrap();
            self.set_i32.reserve(4).unwrap();
            let ins_new = self.set_i32.try_insert(0).unwrap();
            let _ = self.set_i32.try_insert(-100);
            let _ = self.set_i32.try_insert(42);
            let s_has = self.set_i32.contains(&0);
            let s_rm = self.set_i32.remove(&7);
            let s_rm2 = self.set_i32.remove(&7);
            log.push_str(&format!("sops:{dup}:{ins_new}:{s_has}:{s_rm}:{s_rm2}:"));
            for k in self.set_i32.to_vec() {
                log.push_str(&format!("{k},"));
            }
            log.push(';');
            self.set_i32.retain(|k| *k >= 0);
            log.push_str("sret:");
            self.set_i32.for_each(|k| {
                log.push_str(&format!("{},", *k));
            });
            log.push(';');

            self.set_u64.reserve(3).unwrap();
            let _ = self.set_u64.try_insert(0x0000_0002_0000_0000u64);
            let _ = self.set_u64.try_insert(0x0000_0001_0000_0005u64);
            let _ = self.set_u64.try_insert(5u64);
            log.push_str("su64:");
            for k in self.set_u64.to_vec() {
                log.push_str(&format!("{k},"));
            }
            log.push(';');

            self.set_str.reserve(3).unwrap();
            let _ = self.set_str.try_insert(String::from("delta"));
            let _ = self.set_str.try_insert(String::from("alpha"));
            let _ = self.set_str.try_insert(String::from("gamma"));
            let has_g = self.set_str.contains("gamma");
            let rm_d = self.set_str.remove("delta");
            log.push_str(&format!("sstr:{has_g}:{rm_d}:"));
            for k in self.set_str.to_vec() {
                log.push_str(&format!("{k},"));
            }
            log.push(';');

            self.set_fixed.reserve(3).unwrap();
            let _ = self.set_fixed.try_insert(Fixed::from_ratio(3, 2));
            let _ = self.set_fixed.try_insert(Fixed::from_ratio(-9, 4));
            let _ = self.set_fixed.try_insert(Fixed::from_int(0));
            log.push_str(&format!("sfix:{};", self.set_fixed.len()));

            self.set_enum.reserve(3).unwrap();
            let _ = self.set_enum.try_insert(Priority::High);
            let _ = self.set_enum.try_insert(Priority::Low);
            let _ = self.set_enum.try_insert(Priority::Medium);
            log.push_str("senum:");
            for k in self.set_enum.to_vec() {
                log.push_str(k.label());
                log.push(',');
            }
            log.push(';');

            // clear both map and set
            self.by_i32.clear();
            self.set_i32.clear();
            log.push_str(&format!(
                "clr:{}:{}:{}:{};",
                self.by_i32.len(),
                self.by_i32.is_empty(),
                self.set_i32.len(),
                self.set_i32.is_empty()
            ));

            self.trace.push_str(&log);
        }

        pub fn set_handle_trace(&mut self, s: String) {
            self.handle_trace = s;
        }
    }

    fn exercise_handles(
        map: ModelMapHandle<String, Entry>,
        set: ModelSetHandle<i32>,
    ) -> String {
        let mut out = String::new();
        let _ = map.reserve(3);
        let (id_a, _) = match map.try_insert(String::from("k1"), Entry::new("one", 10)) {
            Ok(pair) => pair,
            Err(_) => panic!("handle map insert 1"),
        };
        let _ = map.try_insert(String::from("k0"), Entry::new("zero", 5));
        if let Some(e) = map.get_by_id(id_a) {
            e.bump(7);
        }
        let _list_items = ListItems::from(map.clone());
        out.push_str(&format!("m:{}:{}:", map.len(), map.capacity() >= 2));
        map.for_each(|k, v| {
            out.push_str(&format!("{}={},", k, v.score()));
        });
        if let Ok(Some(rm)) = map.remove("k0") {
            out.push_str(&format!("rm:{};", rm.name));
        }
        let _ = map.retain(|_, v| v.score() > 0);

        let _ = set.reserve(3);
        let _ = set.try_insert(30);
        let _ = set.try_insert(10);
        let _ = set.try_insert(20);
        let _ = set.remove(&20);
        set.retain(|k| *k >= 10);
        out.push_str(&format!("s:{}:{}:", set.len(), set.contains(&30)));
        for k in set.to_vec() {
            out.push_str(&format!("{k},"));
        }
        set.clear();
        out.push_str(&format!("e:{};", set.is_empty()));
        out
    }

    #[compose(export)]
    pub fn handle_view(reg: model!(Registry)) -> Entity {
        let s = exercise_handles(reg.by_str(), reg.set_i32());
        let _ = reg.set_handle_trace(s);
        ui! {
            Column (id: "root") {
                LazyList (
                    id: "lazy_map",
                    items: ListItems::from(reg.by_str()),
                    item_extent: 20,
                    width: 120,
                    height: 60,
                )
            }
        }
    }
});

#[test]
fn model_map_and_set_all_operations_and_ord_parity() {
    let module = compile(ops_mod::SOURCE).unwrap_or_else(|e| panic!("compile failed: {e}"));

    // Native run
    let mut native_app: Headless = App::headless(160, 120);
    native_app.with_default_widgets().with_default_systems();
    let native_root = native_app.spawn_root().id();
    let native_reg = native_app.add_model(ops_mod::Registry::new()).finish();
    native_reg.run_all_ops();
    native_reg.run_key_ord_ops();
    native_reg.run_set_ops();
    let native_trace = native_reg.trace();
    native_app.compose(native_root, ops_mod::handle_view(native_reg.clone()));
    native_app.step();
    let native_handle = native_reg.handle_trace();

    // VM run
    let mut vm_app: Headless = App::headless(160, 120);
    vm_app.with_default_widgets().with_default_systems();
    let vm_root = vm_app.spawn_root().id();
    let id = vm_app.load_module(&module).unwrap().id();
    let slot = vm_app.module_model_slot(id, "Registry").unwrap();
    vm_app
        .call_model_method(id, slot, "run_all_ops", &[])
        .unwrap();
    vm_app
        .call_model_method(id, slot, "run_key_ord_ops", &[])
        .unwrap();
    vm_app
        .call_model_method(id, slot, "run_set_ops", &[])
        .unwrap();
    let vm_trace = read_model_str(&vm_app, slot, "trace");
    assert_eq!(
        vm_trace, native_trace,
        "ModelMap/ModelSet ops trace mismatch"
    );

    VmRuntime::mount(&mut vm_app.world, vm_root, id, "handle_view", &[]).unwrap();
    vm_app.step();
    let vm_handle = read_model_str(&vm_app, slot, "handle_trace");
    assert_eq!(
        vm_handle, native_handle,
        "ModelMapHandle/ModelSetHandle trace mismatch"
    );
}

// ---------------------------------------------------------------------------
// 2. VM-only convenience intrinsics: auto-reserve `insert`, `keys`, `values`,
//    `key_at`, `value_at`, `items`, `id_of`
// ---------------------------------------------------------------------------

#[test]
fn model_map_and_set_vm_convenience_intrinsics() {
    let src = r#"
use mirui::core::model::{ModelMap, ModelSet};
use mirui::ui::widgets::lazy_list::ListItems;

#[model]
pub struct Row {
    #[observe]
    pub label: String,
}

#[model]
impl Row {
    pub fn new(label: &str) -> Self {
        Self { label: String::from(label) }
    }
}

#[model(export)]
pub struct Bag {
    #[observe]
    pub out: String,
    pub rows: model!(owned ModelMap<String, Row>),
    pub flags: model!(owned ModelSet<i32>),
}

#[model]
impl Bag {
    pub fn new() -> Self {
        Self {
            out: String::new(),
            rows: ModelMap::new().into(),
            flags: ModelSet::new().into(),
        }
    }

    pub fn run(&mut self) {
        // Auto-reserving `insert` on 0-capacity map and set!
        let id_b = match self.rows.insert(String::from("b"), Row::new("B")) {
            Ok((id, None)) => id,
            _ => panic!("insert b"),
        };
        let _ = self.rows.insert(String::from("a"), Row::new("A"));
        let _ = self.flags.insert(20);
        let _ = self.flags.insert(5);
        let _ = self.flags.insert(10);

        let k0 = self.rows.key_at(0).unwrap();
        let v1 = self.rows.value_at(1).unwrap();
        let id_ok = self.rows.id_of(v1) == Some(id_b);
        let mkeys = self.rows.keys();
        let mvals = self.rows.values();
        let s0 = self.flags.key_at(0).unwrap();
        let skeys = self.flags.keys();
        let svals = self.flags.values();

        self.out = format!(
            "{}:{}:{}:{}:{}:{}:{}:{}",
            k0,
            v1.label(),
            id_ok,
            mkeys.len(),
            mvals.len(),
            s0,
            skeys.len(),
            svals.len()
        );
    }
}

#[compose(export)]
pub fn bag_view(bag: model!(Bag)) -> Entity {
    let _items: ListItems = bag.rows().items();
    ui! {
        Column {}
    }
}
"#;

    let module = compile(src).unwrap_or_else(|e| panic!("compile failed: {e}"));
    let mut app: Headless = App::headless(16, 16);
    app.with_default_widgets().with_default_systems();
    let root = app.spawn_root().id();
    let id = app.load_module(&module).unwrap().id();
    let slot = app.module_model_slot(id, "Bag").unwrap();
    app.call_model_method(id, slot, "run", &[]).unwrap();
    VmRuntime::mount(&mut app.world, root, id, "bag_view", &[]).unwrap();
    assert_eq!(read_model_str(&app, slot, "out"), "a:B:true:2:2:5:3:3");
}

// ---------------------------------------------------------------------------
// 3. Reactive UI reading & walking ModelMap and ModelSet
// ---------------------------------------------------------------------------

crate::dual_module!(ui_walk_mod {
    use mirui::core::model::{ModelMap, ModelSet};

    #[model]
    pub struct Task {
        #[observe]
        pub title: String,
    }

    #[model]
    impl Task {
        pub fn new(title: &str) -> Self {
            Self {
                title: String::from(title),
            }
        }
        pub fn rename(&mut self, title: &str) {
            self.title = String::from(title);
        }
    }

    #[model(export)]
    pub struct Board {
        pub tasks: model!(owned ModelMap<i32, Task>),
        pub badges: model!(owned ModelSet<String>),
    }

    #[model]
    impl Board {
        pub fn new() -> Self {
            let mut tasks = ModelMap::with_capacity(4);
            let _ = tasks.try_insert(20, Task::new("second"));
            let _ = tasks.try_insert(10, Task::new("first"));
            let mut badges = ModelSet::with_capacity(4);
            let _ = badges.try_insert(String::from("beta"));
            let _ = badges.try_insert(String::from("alpha"));
            Self {
                tasks: tasks.into(),
                badges: badges.into(),
            }
        }

        pub fn mutate(&mut self) {
            let _ = self.tasks.try_insert(30, Task::new("third"));
            if let Some(t) = self.tasks.get_mut(&20) {
                t.rename("second_updated");
            }
            let _ = self.badges.remove("beta");
            let _ = self.badges.try_insert(String::from("gamma"));
        }
    }

    #[compose(export)]
    pub fn board_view(board: model!(Board)) -> Entity {
        let tasks = board.tasks();
        ui! {
            Column (id: "board") {
                Text (capacity: 32, "counts:{}:{}", $ board.tasks().len(), $ board.badges().len())
                Column (id: "values_rows") {
                    walk ${ tasks.values() } with task {
                        Text (capacity: 32, "{}", $ task.title())
                    }
                }
                Column (id: "entries_rows") {
                    walk ${ board.tasks().entries() } with entry by entry.0 {
                        Text (capacity: 32, "e:{}", $ entry.1.title())
                    }
                }
                Column (id: "badge_rows") {
                    walk ${ board.badges().to_vec() } with badge by badge.clone() {
                        Text (capacity: 32, "{}", $ badge.clone())
                    }
                }
            }
        }
    }
});

#[test]
fn reactive_ui_walk_over_model_map_and_set_matches_native() {
    let module = compile(ui_walk_mod::SOURCE).unwrap_or_else(|e| panic!("compile failed: {e}"));

    // Native mount
    let mut native_app: Headless = App::headless(120, 120);
    native_app.with_default_widgets().with_default_systems();
    let native_root = native_app.spawn_root().id();
    let native_board = native_app.add_model(ui_walk_mod::Board::new()).finish();
    native_app.compose(native_root, ui_walk_mod::board_view(native_board.clone()));

    // VM mount
    let mut vm_app: Headless = App::headless(120, 120);
    vm_app.with_default_widgets().with_default_systems();
    let vm_root = vm_app.spawn_root().id();
    let id = vm_app.load_module(&module).unwrap().id();
    let slot = vm_app.module_model_slot(id, "Board").unwrap();
    VmRuntime::mount(&mut vm_app.world, vm_root, id, "board_view", &[]).unwrap();

    for _ in 0..2 {
        native_app.step();
        vm_app.step();
    }
    let native_before = dump_tree(&native_app.world, native_root);
    let vm_before = dump_tree(&vm_app.world, vm_root);
    assert_eq!(
        vm_before, native_before,
        "initial reactive walk tree mismatch"
    );

    // Mutate both collections (insert, rename in place, remove)
    native_board.mutate();
    vm_app.call_model_method(id, slot, "mutate", &[]).unwrap();
    for _ in 0..2 {
        native_app.step();
        vm_app.step();
    }
    let native_after = dump_tree(&native_app.world, native_root);
    let vm_after = dump_tree(&vm_app.world, vm_root);
    assert_eq!(
        vm_after, native_after,
        "post-mutation reactive walk tree mismatch"
    );
    assert_ne!(
        vm_before, vm_after,
        "mutation must visibly update the UI tree"
    );
}

#[test]
fn reactive_ui_walk_keys_and_items_forms() {
    let src = r#"
use mirui::core::model::{ModelMap, ModelSet};

#[model]
pub struct Item {
    #[observe]
    pub name: String,
}

#[model]
impl Item {
    pub fn new(name: &str) -> Self {
        Self { name: String::from(name) }
    }
}

#[model(export)]
pub struct State {
    pub map: model!(owned ModelMap<String, Item>),
    pub set: model!(owned ModelSet<i32>),
}

#[model]
impl State {
    pub fn new() -> Self {
        let mut map = ModelMap::with_capacity(4);
        let _ = map.try_insert(String::from("b"), Item::new("B"));
        let _ = map.try_insert(String::from("a"), Item::new("A"));
        let mut set = ModelSet::with_capacity(4);
        let _ = set.try_insert(2);
        let _ = set.try_insert(1);
        Self {
            map: map.into(),
            set: set.into(),
        }
    }

    pub fn add(&mut self) {
        let _ = self.map.insert(String::from("c"), Item::new("C"));
        let _ = self.set.insert(3);
    }
}

#[compose(export)]
pub fn view(state: model!(State)) -> Entity {
    ui! {
        Column {
            Column (id: "map_keys") {
                walk ${ state.map().keys() } with k {
                    Text (capacity: 16, "{}", $ k.clone())
                }
            }
            Column (id: "map_items") {
                walk ${ state.map().items() } with item {
                    Text (capacity: 16, "{}", $ item.name())
                }
            }
            Column (id: "set_keys") {
                walk ${ state.set().keys() } with k {
                    Text (capacity: 16, "{}", $ k)
                }
            }
            Column (id: "set_items") {
                walk ${ state.set().items() } with k {
                    Text (capacity: 16, "s:{}", $ k)
                }
            }
        }
    }
}
"#;

    let module = compile(src).unwrap_or_else(|e| panic!("compile failed: {e}"));
    let mut app: Headless = App::headless(120, 120);
    app.with_default_widgets().with_default_systems();
    let root = app.spawn_root().id();
    let id = app.load_module(&module).unwrap().id();
    let slot = app.module_model_slot(id, "State").unwrap();
    VmRuntime::mount(&mut app.world, root, id, "view", &[]).unwrap();
    app.step();
    app.step();

    let child_count = |app: &Headless, name: &str| -> usize {
        let entity: Entity = app.world.resource::<IdMap>().unwrap().get(name).unwrap();
        app.world
            .get::<Children>(entity)
            .map(|c| c.0.len())
            .unwrap_or(0)
    };
    assert_eq!(child_count(&app, "map_keys"), 2);
    assert_eq!(child_count(&app, "map_items"), 2);
    assert_eq!(child_count(&app, "set_keys"), 2);
    assert_eq!(child_count(&app, "set_items"), 2);

    app.call_model_method(id, slot, "add", &[]).unwrap();
    app.step();
    app.step();
    assert_eq!(child_count(&app, "map_keys"), 3);
    assert_eq!(child_count(&app, "map_items"), 3);
    assert_eq!(child_count(&app, "set_keys"), 3);
    assert_eq!(child_count(&app, "set_items"), 3);
}

// ---------------------------------------------------------------------------
// 4. Byte-for-byte native persistence round-trip (`#[persist]`)
// ---------------------------------------------------------------------------

crate::dual_module!(persist_mod {
    use mirui::core::model::{ModelMap, ModelSet};

    #[model(persistence)]
    pub struct Record {
        #[persist]
        #[observe]
        pub label: String,
        #[persist]
        #[observe]
        pub count: i32,
        #[persist]
        pub flags: model!(owned ModelSet<String>),
        pub scratch: i32,
    }

    impl Default for Record {
        fn default() -> Self {
            Self {
                label: String::new(),
                count: 0,
                flags: ModelSet::new().into(),
                scratch: 0,
            }
        }
    }

    #[model]
    impl Record {
        pub fn new(label: &str, count: i32) -> Self {
            Self {
                label: String::from(label),
                count,
                flags: ModelSet::new().into(),
                scratch: 99,
            }
        }

        pub fn add_flag(&mut self, flag: &str) {
            self.flags.reserve(1).unwrap();
            let _ = self.flags.try_insert(String::from(flag));
        }

        pub fn describe(&self) -> String {
            let mut out = format!("{}:{}", self.label, self.count);
            for f in self.flags.to_vec() {
                out.push('#');
                out.push_str(&f);
            }
            out
        }
    }

    #[model(persistence(key = "catalog"))]
    pub struct Catalog {
        #[persist]
        #[observe]
        pub owner: String,
        #[persist]
        pub records: model!(owned ModelMap<String, Record>),
        #[persist]
        pub ids: model!(owned ModelSet<u64>),
        #[observe]
        pub digest_out: String,
    }

    #[model]
    impl Catalog {
        pub fn new() -> Self {
            Self {
                owner: String::from("anon"),
                records: ModelMap::new().into(),
                ids: ModelSet::new().into(),
                digest_out: String::new(),
            }
        }

        pub fn populate(&mut self) {
            self.owner = String::from("grace");
            self.records.reserve(2).unwrap();
            let _ = self
                .records
                .try_insert(String::from("beta"), Record::new("Beta", 20));
            let _ = self
                .records
                .try_insert(String::from("alpha"), Record::new("Alpha", 10));
            if let Some(a) = self.records.get_mut("alpha") {
                a.add_flag("pin");
                a.add_flag("hot");
            }
            self.ids.reserve(3).unwrap();
            let _ = self.ids.try_insert(500u64);
            let _ = self.ids.try_insert(10u64);
            let _ = self.ids.try_insert(0x0000_0001_0000_0001u64);
        }

        pub fn compute_digest(&mut self) {
            let mut out = format!("{}|", self.owner);
            for (k, r) in self.records.iter() {
                out.push_str(&format!("{}={};", k, r.describe()));
            }
            out.push('|');
            for id in self.ids.to_vec() {
                out.push_str(&format!("{id},"));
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
fn model_map_and_set_persistence_matches_native_byte_for_byte_and_round_trips() {
    let module = compile(persist_mod::SOURCE).unwrap_or_else(|e| panic!("compile failed: {e}"));

    // 1. Native save
    let native_store = SharedStore::default();
    let mut native_app = persisted_app(&native_store);
    let native_cat = native_app.add_model(persist_mod::Catalog::new()).finish();
    native_cat.populate();
    native_cat.compute_digest();
    let expected_digest = native_cat.digest_out();
    native_app.persistence().save_all().unwrap();
    let native_bytes = native_store.read("catalog").unwrap().expect("native bytes");

    // 2. VM save
    let vm_store = SharedStore::default();
    let mut vm_app = persisted_app(&vm_store);
    let vm_id = vm_app.load_module(&module).unwrap().id();
    let slot = vm_app.module_model_slot(vm_id, "Catalog").unwrap();
    vm_app
        .call_model_method(vm_id, slot, "populate", &[])
        .unwrap();
    vm_app.persistence().save_all().unwrap();
    let vm_bytes = vm_store.read("catalog").unwrap().expect("vm bytes");

    assert_eq!(vm_bytes, native_bytes, "serialized bytes must match native");

    // 3. VM restores native-saved record
    let mut vm_restore = persisted_app(&native_store);
    let vm_id2 = vm_restore.load_module(&module).unwrap().id();
    let slot2 = vm_restore.module_model_slot(vm_id2, "Catalog").unwrap();
    vm_restore
        .call_model_method(vm_id2, slot2, "compute_digest", &[])
        .unwrap();
    assert_eq!(
        read_model_str(&vm_restore, slot2, "digest_out"),
        expected_digest
    );

    // 4. Native restores VM-saved record
    let mut native_restore = persisted_app(&vm_store);
    let native_cat2 = native_restore
        .add_model(persist_mod::Catalog::new())
        .finish();
    native_cat2.compute_digest();
    assert_eq!(native_cat2.digest_out(), expected_digest);
}

// ---------------------------------------------------------------------------
// 5. Hot-reload preservation
// ---------------------------------------------------------------------------

#[test]
fn hot_reload_preserves_model_map_and_set_state() {
    let v1 = r#"
use mirui::core::model::{ModelMap, ModelSet};

#[model]
pub struct Item {
    #[observe]
    pub name: String,
    #[observe]
    pub score: i32,
}

#[model]
impl Item {
    pub fn new(name: &str, score: i32) -> Self {
        Self { name: String::from(name), score }
    }
    pub fn bump(&mut self) {
        self.score += 5;
    }
}

#[model(export)]
pub struct Store {
    #[observe]
    pub snap: String,
    pub map: model!(owned ModelMap<String, Item>),
    pub tags: model!(owned ModelSet<i32>),
}

#[model]
impl Store {
    pub fn new() -> Self {
        let mut map = ModelMap::with_capacity(2);
        let _ = map.try_insert(String::from("k1"), Item::new("alpha", 10));
        let mut tags = ModelSet::with_capacity(2);
        let _ = tags.try_insert(7);
        Self {
            snap: String::new(),
            map: map.into(),
            tags: tags.into(),
        }
    }

    pub fn edit(&mut self) {
        let _ = self.map.insert(String::from("k2"), Item::new("beta", 20));
        if let Some(a) = self.map.get_mut("k1") {
            a.bump();
        }
        let _ = self.tags.insert(3);
    }

    pub fn snapshot(&mut self) {
        let mut s = String::new();
        for (k, v) in self.map.iter() {
            s.push_str(&format!("{}={}:{},", k, v.name(), v.score()));
        }
        s.push('|');
        for t in self.tags.to_vec() {
            s.push_str(&format!("{t},"));
        }
        self.snap = s;
    }
}
"#;

    let v2 = r#"
use mirui::core::model::{ModelMap, ModelSet};

#[model]
pub struct Item {
    #[observe]
    pub name: String,
    #[observe]
    pub score: i32,
    #[observe]
    pub extra: i32,
}

#[model]
impl Item {
    pub fn new(name: &str, score: i32) -> Self {
        Self { name: String::from(name), score, extra: 1 }
    }
}

#[model(export)]
pub struct Store {
    #[observe]
    pub snap: String,
    pub map: model!(owned ModelMap<String, Item>),
    pub tags: model!(owned ModelSet<i32>),
}

#[model]
impl Store {
    pub fn new() -> Self {
        Self {
            snap: String::new(),
            map: ModelMap::new().into(),
            tags: ModelSet::new().into(),
        }
    }

    pub fn snapshot(&mut self) {
        let mut s = String::new();
        for (k, v) in self.map.iter() {
            s.push_str(&format!("{}={}:{}:x{},", k, v.name(), v.score(), v.extra()));
        }
        s.push('|');
        for t in self.tags.to_vec() {
            s.push_str(&format!("{t},"));
        }
        self.snap = s;
    }
}
"#;

    let mod_v1 = compile(v1).unwrap_or_else(|e| panic!("v1 compile failed: {e}"));
    let mod_v2 = compile(v2).unwrap_or_else(|e| panic!("v2 compile failed: {e}"));

    let mut app: Headless = App::headless(16, 16);
    let id = app.load_module(&mod_v1).unwrap().id();
    let slot = app.module_model_slot(id, "Store").unwrap();
    app.call_model_method(id, slot, "edit", &[]).unwrap();
    app.call_model_method(id, slot, "snapshot", &[]).unwrap();
    assert_eq!(
        read_model_str(&app, slot, "snap"),
        "k1=alpha:15,k2=beta:20,|3,7,"
    );

    VmRuntime::reload_module(&mut app.world, id, &mod_v2).expect("hot reload");
    let slot_after = app.module_model_slot(id, "Store").unwrap();
    app.call_model_method(id, slot_after, "snapshot", &[])
        .unwrap();
    assert_eq!(
        read_model_str(&app, slot_after, "snap"),
        "k1=alpha:15:x0,k2=beta:20:x0,|3,7,"
    );
}

// ---------------------------------------------------------------------------
// 6. Compile-time rejection diagnostics
// ---------------------------------------------------------------------------

#[test]
fn rejects_mutating_model_map_and_set_methods_from_shared_self() {
    for (name, body) in [
        (
            "map::try_insert",
            "let _ = self.map.try_insert(1, Item { v: 1 });",
        ),
        ("map::insert", "let _ = self.map.insert(1, Item { v: 1 });"),
        ("map::remove", "let _ = self.map.remove(&1);"),
        ("map::clear", "self.map.clear();"),
        ("map::reserve", "let _ = self.map.reserve(1);"),
        ("map::retain", "self.map.retain(|_, x| x.v() > 0);"),
        ("map::get_mut", "let _ = self.map.get_mut(&1);"),
        (
            "map::iter_mut",
            "for (_, x) in self.map.iter_mut() { x.v += 1; }",
        ),
        ("set::try_insert", "let _ = self.set.try_insert(1);"),
        ("set::insert", "let _ = self.set.insert(1);"),
        ("set::remove", "let _ = self.set.remove(&1);"),
        ("set::clear", "self.set.clear();"),
        ("set::reserve", "let _ = self.set.reserve(1);"),
        ("set::retain", "self.set.retain(|k| *k > 0);"),
    ] {
        let src = format!(
            r#"
use mirui::core::model::{{ModelMap, ModelSet}};

#[model]
pub struct Item {{
    pub v: i32,
}}

#[model]
pub struct Store {{
    pub map: model!(owned ModelMap<i32, Item>),
    pub set: model!(owned ModelSet<i32>),
}}

#[model]
impl Store {{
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
fn rejects_invalid_keys_values_plain_fields_reassignment_cycles_and_unpersisted_types() {
    let cases = [
        (
            "f32 key in ModelMap",
            r#"
use mirui::core::model::ModelMap;
#[model]
pub struct Item { pub x: i32 }
#[model]
pub struct Bad {
    pub m: model!(owned ModelMap<f32, Item>),
}
"#,
            "Ord",
        ),
        (
            "f64 key in ModelSet",
            r#"
use mirui::core::model::ModelSet;
#[model]
pub struct Bad {
    pub s: model!(owned ModelSet<f64>),
}
"#,
            "Ord",
        ),
        (
            "Vec key in ModelSet",
            r#"
use mirui::core::model::ModelSet;
#[model]
pub struct Bad {
    pub s: model!(owned ModelSet<Vec<i32>>),
}
"#,
            "key type",
        ),
        (
            "non-Ord enum key",
            r#"
use mirui::core::model::ModelSet;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NoOrd { A, B }
#[model]
pub struct Bad {
    pub s: model!(owned ModelSet<NoOrd>),
}
"#,
            "Ord",
        ),
        (
            "payload enum key",
            r#"
use mirui::core::model::ModelSet;
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum WithData { A(i32), B }
#[model]
pub struct Bad {
    pub s: model!(owned ModelSet<WithData>),
}
"#,
            "payload",
        ),
        (
            "non-model value in ModelMap",
            r#"
use mirui::core::model::ModelMap;
pub struct Plain { pub x: i32 }
#[model]
pub struct Bad {
    pub m: model!(owned ModelMap<i32, Plain>),
}
"#,
            "#[model]",
        ),
        (
            "primitive value in ModelMap",
            r#"
use mirui::core::model::ModelMap;
#[model]
pub struct Bad {
    pub m: model!(owned ModelMap<i32, i32>),
}
"#,
            "#[model]",
        ),
        (
            "ModelMap field without model!(owned ...)",
            r#"
use mirui::core::model::ModelMap;
#[model]
pub struct Item { pub x: i32 }
#[model]
pub struct Bad {
    pub m: ModelMap<i32, Item>,
}
"#,
            "model!(owned",
        ),
        (
            "ModelSet field without model!(owned ...)",
            r#"
use mirui::core::model::ModelSet;
#[model]
pub struct Bad {
    pub s: ModelSet<i32>,
}
"#,
            "model!(owned",
        ),
        (
            "reassigning owned ModelMap field",
            r#"
use mirui::core::model::ModelMap;
#[model]
pub struct Item { pub x: i32 }
#[model]
pub struct Bad {
    pub m: model!(owned ModelMap<i32, Item>),
}
#[model]
impl Bad {
    pub fn reset(&mut self) {
        self.m = ModelMap::new();
    }
}
"#,
            "reassign",
        ),
        (
            "cyclic owned ModelMap",
            r#"
use mirui::core::model::ModelMap;
#[model]
pub struct Node {
    pub children: model!(owned ModelMap<i32, Node>),
}
"#,
            "cyclic",
        ),
        (
            "persist on non-persistent ModelMap value",
            r#"
use mirui::core::model::ModelMap;
#[model]
pub struct PlainItem { pub x: i32 }
#[model(persistence(key = "bad"))]
pub struct Store {
    #[persist]
    pub items: model!(owned ModelMap<i32, PlainItem>),
}
"#,
            "PersistValue",
        ),
        (
            "persist on ModelSet with Fixed key",
            r#"
use mirui::core::model::ModelSet;
use mirui::types::Fixed;
#[model(persistence(key = "bad"))]
pub struct Store {
    #[persist]
    pub vals: model!(owned ModelSet<Fixed>),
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
