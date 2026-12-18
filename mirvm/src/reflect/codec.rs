//! Binary wire encoder and decoder for `SectionKind::ModelTypes`.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::format::ModuleView;

use super::{
    MAX_REFLECT_DEPTH, ModelChildReflect, ModelLogicalField, ModelReflectEntry, ModelTypesSchema,
    ReflectField, ReflectType, ReflectVariant, ReflectVariantStyle,
};

pub(super) mod tag {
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

pub(super) struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    pub(super) const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    pub(super) const fn is_eof(&self) -> bool {
        self.pos == self.bytes.len()
    }

    pub(super) fn u8(&mut self) -> Option<u8> {
        let b = *self.bytes.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    pub(super) fn bool_u8(&mut self) -> Option<bool> {
        match self.u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    pub(super) fn u16(&mut self) -> Option<u16> {
        let end = self.pos.checked_add(2)?;
        let s = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(u16::from_le_bytes([s[0], s[1]]))
    }

    pub(super) fn u32(&mut self) -> Option<u32> {
        let end = self.pos.checked_add(4)?;
        let s = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
}
