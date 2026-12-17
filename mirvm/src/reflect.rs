//! Compact, strippable reflection metadata (`SectionKind::ModelTypes`) for
//! `#[mirui::model]` inspection and path-addressed live editing.
//!
//! All identifier strings reuse `SectionKind::Strings` indices (`u16`), keeping
//! the section compact and strippable via `--strip-reflection` with zero impact
//! on VM execution or hot-reload migration.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::error::VerifyError;
use crate::format::{ModelChildKind, ModelSchema, ModuleView};

/// Sentinel string index when a reflection entry carries no name (e.g. tuple variant fields).
pub const NO_REFLECT_STR: u16 = u16::MAX;
/// Sentinel type index when an owned child has no map/set key (`Model` / `ModelList`).
pub const NO_REFLECT_TYPE: u16 = u16::MAX;
/// Maximum value recursion depth when formatting or inspecting indirected types.
pub const MAX_REFLECT_DEPTH: usize = 24;

/// Flags on [`ModelLogicalField::flags`].
pub mod field_flags {
    pub const OBSERVED: u8 = 1 << 0;
    pub const PERSISTED: u8 = 1 << 1;
    pub const SYNTHETIC: u8 = 1 << 2;
    pub const ALL: u8 = OBSERVED | PERSISTED | SYNTHETIC;
}

/// Syntax style of an enum variant declaration.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReflectVariantStyle {
    Unit = 0,
    Tuple = 1,
    Struct = 2,
}

impl ReflectVariantStyle {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Unit),
            1 => Some(Self::Tuple),
            2 => Some(Self::Struct),
            _ => None,
        }
    }
}

/// One field inside a [`ReflectType::Struct`] or [`ReflectVariant`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReflectField {
    /// Index into `SectionKind::Strings`, or [`NO_REFLECT_STR`] for unnamed tuple fields.
    pub name_str: u16,
    /// Index into [`ModelTypesSchema::types`].
    pub ty: u16,
    /// Slot offset relative to the enclosing struct or enum value's first slot.
    pub slot_offset: u16,
}

/// One variant inside a [`ReflectType::Enum`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReflectVariant {
    pub name_str: u16,
    pub disc: u32,
    pub style: ReflectVariantStyle,
    pub fields: Vec<ReflectField>,
}

/// Reflected type entry in [`ModelTypesSchema::types`].
///
/// All value-inlined child type IDs (`Option`, `Result`, `Array`, `Tuple`,
/// `Struct`, `Enum`, `Transition`) must strictly precede the parent entry
/// (`child_ty < parent_ty`), guaranteeing DAG acyclicity with zero-allocation
/// verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReflectType {
    Unit,
    Bool,
    Char,
    I8,
    I16,
    I32,
    I64,
    Isize,
    U8,
    U16,
    U32,
    U64,
    Usize,
    F32,
    F64,
    Fixed,
    Color,
    ColorToken {
        slots: u16,
    },
    Dimension {
        slots: u16,
    },
    Transition {
        inner_ty: u16,
        slots: u16,
    },
    Entity,
    /// Mutable `alloc::string::String` (`StringSlot` or initial `ConstStr`).
    String,
    /// Read-only `&'static str` (`ConstStr`).
    StaticStr,
    Option {
        inner: u16,
        boxed: bool,
        slots: u16,
    },
    Result {
        ok: u16,
        err: u16,
        boxed: bool,
        slots: u16,
    },
    Array {
        elem: u16,
        len: u32,
        elem_slots: u16,
    },
    Vec {
        elem: u16,
        elem_slots: u16,
        elem_owns: bool,
    },
    CowSlice {
        elem: u16,
        elem_slots: u16,
    },
    Tuple {
        /// `(elem_ty, slot_offset)` for each tuple element.
        elems: Vec<(u16, u16)>,
        slots: u16,
    },
    Struct {
        name_str: u16,
        slots: u16,
        fields: Vec<ReflectField>,
    },
    Enum {
        name_str: u16,
        boxed: bool,
        /// Enum schema ID for `Val::enum_val(type_id, disc)` when `boxed`, or `u16::MAX`.
        enum_type_id: u16,
        slots: u16,
        variants: Vec<ReflectVariant>,
    },
    Opaque {
        name_str: u16,
        slots: u16,
    },
}

