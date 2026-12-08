//! Shared metadata tables and AST/wire utility helpers for lowering.

use std::collections::BTreeMap;

use mirui::types::{Color, Fixed};
use mirui_schema::color::ColorTokenId;
use mirvm::format::{KeyPart, ModelChildKind};
use mirvm::val::Val;
use syn::{ReturnType, Type};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ExprTy {
    Transition,
    Unit,
    Bool,
    I32,
    U32,
    Fixed,
    Color,
    ColorToken,
    Dimension,
    Enum(u16),
    Str,
    Entity,
    Option,
    Signal,
    Unknown,
}

#[derive(Clone)]
pub(super) struct EnumMeta {
    pub(super) type_id: u16,
    pub(super) has_payloads: bool,
    pub(super) variants: BTreeMap<String, (u32, Option<ExprTy>)>,
}

#[derive(Clone, Debug)]
pub(super) struct OwnedChildMeta {
    pub(super) field_name: String,
    pub(super) model_name: String,
    pub(super) kind: ModelChildKind,
    pub(super) key_parts: Vec<KeyPart>,
}

pub(super) struct ModelMeta {
    pub(super) slot_index: u8,
    pub(super) fields: BTreeMap<String, (u16, ExprTy)>,
    pub(super) owned_children: Vec<OwnedChildMeta>,
    pub(super) schema_field_count: u16,
}

pub(super) fn path_to_string(path: &syn::Path) -> String {
    path.segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}

/// The name an identifier declares: `r#count` and `count` name the same
/// field or method.
pub(super) fn ident_name(ident: &syn::Ident) -> String {
    syn::ext::IdentExt::unraw(ident).to_string()
}

pub(super) fn type_short_name(ty: &Type) -> String {
    match ty {
        Type::Path(tp) => tp
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default(),
        Type::Tuple(t) if t.elems.is_empty() => "()".into(),
        Type::Reference(r) => format!("&{}", type_short_name(&r.elem)),
        _ => String::new(),
    }
}

pub(super) fn return_type_short_name(ret: &ReturnType) -> String {
    match ret {
        ReturnType::Default => "()".into(),
        ReturnType::Type(_, ty) => type_short_name(ty),
    }
}

pub(super) fn default_val_for_ty(ty: ExprTy) -> Val {
    match ty {
        ExprTy::Bool => Val::bool(false),
        ExprTy::I32 => Val::i32(0),
        ExprTy::U32 => Val::u32(0),
        ExprTy::Fixed => Val::fixed(Fixed::ZERO),
        ExprTy::Color => Val::color(Color::rgba(0, 0, 0, 0)),
        ExprTy::ColorToken => Val::builtin_color_token(ColorTokenId::Primary),
        ExprTy::Dimension => Val::dimension_auto(),
        ExprTy::Enum(type_id) => Val::enum_val(type_id, 0),
        ExprTy::Option => Val::NONE,
        _ => Val::UNIT,
    }
}

pub(super) fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
