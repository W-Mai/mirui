#![allow(dead_code)]

#[cfg(feature = "persistence")]
use std::cell::RefCell;
#[cfg(feature = "persistence")]
use std::rc::Rc;

use mirui::api::{CallableRef, NativeApi};
#[cfg(feature = "persistence")]
use mirui::core::storage::{MemoryStorage, Storage, StorageError, WriteOutcome};
use mirvm::format::{FunctionFlags, Inst, ModuleBuilder, Op};
use mirvm::{Module, ModulePackage};

/// Package raw MRVM bytecode into a `.mirx` container.
pub fn pack_mirx(mrvm: Vec<u8>) -> Vec<u8> {
    ModulePackage::new(mrvm)
        .encode_mirx()
        .expect("package mirx")
}

/// Package raw MRVM bytecode into `.mirx` and verify it into a [`Module`].
pub fn load_mrvm_mod(mrvm: Vec<u8>) -> Module {
    Module::from_mirx(pack_mirx(mrvm)).expect("valid mirx module")
}

/// Emit a 1-arg wrapper function invoking `mirui`'s `WidgetSpawn` native import.
pub fn mirui_spawn_fn(b: &mut ModuleBuilder, m_dep: u16, widget_name: &str) -> u16 {
    let desc = mirui::api::Mirui::description();
    let callable_id = desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::WidgetSpawn(w) if w.name == widget_name => Some(id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing WidgetSpawn for {widget_name}"));
    let imp = b.add_native_import(m_dep, callable_id, 1, 1);
    b.add_function(
        widget_name,
        FunctionFlags::NONE,
        1,
        1,
        2,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, imp),
            Inst::op(Op::ReturnVal),
        ],
    )
}

/// Convenience variant that registers the `mirui` native dependency automatically.
pub fn mirui_spawn_fn_auto_dep(b: &mut ModuleBuilder, widget_name: &str) -> u16 {
    let desc = mirui::api::Mirui::description();
    let dep = b.add_native_dependency(desc.namespace, desc.version, desc.fingerprint);
    mirui_spawn_fn(b, dep, widget_name)
}

/// Cloneable in-memory persistence store shared by `mirvm` persistence tests.
#[cfg(feature = "persistence")]
#[derive(Clone, Default)]
pub struct SharedStore(pub Rc<RefCell<MemoryStorage>>);

#[cfg(feature = "persistence")]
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
