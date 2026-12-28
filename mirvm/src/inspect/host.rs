//! Opt-in host model reflection seam for `VmRuntime::inspect_models` and
//! `VmRuntime::edit_model`.
//!
//! Host extension `#[model(export, singleton)]` instances and stateful `.mrapi`
//! preview stubs implement [`HostModelReflector`] and filter visibility using
//! [`ActiveNativeImports`] so only host models actually imported/bound by the
//! active module appear in inspector drawers.

use alloc::string::String;
use alloc::vec::Vec;

use mirui::ecs::World;
use mirui_schema::api::{ApiDescription, CallableRef};

use super::types::{ModelEditOp, ModelEditTarget, ModelNodeSnapshot};
use crate::format::ModuleView;

/// High-bit tag reserving `ModelSlotId` values for host-reflected models
/// (disjoint from VM-owned `DynamicModelSlot` indices).
pub const HOST_MODEL_SLOT_BIT: u32 = 1 << 31;

/// Verified native imports referenced by one active loaded module.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActiveNativeImports {
    entries: Vec<(String, u16)>,
}

impl ActiveNativeImports {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn from_view(view: ModuleView<'_>) -> Self {
        let count = usize::from(view.native_import_count());
        let mut entries = Vec::with_capacity(count);
        for idx in 0..view.native_import_count() {
            let Some(import) = view.get_native_import(idx) else {
                continue;
            };
            let Some(dep) = view.get_native_dep(import.dependency) else {
                continue;
            };
            let Some(ns) = view.get_str(dep.namespace_str_idx) else {
                continue;
            };
            entries.push((String::from(ns), import.local_id));
        }
        Self { entries }
    }

    /// Whether the active module imports at least one callable from `namespace`.
    pub fn imports_namespace(&self, namespace: &str) -> bool {
        self.entries.iter().any(|(ns, _)| ns == namespace)
    }

    /// Whether the active module imports `(namespace, local_id)`.
    pub fn imports_local(&self, namespace: &str, local_id: u16) -> bool {
        self.entries
            .iter()
            .any(|(ns, id)| ns == namespace && *id == local_id)
    }

    /// Whether the active module imports the singleton lookup or any field/method
    /// callable belonging to `model_name` in `desc`.
    pub fn imports_model(&self, desc: &ApiDescription, model_name: &str) -> bool {
        if !self.imports_namespace(desc.namespace) {
            return false;
        }
        desc.callables().any(|(local_id, call)| {
            let matches_model = match call {
                CallableRef::ModelSingleton(m)
                | CallableRef::ModelGet { model: m, .. }
                | CallableRef::ModelMethod { model: m, .. } => m.name == model_name,
                _ => false,
            };
            matches_model && self.imports_local(desc.namespace, local_id)
        })
    }
}

/// Generic host-side reflection & editing hook for native or stubbed models.
pub trait HostModelReflector {
    /// Snapshot host models that should be visible for the module whose active
    /// native imports are listed in `active`. Implementations MUST obey the
    /// opt-in invariant and omit unreferenced host models.
    fn snapshot_host_models(
        &self,
        world: &World,
        active: &ActiveNativeImports,
    ) -> Vec<ModelNodeSnapshot>;

    /// Apply a path-addressed edit to a host-reflected model whose `target.slot`
    /// has [`HOST_MODEL_SLOT_BIT`] set. Returns `true` if handled and mutated.
    fn edit_host_model(
        &self,
        world: &mut World,
        target: &ModelEditTarget,
        op: &ModelEditOp,
    ) -> bool;
}
