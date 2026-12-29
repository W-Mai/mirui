//! Opt-in host model reflection seam for `VmRuntime::inspect_models` and
//! `VmRuntime::edit_model`.
//!
//! Host extension `#[model(export, singleton)]` instances and stateful `.mrapi`
//! preview stubs implement [`HostModelReflector`] and filter visibility using
//! [`ActiveNativeImports`] so only host models actually imported/bound by the
//! active module appear in inspector drawers.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use mirui::ecs::World;
use mirui::types::{Color, Fixed};
use mirui_schema::api::{ApiDescription, CallableRef, TyRef, TypeKind, VariantDesc};

use super::types::{ModelEditOp, ModelEditTarget, ModelNodeSnapshot, ScalarInput};
use crate::format::ModuleView;
use crate::model::ModelSlotId;
use crate::val::{Val, ValTag};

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

const STRING_FINGERPRINT_SALT: u64 = 0x5354_525f_534c_4f54;

/// Deterministic 64-bit fingerprint for live string fields (FNV-1a64 salted so
/// in-place string mutations never collide with raw scalar `Val::to_bits()`).
pub const fn string_field_fingerprint(text: &str) -> u64 {
    let bytes = text.as_bytes();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
        i += 1;
    }
    h ^ STRING_FINGERPRINT_SALT
}

/// Compact borrowed field value returned by zero-snapshot-alloc host model
/// reflection queries (such as `mirui-live` delta sync).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HostFieldValue<'a> {
    Bool(bool),
    I32(i32),
    U32(u32),
    F32(f32),
    Fixed(Fixed),
    Color(Color),
    Enum(u32),
    Str(&'a str),
}

impl HostFieldValue<'static> {
    /// Convert a non-handle scalar [`Val`] into a [`HostFieldValue`].
    pub fn from_scalar_val(val: Val) -> Option<Self> {
        Some(match val.tag_enum()? {
            ValTag::Bool => Self::Bool(val.as_bool().ok()?),
            ValTag::I32 => Self::I32(val.as_i32().ok()?),
            ValTag::U32 => Self::U32(val.as_u32().ok()?),
            ValTag::F32 => Self::F32(val.as_f32().ok()?),
            ValTag::Fixed => Self::Fixed(val.as_fixed().ok()?),
            ValTag::Color => Self::Color(val.as_color().ok()?),
            ValTag::Enum => Self::Enum(val.data),
            _ => return None,
        })
    }
}

/// Compact borrowed field edit accepted by [`crate::VmRuntime::edit_host_model_field`].
/// Reuses [`ScalarInput`] directly (zero duplicate scalar type definitions).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HostFieldEdit<'a> {
    Scalar(ScalarInput),
    Str(&'a str),
    Enum(u32),
}

/// Format a described [`TyRef`] as a concise display type name shared across
/// native host-model inspection and offline `.mrapi` stub inspection.
pub fn format_ty_name(ty: &TyRef) -> String {
    match ty {
        TyRef::Unit => String::from("()"),
        TyRef::Bool => String::from("bool"),
        TyRef::Char => String::from("char"),
        TyRef::I8 => String::from("i8"),
        TyRef::I16 => String::from("i16"),
        TyRef::I32 => String::from("i32"),
        TyRef::I64 => String::from("i64"),
        TyRef::Isize => String::from("isize"),
        TyRef::U8 => String::from("u8"),
        TyRef::U16 => String::from("u16"),
        TyRef::U32 => String::from("u32"),
        TyRef::U64 => String::from("u64"),
        TyRef::Usize => String::from("usize"),
        TyRef::F32 => String::from("f32"),
        TyRef::F64 => String::from("f64"),
        TyRef::Str => String::from("&str"),
        TyRef::String => String::from("String"),
        TyRef::Named(p) => String::from(p.name),
        TyRef::Option(t) => format!("Option<{}>", format_ty_name(t)),
        TyRef::Tuple(ts) => {
            let parts: Vec<String> = ts.iter().map(format_ty_name).collect();
            format!("({})", parts.join(", "))
        }
        _ => String::from("Opaque"),
    }
}

/// Error returned when editing a live host singleton model field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostEditError {
    /// No active imported host singleton model matches the target slot.
    NotFound,
    /// The field does not exist or the input value cannot be coerced into its setter type.
    InvalidPayload,
    /// The field exists on the host model but exposes no mutable `set_<field>` / `toggle_<field>` setter.
    ReadOnly,
    /// The native setter or handle resolution trapped at runtime.
    VmError,
}

/// Returns `true` when `param` of a `set_<field>` method accepts values of `field`.
pub fn ty_compatible_for_setter(param: &TyRef, field: &TyRef) -> bool {
    let p = match param {
        TyRef::Into(inner) => inner,
        other => other,
    };
    if p == field {
        return true;
    }
    matches!(
        (p, field),
        (TyRef::Str, TyRef::String) | (TyRef::String, TyRef::Str)
    )
}

/// Return the variants of a unit-only native enum type declared in `desc`, or `None`.
pub fn unit_enum_variants(
    desc: &'static ApiDescription,
    ty: &TyRef,
) -> Option<&'static [VariantDesc]> {
    let TyRef::Named(path) = ty else {
        return None;
    };
    if !path.namespace.is_empty() && path.namespace != desc.namespace {
        return None;
    }
    let type_desc = desc.find_type(path.name)?;
    let TypeKind::Enum { variants } = type_desc.kind else {
        return None;
    };
    if variants.is_empty() || variants.iter().any(|v| !v.fields.is_empty()) {
        return None;
    }
    Some(variants)
}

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

fn callable_matches_model(call: CallableRef, model_name: &str) -> bool {
    match call {
        CallableRef::ModelSingleton(m)
        | CallableRef::ModelGet { model: m, .. }
        | CallableRef::ModelMethod { model: m, .. } => m.name == model_name,
        _ => false,
    }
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
        callable_matches_model(call, model_name)
            && (0..view.native_import_count()).any(|idx| {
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
        self.imports_namespace(desc.namespace)
            && desc.callables().any(|(local_id, call)| {
                callable_matches_model(call, model_name)
                    && self.imports_local(desc.namespace, local_id)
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