impl ReflectType {
    /// Number of VM `Val` slots occupied by a value of this reflected type.
    pub fn slot_count(&self) -> u16 {
        match self {
            Self::Unit => 0,
            Self::Bool
            | Self::Char
            | Self::I8
            | Self::I16
            | Self::I32
            | Self::Isize
            | Self::U8
            | Self::U16
            | Self::U32
            | Self::Usize
            | Self::F32
            | Self::Fixed
            | Self::Color
            | Self::Entity
            | Self::String
            | Self::StaticStr
            | Self::Vec { .. } => 1,
            Self::I64 | Self::U64 | Self::F64 => 2,
            Self::CowSlice { .. } => 3,
            Self::ColorToken { slots }
            | Self::Dimension { slots }
            | Self::Transition { slots, .. }
            | Self::Option { slots, .. }
            | Self::Result { slots, .. }
            | Self::Tuple { slots, .. }
            | Self::Struct { slots, .. }
            | Self::Enum { slots, .. }
            | Self::Opaque { slots, .. } => *slots,
            Self::Array {
                len, elem_slots, ..
            } => u32::from(*elem_slots)
                .saturating_mul(*len)
                .min(u32::from(u16::MAX)) as u16,
        }
    }
}

/// Logical declared (or compiler-synthesized) value field of a `#[model]` struct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelLogicalField {
    pub name_str: u16,
    pub flags: u8,
    pub slot_offset: u16,
    pub slot_count: u16,
    pub ty: u16,
}

impl ModelLogicalField {
    pub const fn is_observed(self) -> bool {
        (self.flags & field_flags::OBSERVED) != 0
    }

    pub const fn is_persisted(self) -> bool {
        (self.flags & field_flags::PERSISTED) != 0
    }

    pub const fn is_synthetic(self) -> bool {
        (self.flags & field_flags::SYNTHETIC) != 0
    }
}

/// Extended reflection record for one entry in `ModelSchema::children`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelChildReflect {
    pub field_name_str: u16,
    /// Reflected key type ID for `ModelMap<K, M>` / `ModelSet<K>`, or [`NO_REFLECT_TYPE`].
    pub key_ty: u16,
}

/// Reflection metadata for one `#[model]` struct (1-to-1 with `SectionKind::Models`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelReflectEntry {
    pub fields: Vec<ModelLogicalField>,
    pub children: Vec<ModelChildReflect>,
}

/// Full `SectionKind::ModelTypes` payload.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelTypesSchema {
    pub types: Vec<ReflectType>,
    pub models: Vec<ModelReflectEntry>,
}

mod tag {
    pub const UNIT: u8 = 0;
    pub const BOOL: u8 = 1;
    pub const CHAR: u8 = 2;
    pub const I8: u8 = 3;
    pub const I16: u8 = 4;
    pub const I32: u8 = 5;
    pub const I64: u8 = 6;
    pub const ISIZE: u8 = 7;
    pub const U8: u8 = 8;
    pub const U16: u8 = 9;
    pub const U32: u8 = 10;
    pub const U64: u8 = 11;
    pub const USIZE: u8 = 12;
    pub const F32: u8 = 13;
    pub const F64: u8 = 14;
    pub const FIXED: u8 = 15;
    pub const COLOR: u8 = 16;
    pub const COLOR_TOKEN: u8 = 17;
    pub const DIMENSION: u8 = 18;
    pub const TRANSITION: u8 = 19;
    pub const ENTITY: u8 = 20;
    pub const STRING: u8 = 21;
    pub const STATIC_STR: u8 = 22;
    pub const OPTION: u8 = 23;
    pub const RESULT: u8 = 24;
    pub const ARRAY: u8 = 25;
    pub const VEC: u8 = 26;
    pub const COW_SLICE: u8 = 27;
    pub const TUPLE: u8 = 28;
    pub const STRUCT: u8 = 29;
    pub const ENUM: u8 = 30;
    pub const OPAQUE: u8 = 31;
}

