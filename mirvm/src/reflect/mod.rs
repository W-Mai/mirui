//! Compact, strippable reflection metadata (`SectionKind::ModelTypes`) for
//! `#[mirui::model]` inspection and path-addressed live editing.
//!
//! All identifier strings reuse `SectionKind::Strings` indices (`u16`), keeping
//! the section compact and strippable via `--strip-reflection` with zero impact
//! on VM execution or hot-reload migration.

mod codec;
mod verify;

use alloc::vec::Vec;

pub(crate) use verify::verify_model_types;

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
