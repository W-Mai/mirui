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
use crate::model::ModelSlotId;

/// High-bit tag reserving `ModelSlotId` values for host-reflected models
/// (disjoint from VM-owned `DynamicModelSlot` indices).
pub const HOST_MODEL_SLOT_BIT: u32 = 1 << 31;

/// Number of low bits reserved for per-extension host model instance indices
/// (`0..=2047`) inside a [`HOST_MODEL_SLOT_BIT`] slot ID.
pub const HOST_MODEL_INSTANCE_BITS: u32 = 11;

/// Bit mask extracting the per-extension instance index from a host model slot ID.
pub const HOST_MODEL_INSTANCE_MASK: u32 = (1 << HOST_MODEL_INSTANCE_BITS) - 1;

/// Maximum nesting depth traversed for `OWNED_CHILD` host singleton models.
pub const MAX_HOST_MODEL_DEPTH: usize = 16;

/// Compute the deterministic 20-bit namespace tag embedded into host model slot IDs.
pub const fn host_model_namespace_tag(namespace: &str) -> u32 {
    let bytes = namespace.as_bytes();
    let mut hash: u32 = 0x811c_9dc5;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u32;
        hash = hash.wrapping_mul(0x0100_0193);
        i += 1;
    }
    (hash ^ (hash >> 20)) & 0x000F_FFFF
}

/// Compute the canonical, order-independent [`ModelSlotId`] for host-reflected
/// model instance `instance_id` within native extension `namespace`.
///
/// Both offline `.mrapi` preview stubs and live device firmware derive identical
/// slot IDs regardless of how many other extensions are loaded or in what order.
pub const fn host_model_slot_id(namespace: &str, instance_id: u32) -> ModelSlotId {
    let ns_tag = host_model_namespace_tag(namespace);
    ModelSlotId(
        HOST_MODEL_SLOT_BIT
            | (ns_tag << HOST_MODEL_INSTANCE_BITS)
            | (instance_id & HOST_MODEL_INSTANCE_MASK),
    )
}

/// Returns `true` when `slot` refers to a host-reflected singleton or owned child model.
pub const fn is_host_model_slot(slot: ModelSlotId) -> bool {
    (slot.0 & HOST_MODEL_SLOT_BIT) != 0
}

/// Zero-allocation check for whether a verified module directly imports the
/// singleton lookup or any field/method callable belonging to `model_name` in `desc`.
pub fn view_imports_model(view: ModuleView<'_>, desc: &ApiDescription, model_name: &str) -> bool {
    let mut target_dep = None;
    for i in 0..view.native_dep_count() {
        if let Some(dep) = view.get_native_dep(i)
            && view.get_str(dep.namespace_str_idx) == Some(desc.namespace)
        {
            target_dep = Some(i);
            break;
        }
    }
    let Some(target_dep) = target_dep else {
        return false;
    };
    desc.callables().any(|(local_id, call)| {
        let matches_model = match call {
            CallableRef::ModelSingleton(m)
            | CallableRef::ModelGet { model: m, .. }
            | CallableRef::ModelMethod { model: m, .. } => m.name == model_name,
            _ => false,
        };
        if !matches_model {
            return false;
        }
        (0..view.native_import_count()).any(|idx| {
            view.get_native_import(idx)
                .is_some_and(|imp| imp.dependency == target_dep && imp.local_id == local_id)
        })
    })
}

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