impl ModelTypesSchema {
    pub fn is_empty(&self) -> bool {
        self.models.is_empty() && self.types.is_empty()
    }

    pub fn encode(&self) -> Vec<u8> {
        if self.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        out.extend_from_slice(&(self.types.len() as u16).to_le_bytes());
        out.extend_from_slice(&(self.models.len() as u16).to_le_bytes());
        for ty in &self.types {
            encode_type(&mut out, ty);
        }
        for model in &self.models {
            out.extend_from_slice(&(model.fields.len() as u16).to_le_bytes());
            for field in &model.fields {
                out.extend_from_slice(&field.name_str.to_le_bytes());
                out.push(field.flags);
                out.extend_from_slice(&field.slot_offset.to_le_bytes());
                out.extend_from_slice(&field.slot_count.to_le_bytes());
                out.extend_from_slice(&field.ty.to_le_bytes());
            }
            out.extend_from_slice(&(model.children.len() as u16).to_le_bytes());
            for child in &model.children {
                out.extend_from_slice(&child.field_name_str.to_le_bytes());
                out.extend_from_slice(&child.key_ty.to_le_bytes());
            }
        }
        out
    }

    /// Decode an already-verified `SectionKind::ModelTypes` slice.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() {
            return None;
        }
        let mut cur = Cursor::new(bytes);
        let type_count = cur.u16()?;
        let model_count = cur.u16()?;
        let mut types = Vec::with_capacity(usize::from(type_count));
        for _ in 0..type_count {
            types.push(decode_type(&mut cur)?);
        }
        let mut models = Vec::with_capacity(usize::from(model_count));
        for _ in 0..model_count {
            let field_count = cur.u16()?;
            let mut fields = Vec::with_capacity(usize::from(field_count));
            for _ in 0..field_count {
                let name_str = cur.u16()?;
                let flags = cur.u8()?;
                let slot_offset = cur.u16()?;
                let slot_count = cur.u16()?;
                let ty = cur.u16()?;
                fields.push(ModelLogicalField {
                    name_str,
                    flags,
                    slot_offset,
                    slot_count,
                    ty,
                });
            }
            let child_count = cur.u16()?;
            let mut children = Vec::with_capacity(usize::from(child_count));
            for _ in 0..child_count {
                let field_name_str = cur.u16()?;
                let key_ty = cur.u16()?;
                children.push(ModelChildReflect {
                    field_name_str,
                    key_ty,
                });
            }
            models.push(ModelReflectEntry { fields, children });
        }
        if !cur.is_eof() {
            return None;
        }
        Some(Self { types, models })
    }

    /// Format a human-readable Rust type signature for `ty_id`.
    pub fn format_type_name(&self, view: &ModuleView<'_>, ty_id: u16) -> String {
        self.format_type_name_at(view, ty_id, 0)
    }

    fn format_type_name_at(&self, view: &ModuleView<'_>, ty_id: u16, depth: usize) -> String {
        if depth > MAX_REFLECT_DEPTH {
            return String::from("_");
        }
        let Some(ty) = self.types.get(usize::from(ty_id)) else {
            return String::from("_");
        };
        let d = depth + 1;
        match ty {
            ReflectType::Unit => String::from("()"),
            ReflectType::Bool => String::from("bool"),
            ReflectType::Char => String::from("char"),
            ReflectType::I8 => String::from("i8"),
            ReflectType::I16 => String::from("i16"),
            ReflectType::I32 => String::from("i32"),
            ReflectType::I64 => String::from("i64"),
            ReflectType::Isize => String::from("isize"),
            ReflectType::U8 => String::from("u8"),
            ReflectType::U16 => String::from("u16"),
            ReflectType::U32 => String::from("u32"),
            ReflectType::U64 => String::from("u64"),
            ReflectType::Usize => String::from("usize"),
            ReflectType::F32 => String::from("f32"),
            ReflectType::F64 => String::from("f64"),
            ReflectType::Fixed => String::from("Fixed"),
            ReflectType::Color => String::from("Color"),
            ReflectType::ColorToken { .. } => String::from("ColorToken"),
            ReflectType::Dimension { .. } => String::from("Dimension"),
            ReflectType::Transition { .. } => String::from("Transition"),
            ReflectType::Entity => String::from("Entity"),
            ReflectType::String => String::from("String"),
            ReflectType::StaticStr => String::from("&'static str"),
            ReflectType::Option { inner, .. } => {
                format!("Option<{}>", self.format_type_name_at(view, *inner, d))
            }
            ReflectType::Result { ok, err, .. } => format!(
                "Result<{}, {}>",
                self.format_type_name_at(view, *ok, d),
                self.format_type_name_at(view, *err, d)
            ),
            ReflectType::Array { elem, len, .. } => {
                format!("[{}; {len}]", self.format_type_name_at(view, *elem, d))
            }
            ReflectType::Vec { elem, .. } => {
                format!("Vec<{}>", self.format_type_name_at(view, *elem, d))
            }
            ReflectType::CowSlice { elem, .. } => {
                format!(
                    "Cow<'static, [{}]>",
                    self.format_type_name_at(view, *elem, d)
                )
            }
            ReflectType::Tuple { elems, .. } => {
                let mut out = String::from("(");
                for (i, &(e, _)) in elems.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&self.format_type_name_at(view, e, d));
                }
                if elems.len() == 1 {
                    out.push(',');
                }
                out.push(')');
                out
            }
            ReflectType::Struct { name_str, .. }
            | ReflectType::Enum { name_str, .. }
            | ReflectType::Opaque { name_str, .. } => {
                String::from(view.get_str(*name_str).unwrap_or("_"))
            }
        }
    }
}

