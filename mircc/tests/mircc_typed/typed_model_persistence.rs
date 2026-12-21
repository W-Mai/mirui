//! A `#[model(persistence)]` struct in a dynamic module saves and restores
//! the records the native build of the same declaration does.

use crate::support;
use std::cell::RefCell;
use std::rc::Rc;

use mirui::app::App;
use mirui::core::persistence::PersistencePlugin;
use mirui::core::storage::{MemoryStorage, Storage, StorageError, WriteOutcome};
use mirvm::runtime::{MirvmAppExt, ModuleId, VmRuntime};
use mirvm::val::Val;
use support::Headless;
use support::conformance::compile;

crate::dual_module!(prefs {
    #[model(persistence)]
    pub struct Window {
        #[persist]
        pub width: u16,
        #[persist]
        pub title: String,
        pub hovered: bool,
    }

    #[model]
    impl Window {
        pub fn new() -> Self {
            Self { width: 320, title: String::from("main"), hovered: false }
        }

        pub fn resize(&mut self, width: u16) {
            self.width = width;
        }
    }

    #[model(persistence(key = "prefs"))]
    pub struct Prefs {
        #[persist]
        #[observe]
        pub r#count: i32,
        #[persist]
        #[observe]
        pub level: u8,
        #[persist]
        pub dark: bool,
        #[persist]
        #[observe]
        pub name: String,
        #[persist]
        #[observe]
        pub limit: Option<u32>,
        #[persist]
        pub window: model!(owned Window),
        pub transient: i32,
    }

    #[model]
    impl Prefs {
        pub fn new() -> Self {
            Self {
                count: 1,
                level: 2,
                dark: false,
                name: String::from("guest"),
                limit: None,
                window: Window::new().into(),
                transient: 0,
            }
        }

        pub fn edit(&mut self) {
            self.count += 10;
            self.level = 200;
            self.dark = true;
            self.name = String::from("ada");
            self.limit = Some(7);
            self.transient = 99;
        }

        pub fn reject(&mut self) -> Result<(), u8> {
            self.count = 5;
            Err(1)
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

fn app(store: &SharedStore) -> Headless {
    let mut app: Headless = App::headless(16, 16);
    app.add_plugin(PersistencePlugin::new(store.clone()));
    app
}

fn stored(store: &SharedStore) -> Vec<u8> {
    store.read("prefs").unwrap().expect("a stored record")
}

fn vm(store: &SharedStore) -> (Headless, ModuleId) {
    let module = compile(prefs::SOURCE).unwrap_or_else(|error| panic!("{error}"));
    let mut app = app(store);
    let id = app.load_module(&module).expect("load").id();
    (app, id)
}

fn prefs_slot(app: &Headless, id: ModuleId) -> mirvm::model::ModelSlotId {
    let rt = app.world.resource::<VmRuntime>().unwrap();
    let slots = rt.module_model_slots(id).unwrap();
    *slots
        .iter()
        .find(|&&slot| rt.get_model_slot(slot).unwrap().name == "Prefs")
        .unwrap()
}

fn read(app: &Headless, id: ModuleId, field: &str) -> Val {
    VmRuntime::read_model_field_named(&app.world, prefs_slot(app, id), field).unwrap()
}

fn edit_vm(app: &mut Headless, id: ModuleId) {
    let slot = prefs_slot(app, id);
    VmRuntime::call_model_method(&mut app.world, id, slot, "edit", &[]).unwrap();
}

#[test]
fn records_match_the_native_build() {
    let native = SharedStore::default();
    let mut native_app = app(&native);
    let handle = native_app.add_model(prefs::Prefs::new()).finish();
    handle.edit();
    native_app.persistence().save_all().unwrap();

    let dynamic = SharedStore::default();
    let (mut vm_app, id) = vm(&dynamic);
    edit_vm(&mut vm_app, id);
    vm_app.persistence().save_all().unwrap();

    assert_eq!(stored(&dynamic), stored(&native));
}

/// An owned instance's update is one of its owner's: it makes the owner's
/// record a save candidate, as a native child handle's update does.
#[test]
fn a_child_update_saves_its_owner_like_the_native_build() {
    let native = SharedStore::default();
    let mut native_app = app(&native);
    let handle = native_app.add_model(prefs::Prefs::new()).finish();
    native_app.persistence().save_all().unwrap();
    native.clone().remove("prefs").unwrap();
    handle.window().resize(640);
    native_app.persistence().save_all().unwrap();

    let dynamic = SharedStore::default();
    let (mut vm_app, id) = vm(&dynamic);
    vm_app.persistence().save_all().unwrap();
    dynamic.clone().remove("prefs").unwrap();
    let window = {
        let rt = vm_app.world.resource::<VmRuntime>().unwrap();
        *rt.module_model_slots(id)
            .unwrap()
            .iter()
            .find(|&&slot| rt.get_model_slot(slot).unwrap().name == "Window")
            .unwrap()
    };
    VmRuntime::call_model_method(&mut vm_app.world, id, window, "resize", &[Val::u32(640)])
        .unwrap();
    vm_app.persistence().save_all().unwrap();

    assert_eq!(stored(&dynamic), stored(&native));
}

#[test]
fn a_dynamic_model_restores_a_native_record() {
    let store = SharedStore::default();
    let mut native_app = app(&store);
    native_app.add_model(prefs::Prefs::new()).finish().edit();
    native_app.persistence().save_all().unwrap();

    let (vm_app, id) = vm(&store);
    assert_eq!(read(&vm_app, id, "count"), Val::i32(11));
    assert_eq!(read(&vm_app, id, "level"), Val::u32(200));
    assert_eq!(read(&vm_app, id, "dark"), Val::bool(true));
    assert_eq!(read(&vm_app, id, "limit"), Val::u32(7));
    assert_eq!(read(&vm_app, id, "transient"), Val::i32(0), "not persisted");
}

#[test]
fn a_native_model_restores_a_dynamic_record() {
    let store = SharedStore::default();
    let (mut vm_app, id) = vm(&store);
    edit_vm(&mut vm_app, id);
    vm_app.persistence().save_all().unwrap();

    let mut native_app = app(&store);
    let restored = native_app.add_model(prefs::Prefs::new()).finish();
    assert_eq!(restored.count(), 11);
    assert_eq!(restored.level(), 200);
    assert_eq!(restored.name(), "ada");
    assert_eq!(restored.limit(), Some(7));
}

/// A rejected update keeps its writes and, as a Model handle does, makes the
/// record a save candidate without publishing.
#[test]
fn a_rejected_update_is_saved_like_the_native_build() {
    let native = SharedStore::default();
    let mut native_app = app(&native);
    let handle = native_app.add_model(prefs::Prefs::new()).finish();
    native_app.persistence().save_all().unwrap();
    native.clone().remove("prefs").unwrap();
    assert_eq!(handle.reject(), Err(1));
    native_app.persistence().save_all().unwrap();

    let dynamic = SharedStore::default();
    let (mut vm_app, id) = vm(&dynamic);
    vm_app.persistence().save_all().unwrap();
    dynamic.clone().remove("prefs").unwrap();
    let slot = prefs_slot(&vm_app, id);
    let notified = |app: &Headless| {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        let slot = rt.get_model_slot(slot).unwrap();
        let count = slot.field_index("count").unwrap();
        slot.fields[usize::from(count)]
            .signal
            .as_ref()
            .expect("observed field signal")
            .get_untracked()
    };
    let before = notified(&vm_app);
    VmRuntime::call_model_method(&mut vm_app.world, id, slot, "reject", &[]).unwrap();
    assert_eq!(read(&vm_app, id, "count"), Val::i32(5));
    assert_eq!(notified(&vm_app), before, "an Err publishes nothing");
    vm_app.persistence().save_all().unwrap();

    assert_eq!(stored(&dynamic), stored(&native));
}
