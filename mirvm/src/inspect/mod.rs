//! Unified `#![no_std] + alloc` `#[mirui::model]` tree inspection and
//! path-addressed live editing core for Web Playground, `mirui-live`, and
//! `mircc preview`.

mod edit;
mod host;
pub(crate) mod native;
mod read;
mod types;

pub(crate) use edit::edit_model;
pub use host::{
    ActiveNativeImports, HOST_MODEL_INSTANCE_BITS, HOST_MODEL_INSTANCE_MASK, HOST_MODEL_SLOT_BIT,
    HostEditError, HostFieldEdit, HostFieldValue, HostModelReflector, MAX_HOST_MODEL_DEPTH,
    format_ty_name, host_model_namespace_tag, host_model_slot_id, is_host_model_slot,
    string_field_fingerprint, ty_compatible_for_setter, unit_enum_variants, view_imports_model,
};
pub use read::decode_raw_val;
pub(crate) use read::inspect_models;
pub use types::{
    DimensionKind, FieldPathSeg, FloatWidth, InspectedChild, InspectedEnumVariant, InspectedField,
    InspectedMapEntry, InspectedNamedValue, InspectedSetEntry, InspectedValue, IntWidth,
    ModelEditOp, ModelEditTarget, ModelNodeSnapshot, ScalarInput, builtin_color_token_decl_names,
    parse_hex_color,
};