fn encode_type(out: &mut Vec<u8>, ty: &ReflectType) {
    match ty {
        ReflectType::Unit => out.push(tag::UNIT),
        ReflectType::Bool => out.push(tag::BOOL),
        ReflectType::Char => out.push(tag::CHAR),
        ReflectType::I8 => out.push(tag::I8),
        ReflectType::I16 => out.push(tag::I16),
        ReflectType::I32 => out.push(tag::I32),
        ReflectType::I64 => out.push(tag::I64),
        ReflectType::Isize => out.push(tag::ISIZE),
        ReflectType::U8 => out.push(tag::U8),
        ReflectType::U16 => out.push(tag::U16),
        ReflectType::U32 => out.push(tag::U32),
        ReflectType::U64 => out.push(tag::U64),
        ReflectType::Usize => out.push(tag::USIZE),
        ReflectType::F32 => out.push(tag::F32),
        ReflectType::F64 => out.push(tag::F64),
        ReflectType::Fixed => out.push(tag::FIXED),
        ReflectType::Color => out.push(tag::COLOR),
        ReflectType::ColorToken { slots } => {
            out.push(tag::COLOR_TOKEN);
            out.extend_from_slice(&slots.to_le_bytes());
        }
        ReflectType::Dimension { slots } => {
            out.push(tag::DIMENSION);
            out.extend_from_slice(&slots.to_le_bytes());
        }
        ReflectType::Transition { inner_ty, slots } => {
            out.push(tag::TRANSITION);
            out.extend_from_slice(&inner_ty.to_le_bytes());
            out.extend_from_slice(&slots.to_le_bytes());
        }
        ReflectType::Entity => out.push(tag::ENTITY),
        ReflectType::String => out.push(tag::STRING),
        ReflectType::StaticStr => out.push(tag::STATIC_STR),
        ReflectType::Option {
            inner,
            boxed,
            slots,
        } => {
            out.push(tag::OPTION);
            out.push(u8::from(*boxed));
            out.extend_from_slice(&inner.to_le_bytes());
            out.extend_from_slice(&slots.to_le_bytes());
        }
        ReflectType::Result {
            ok,
            err,
            boxed,
            slots,
        } => {
            out.push(tag::RESULT);
            out.push(u8::from(*boxed));
            out.extend_from_slice(&ok.to_le_bytes());
            out.extend_from_slice(&err.to_le_bytes());
            out.extend_from_slice(&slots.to_le_bytes());
        }
        ReflectType::Array {
            elem,
            len,
            elem_slots,
        } => {
            out.push(tag::ARRAY);
            out.extend_from_slice(&elem.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&elem_slots.to_le_bytes());
        }
        ReflectType::Vec {
            elem,
            elem_slots,
            elem_owns,
        } => {
            out.push(tag::VEC);
            out.extend_from_slice(&elem.to_le_bytes());
            out.extend_from_slice(&elem_slots.to_le_bytes());
            out.push(u8::from(*elem_owns));
        }
        ReflectType::CowSlice { elem, elem_slots } => {
            out.push(tag::COW_SLICE);
            out.extend_from_slice(&elem.to_le_bytes());
            out.extend_from_slice(&elem_slots.to_le_bytes());
        }
        ReflectType::Tuple { elems, slots } => {
            out.push(tag::TUPLE);
            out.extend_from_slice(&slots.to_le_bytes());
            out.extend_from_slice(&(elems.len() as u16).to_le_bytes());
            for &(e_ty, off) in elems {
                out.extend_from_slice(&e_ty.to_le_bytes());
                out.extend_from_slice(&off.to_le_bytes());
            }
        }
        ReflectType::Struct {
            name_str,
            slots,
            fields,
        } => {
            out.push(tag::STRUCT);
            out.extend_from_slice(&name_str.to_le_bytes());
            out.extend_from_slice(&slots.to_le_bytes());
            out.extend_from_slice(&(fields.len() as u16).to_le_bytes());
            for f in fields {
                out.extend_from_slice(&f.name_str.to_le_bytes());
                out.extend_from_slice(&f.ty.to_le_bytes());
                out.extend_from_slice(&f.slot_offset.to_le_bytes());
            }
        }
        ReflectType::Enum {
            name_str,
            boxed,
            enum_type_id,
            slots,
            variants,
        } => {
            out.push(tag::ENUM);
            out.extend_from_slice(&name_str.to_le_bytes());
            out.push(u8::from(*boxed));
            out.extend_from_slice(&enum_type_id.to_le_bytes());
            out.extend_from_slice(&slots.to_le_bytes());
            out.extend_from_slice(&(variants.len() as u16).to_le_bytes());
            for v in variants {
                out.extend_from_slice(&v.name_str.to_le_bytes());
                out.extend_from_slice(&v.disc.to_le_bytes());
                out.push(v.style as u8);
                out.extend_from_slice(&(v.fields.len() as u16).to_le_bytes());
                for f in &v.fields {
                    out.extend_from_slice(&f.name_str.to_le_bytes());
                    out.extend_from_slice(&f.ty.to_le_bytes());
                    out.extend_from_slice(&f.slot_offset.to_le_bytes());
                }
            }
        }
        ReflectType::Opaque { name_str, slots } => {
            out.push(tag::OPAQUE);
            out.extend_from_slice(&name_str.to_le_bytes());
            out.extend_from_slice(&slots.to_le_bytes());
        }
    }
}

