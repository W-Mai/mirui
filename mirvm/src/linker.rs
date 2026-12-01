//! Unified per-`App` `ModuleRegistry` linker for 3×3 (`host` / `rs` / `mirx`) interop.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use mirui::ecs::{Entity, World};
use mirui_schema::extension::ExtensionSchema;

use crate::error::VmError;
use crate::runtime::ModuleId;
use crate::val::Val;

/// Host-exported `#[model(export)]` bridge invoked from `mirvm` bytecode.
pub trait HostModelBridge: 'static {
    fn schema_name(&self) -> &str;
    fn get_field(&self, world: &World, field_idx: u16) -> Result<Val, VmError>;
    fn call_method(&self, world: &mut World, method_idx: u16, args: &[Val])
    -> Result<Val, VmError>;
}

/// Host-exported `#[compose(export)]` bridge mounted from `mirvm` blueprints.
pub trait HostComposeBridge: 'static {
    fn name(&self) -> &str;
    fn mount(&self, world: &mut World, parent: Entity, args: &[Val]) -> Result<Entity, VmError>;
}

/// Host-exported function callback (`#[resource(export)]` or host utility).
pub trait HostFnBridge: 'static {
    fn name(&self) -> &str;
    fn call(&self, world: &mut World, args: &[Val]) -> Result<Val, VmError>;
}

/// Per-`App` linker registry holding host exports and extension schemas.
///
/// Strictly scoped to one `VmRuntime` / `World` with zero global static state.
#[derive(Default)]
pub struct ModuleRegistry {
    host_models: Vec<(String, Box<dyn HostModelBridge>)>,
    host_composes: Vec<(String, Box<dyn HostComposeBridge>)>,
    host_fns: Vec<(String, Box<dyn HostFnBridge>)>,
    module_composes: Vec<(String, ModuleId)>,
    extensions: Vec<&'static ExtensionSchema>,
}

impl ModuleRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_host_model(&mut self, bridge: impl HostModelBridge) {
        let key = String::from(bridge.schema_name());
        if let Some(existing) = self.host_models.iter_mut().find(|(k, _)| *k == key) {
            existing.1 = Box::new(bridge);
        } else {
            self.host_models.push((key, Box::new(bridge)));
        }
    }

    pub fn register_host_compose(&mut self, bridge: impl HostComposeBridge) {
        let key = String::from(bridge.name());
        if let Some(existing) = self.host_composes.iter_mut().find(|(k, _)| *k == key) {
            existing.1 = Box::new(bridge);
        } else {
            self.host_composes.push((key, Box::new(bridge)));
        }
    }

    pub fn register_host_fn(&mut self, bridge: impl HostFnBridge) {
        let key = String::from(bridge.name());
        if let Some(existing) = self.host_fns.iter_mut().find(|(k, _)| *k == key) {
            existing.1 = Box::new(bridge);
        } else {
            self.host_fns.push((key, Box::new(bridge)));
        }
    }

    pub fn register_extension(&mut self, schema: &'static ExtensionSchema) {
        if !self
            .extensions
            .iter()
            .any(|s| s.namespace == schema.namespace && s.version == schema.version)
        {
            self.extensions.push(schema);
        }
    }

    pub fn find_host_model(&self, name: &str) -> Option<&dyn HostModelBridge> {
        self.host_models
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, b)| b.as_ref())
    }

    pub fn find_host_compose(&self, name: &str) -> Option<&dyn HostComposeBridge> {
        self.host_composes
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, b)| b.as_ref())
    }

    pub fn find_host_fn(&self, name: &str) -> Option<&dyn HostFnBridge> {
        self.host_fns
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, b)| b.as_ref())
    }

    pub fn register_module_compose(&mut self, export_name: &str, provider: ModuleId) {
        let key = String::from(export_name);
        if let Some(existing) = self.module_composes.iter_mut().find(|(k, _)| *k == key) {
            existing.1 = provider;
        } else {
            self.module_composes.push((key, provider));
        }
    }

    pub fn unregister_module_exports(&mut self, provider: ModuleId) {
        self.module_composes.retain(|(_, id)| *id != provider);
    }

    pub fn find_module_compose(&self, export_name: &str) -> Option<ModuleId> {
        self.module_composes
            .iter()
            .find(|(k, _)| k == export_name)
            .map(|(_, id)| *id)
    }

    pub fn extensions(&self) -> &[&'static ExtensionSchema] {
        &self.extensions
    }
}
