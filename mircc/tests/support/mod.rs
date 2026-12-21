//! Compile-and-mount helpers shared by the native-parity integration tests.

#![allow(dead_code)]

pub mod conformance;

use std::cell::RefCell;
use std::rc::Rc;

use mircc::Compiler;
use mirui::app::App;
use mirui::core::reactive::flush_signal_dirty;
use mirui::core::storage::{MemoryStorage, Storage, StorageError, WriteOutcome};
use mirui::ecs::{Entity, World};
use mirui::input::event::gesture::GestureEvent;
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::{Fixed, PhysicalRect};
use mirui::ui::IdMap;
use mirui::ui::widgets::Text;
use mirvm::ModulePackage;
use mirvm::runtime::{MirvmAppExt, VmRuntime};

pub type Headless = App<FramebufSurface<fn(&[u8], PhysicalRect)>>;

/// Cloneable in-memory persistence store shared across `mircc` persistence tests.
#[derive(Clone, Default)]
pub struct SharedStore(pub Rc<RefCell<MemoryStorage>>);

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

/// Package raw MRVM bytecode into a valid `.mirx` container.
pub fn pack_mirx(mrvm: Vec<u8>) -> Vec<u8> {
    ModulePackage::new(mrvm)
        .encode_mirx()
        .expect("package mirx")
}

/// Package raw MRVM bytecode into `.mirx` and verify it into a [`mirvm::Module`].
pub fn load_mrvm_mod(mrvm: Vec<u8>) -> mirvm::Module {
    mirvm::Module::from_mirx(pack_mirx(mrvm)).expect("valid mirx module")
}

/// Compile `source`, mount its exported `panel` compose, and step once.
pub fn mount(source: &str) -> Headless {
    let out = Compiler::new().compile_str(source).expect("compile module");
    let module = load_mrvm_mod(out.mrvm_bytes);
    let mut app = App::headless(240, 160);
    let root = app.spawn_root().id();
    let id = app.load_module(&module).expect("load module").id();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).expect("mount panel");
    app.step();
    app
}

pub fn entity(world: &World, name: &str) -> Entity {
    world.resource::<IdMap>().unwrap().get(name).unwrap()
}

pub fn text(world: &World, name: &str) -> String {
    world
        .get::<Text>(entity(world, name))
        .expect("text widget")
        .resolve(None)
        .into_owned()
}

pub fn tap(app: &mut Headless, name: &str) {
    let target = entity(&app.world, name);
    mirui::__macro_support::dispatch_entity_gesture(
        &mut app.world,
        &GestureEvent::Tap {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            target,
        },
        10,
    )
    .expect("dispatch tap");
    mirui::__macro_support::flush_entity_events(&mut app.world).expect("flush events");
    flush_signal_dirty(&mut app.world);
}