fn decode_type(cur: &mut Cursor<'_>) -> Option<ReflectType> {
    Some(match cur.u8()? {
        tag::UNIT => ReflectType::Unit,
        tag::BOOL => ReflectType::Bool,
        tag::CHAR => ReflectType::Char,
        tag::I8 => ReflectType::I8,
        tag::I16 => ReflectType::I16,
        tag::I32 => ReflectType::I32,
        tag::I64 => ReflectType::I64,
        tag::ISIZE => ReflectType::Isize,
        tag::U8 => ReflectType::U8,
        tag::U16 => ReflectType::U16,
        tag::U32 => ReflectType::U32,
        tag::U64 => ReflectType::U64,
        tag::USIZE => ReflectType::Usize,
        tag::F32 => ReflectType::F32,
        tag::F64 => ReflectType::F64,
        tag::FIXED => ReflectType::Fixed,
        tag::COLOR => ReflectType::Color,
        tag::COLOR_TOKEN => ReflectType::ColorToken { slots: cur.u16()? },
        tag::DIMENSION => ReflectType::Dimension { slots: cur.u16()? },
        tag::TRANSITION => ReflectType::Transition {
            inner_ty: cur.u16()?,
            slots: cur.u16()?,
        },
        tag::ENTITY => ReflectType::Entity,
        tag::STRING => ReflectType::String,
        tag::STATIC_STR => ReflectType::StaticStr,
        tag::OPTION => {
            let boxed = cur.bool_u8()?;
            let inner = cur.u16()?;
            let slots = cur.u16()?;
            ReflectType::Option {
                inner,
                boxed,
                slots,
            }
        }
        tag::RESULT => {
            let boxed = cur.bool_u8()?;
            let ok = cur.u16()?;
            let err = cur.u16()?;
            let slots = cur.u16()?;
            ReflectType::Result {
                ok,
                err,
                boxed,
                slots,
            }
        }
        tag::ARRAY => {
            let elem = cur.u16()?;
            let len = cur.u32()?;
            let elem_slots = cur.u16()?;
            ReflectType::Array {
                elem,
                len,
                elem_slots,
            }
        }
        tag::VEC => {
            let elem = cur.u16()?;
            let elem_slots = cur.u16()?;
            let elem_owns = cur.bool_u8()?;
            ReflectType::Vec {
                elem,
                elem_slots,
                elem_owns,
            }
        }
        tag::COW_SLICE => {
            let elem = cur.u16()?;
            let elem_slots = cur.u16()?;
            ReflectType::CowSlice { elem, elem_slots }
        }
        tag::TUPLE => {
            let slots = cur.u16()?;
            let count = cur.u16()?;
            let mut elems = Vec::with_capacity(usize::from(count));
            for _ in 0..count {
                elems.push((cur.u16()?, cur.u16()?));
            }
            ReflectType::Tuple { elems, slots }
        }
        tag::STRUCT => {
            let name_str = cur.u16()?;
            let slots = cur.u16()?;
            let count = cur.u16()?;
            let mut fields = Vec::with_capacity(usize::from(count));
            for _ in 0..count {
                fields.push(ReflectField {
                    name_str: cur.u16()?,
                    ty: cur.u16()?,
                    slot_offset: cur.u16()?,
                });
            }
            ReflectType::Struct {
                name_str,
                slots,
                fields,
            }
        }
        tag::ENUM => {
            let name_str = cur.u16()?;
            let boxed = cur.bool_u8()?;
            let enum_type_id = cur.u16()?;
            let slots = cur.u16()?;
            let vcount = cur.u16()?;
            let mut variants = Vec::with_capacity(usize::from(vcount));
            for _ in 0..vcount {
                let vname = cur.u16()?;
                let disc = cur.u32()?;
                let style = ReflectVariantStyle::from_u8(cur.u8()?)?;
                let fcount = cur.u16()?;
                let mut fields = Vec::with_capacity(usize::from(fcount));
                for _ in 0..fcount {
                    fields.push(ReflectField {
                        name_str: cur.u16()?,
                        ty: cur.u16()?,
                        slot_offset: cur.u16()?,
                    });
                }
                variants.push(ReflectVariant {
                    name_str: vname,
                    disc,
                    style,
                    fields,
                });
            }
            ReflectType::Enum {
                name_str,
                boxed,
                enum_type_id,
                slots,
                variants,
            }
        }
        tag::OPAQUE => ReflectType::Opaque {
            name_str: cur.u16()?,
            slots: cur.u16()?,
        },
        _ => return None,
    })
}

/// Zero-heap-allocation static verifier for `SectionKind::ModelTypes`.
pub(crate) fn verify_model_types(view: &ModuleView<'_>) -> Result<(), VerifyError> {
    let bytes = view.model_types_bytes();
    if bytes.is_empty() {
        return Ok(());
    }
    let err = |index: u16| VerifyError::InvalidModelTypes { index };
    let mut cur = Cursor::new(bytes);
    let type_count = cur.u16().ok_or_else(|| err(0))?;
    let model_count = cur.u16().ok_or_else(|| err(0))?;
    if model_count != view.model_count() {
        return Err(err(0));
    }
    let string_count = view.string_count();
    let check_str = |s: u16, allow_none: bool, idx: u16| -> Result<(), VerifyError> {
        if (allow_none && s == NO_REFLECT_STR) || s < string_count {
            Ok(())
        } else {
            Err(err(idx))
        }
    };

    for idx in 0..type_count {
        let check_inlined = |child: u16| -> Result<(), VerifyError> {
            if child < idx { Ok(()) } else { Err(err(idx)) }
        };
        let check_indirect = |child: u16| -> Result<(), VerifyError> {
            if child < type_count {
                Ok(())
            } else {
                Err(err(idx))
            }
        };
        let t = cur.u8().ok_or_else(|| err(idx))?;
        match t {
            tag::UNIT
            | tag::BOOL
            | tag::CHAR
            | tag::I8
            | tag::I16
            | tag::I32
            | tag::I64
            | tag::ISIZE
            | tag::U8
            | tag::U16
            | tag::U32
            | tag::U64
            | tag::USIZE
            | tag::F32
            | tag::F64
            | tag::FIXED
            | tag::COLOR
            | tag::ENTITY
            | tag::STRING
            | tag::STATIC_STR => {}
            tag::COLOR_TOKEN | tag::DIMENSION => {
                let slots = cur.u16().ok_or_else(|| err(idx))?;
                if slots == 0 || slots > 4 {
                    return Err(err(idx));
                }
            }
            tag::TRANSITION => {
                let inner_ty = cur.u16().ok_or_else(|| err(idx))?;
                let _slots = cur.u16().ok_or_else(|| err(idx))?;
                check_inlined(inner_ty)?;
            }
            tag::OPTION => {
                let _boxed = cur.bool_u8().ok_or_else(|| err(idx))?;
                let inner = cur.u16().ok_or_else(|| err(idx))?;
                let _slots = cur.u16().ok_or_else(|| err(idx))?;
                check_inlined(inner)?;
            }
            tag::RESULT => {
                let _boxed = cur.bool_u8().ok_or_else(|| err(idx))?;
                let ok = cur.u16().ok_or_else(|| err(idx))?;
                let err_ty = cur.u16().ok_or_else(|| err(idx))?;
                let _slots = cur.u16().ok_or_else(|| err(idx))?;
                check_inlined(ok)?;
                check_inlined(err_ty)?;
            }
            tag::ARRAY => {
                let elem = cur.u16().ok_or_else(|| err(idx))?;
                let len = cur.u32().ok_or_else(|| err(idx))?;
                let elem_slots = cur.u16().ok_or_else(|| err(idx))?;
                check_inlined(elem)?;
                let total = u32::from(elem_slots)
                    .checked_mul(len)
                    .ok_or_else(|| err(idx))?;
                if u16::try_from(total).is_err() {
                    return Err(err(idx));
                }
            }
            tag::VEC => {
                let elem = cur.u16().ok_or_else(|| err(idx))?;
                let _elem_slots = cur.u16().ok_or_else(|| err(idx))?;
                let _elem_owns = cur.bool_u8().ok_or_else(|| err(idx))?;
                check_indirect(elem)?;
            }
            tag::COW_SLICE => {
                let elem = cur.u16().ok_or_else(|| err(idx))?;
                let _elem_slots = cur.u16().ok_or_else(|| err(idx))?;
                check_indirect(elem)?;
            }
            tag::TUPLE => {
                let slots = cur.u16().ok_or_else(|| err(idx))?;
                let count = cur.u16().ok_or_else(|| err(idx))?;
                for _ in 0..count {
                    let e_ty = cur.u16().ok_or_else(|| err(idx))?;
                    let off = cur.u16().ok_or_else(|| err(idx))?;
                    check_inlined(e_ty)?;
                    if off > slots {
                        return Err(err(idx));
                    }
                }
            }
            tag::STRUCT => {
                let name_str = cur.u16().ok_or_else(|| err(idx))?;
                let slots = cur.u16().ok_or_else(|| err(idx))?;
                let count = cur.u16().ok_or_else(|| err(idx))?;
                check_str(name_str, false, idx)?;
                for _ in 0..count {
                    let fname = cur.u16().ok_or_else(|| err(idx))?;
                    let fty = cur.u16().ok_or_else(|| err(idx))?;
                    let off = cur.u16().ok_or_else(|| err(idx))?;
                    check_str(fname, true, idx)?;
                    check_inlined(fty)?;
                    if off > slots {
                        return Err(err(idx));
                    }
                }
            }
            tag::ENUM => {
                let name_str = cur.u16().ok_or_else(|| err(idx))?;
                let _boxed = cur.bool_u8().ok_or_else(|| err(idx))?;
                let _enum_type_id = cur.u16().ok_or_else(|| err(idx))?;
                let slots = cur.u16().ok_or_else(|| err(idx))?;
                let vcount = cur.u16().ok_or_else(|| err(idx))?;
                check_str(name_str, false, idx)?;
                for _ in 0..vcount {
                    let vname = cur.u16().ok_or_else(|| err(idx))?;
                    let _disc = cur.u32().ok_or_else(|| err(idx))?;
                    let style = ReflectVariantStyle::from_u8(cur.u8().ok_or_else(|| err(idx))?)
                        .ok_or_else(|| err(idx))?;
                    let fcount = cur.u16().ok_or_else(|| err(idx))?;
                    check_str(vname, false, idx)?;
                    if style == ReflectVariantStyle::Unit && fcount != 0 {
                        return Err(err(idx));
                    }
                    for _ in 0..fcount {
                        let fname = cur.u16().ok_or_else(|| err(idx))?;
                        let fty = cur.u16().ok_or_else(|| err(idx))?;
                        let off = cur.u16().ok_or_else(|| err(idx))?;
                        check_str(fname, style != ReflectVariantStyle::Struct, idx)?;
                        check_inlined(fty)?;
                        if off > slots {
                            return Err(err(idx));
                        }
                    }
                }
            }
            tag::OPAQUE => {
                let name_str = cur.u16().ok_or_else(|| err(idx))?;
                let _slots = cur.u16().ok_or_else(|| err(idx))?;
                check_str(name_str, false, idx)?;
            }
            _ => return Err(err(idx)),
        }
    }

    let mut model_iter = view.iter_models();
    for midx in 0..model_count {
        let model_view = model_iter.next().flatten().ok_or_else(|| err(midx))?;
        let field_count = cur.u16().ok_or_else(|| err(midx))?;
        for _ in 0..field_count {
            let name_str = cur.u16().ok_or_else(|| err(midx))?;
            let flags = cur.u8().ok_or_else(|| err(midx))?;
            let slot_offset = cur.u16().ok_or_else(|| err(midx))?;
            let slot_count = cur.u16().ok_or_else(|| err(midx))?;
            let ty = cur.u16().ok_or_else(|| err(midx))?;
            check_str(name_str, false, midx)?;
            if (flags & !field_flags::ALL) != 0 || ty >= type_count {
                return Err(err(midx));
            }
            let end = slot_offset
                .checked_add(slot_count)
                .ok_or_else(|| err(midx))?;
            if end > model_view.field_count {
                return Err(err(midx));
            }
        }
        let child_count = cur.u16().ok_or_else(|| err(midx))?;
        if child_count != model_view.child_count {
            return Err(err(midx));
        }
        for cidx in 0..child_count {
            let field_name_str = cur.u16().ok_or_else(|| err(midx))?;
            let key_ty = cur.u16().ok_or_else(|| err(midx))?;
            check_str(field_name_str, true, midx)?;
            let entry = model_view.get_child(cidx).ok_or_else(|| err(midx))?;
            let (kind, _) = ModelSchema::child_kind(entry);
            match kind {
                ModelChildKind::Model | ModelChildKind::List => {
                    if key_ty != NO_REFLECT_TYPE {
                        return Err(err(midx));
                    }
                }
                ModelChildKind::Map | ModelChildKind::Set => {
                    if key_ty >= type_count {
                        return Err(err(midx));
                    }
                }
            }
        }
    }

    if !cur.is_eof() {
        return Err(err(model_count));
    }
    Ok(())
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    const fn is_eof(&self) -> bool {
        self.pos == self.bytes.len()
    }

    fn u8(&mut self) -> Option<u8> {
        let b = *self.bytes.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn bool_u8(&mut self) -> Option<bool> {
        match self.u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn u16(&mut self) -> Option<u16> {
        let end = self.pos.checked_add(2)?;
        let s = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(u16::from_le_bytes([s[0], s[1]]))
    }

    fn u32(&mut self) -> Option<u32> {
        let end = self.pos.checked_add(4)?;
        let s = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
}
