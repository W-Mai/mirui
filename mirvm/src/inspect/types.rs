//! Public `#![no_std] + alloc` tree snapshot and path-addressed mutation types
//! shared across Web Playground, `mirui-live`, and `mircc preview`.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use crate::model::ModelSlotId;
use crate::reflect::ReflectVariantStyle;

/// Exact integer bit-width and signedness of a reflected integer scalar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntWidth {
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
}

impl IntWidth {
    pub const fn type_name(self) -> &'static str {
        match self {
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::Isize => "isize",
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::Usize => "usize",
        }
    }

    pub const fn signed_bounds(self) -> Option<(i64, i64)> {
        match self {
            Self::I8 => Some((i8::MIN as i64, i8::MAX as i64)),
            Self::I16 => Some((i16::MIN as i64, i16::MAX as i64)),
            Self::I32 | Self::Isize => Some((i32::MIN as i64, i32::MAX as i64)),
            Self::I64 => Some((i64::MIN, i64::MAX)),
            _ => None,
        }
    }

    pub const fn unsigned_bounds(self) -> Option<(u64, u64)> {
        match self {
            Self::U8 => Some((0, u8::MAX as u64)),
            Self::U16 => Some((0, u16::MAX as u64)),
            Self::U32 | Self::Usize => Some((0, u32::MAX as u64)),
            Self::U64 => Some((0, u64::MAX)),
            _ => None,
        }
    }
}

/// Exact floating-point width of a reflected float scalar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatWidth {
    F32,
    F64,
}

impl FloatWidth {
    pub const fn type_name(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::F64 => "f64",
        }
    }
}

/// Variant tag of [`mirui::types::Dimension`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DimensionKind {
    Px,
    Percent,
    Auto,
    Content,
    Em,
}

impl DimensionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Px => "Px",
            Self::Percent => "Percent",
            Self::Auto => "Auto",
            Self::Content => "Content",
            Self::Em => "Em",
        }
    }
}

/// Built-in [`mirui::ui::theme::ColorToken`] variant names in declaration order (`0..14`),
/// queried directly from `mirui`'s `#[mirui::native]` API description (zero duplicate tables).
pub fn builtin_color_token_decl_names() -> impl Iterator<Item = (u32, &'static str)> {
    use mirui::api::NativeApi;
    use mirui_schema::api::TypeKind;
    let variants = mirui::api::Mirui::description()
        .types
        .iter()
        .find(|t| t.name == "ColorToken")
        .and_then(|t| match t.kind {
            TypeKind::Enum { variants } => Some(variants),
            _ => None,
        })
        .unwrap_or(&[]);
    variants
        .iter()
        .enumerate()
        .filter(|(_, v)| v.fields.is_empty())
        .map(|(i, v)| (i as u32, v.name))
}

/// Summary of one available variant on an [`InspectedValue::Enum`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectedEnumVariant {
    pub disc: u32,
    pub name: String,
    pub has_payload: bool,
}

/// Named or positional child value inside a `Struct`, `Tuple`, or `Enum` variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectedNamedValue {
    pub name: String,
    pub type_name: String,
    pub editable: bool,
    pub value: InspectedValue,
}

/// Decoded, type-rich recursive snapshot of a live VM model value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InspectedValue {
    Unit,
    Bool(bool),
    Char(char),
    Signed {
        width: IntWidth,
        value: i64,
    },
    Unsigned {
        width: IntWidth,
        value: u64,
    },
    Float {
        width: FloatWidth,
        /// IEEE-754 `f64::to_bits()` representation of the float value.
        bits: u64,
        formatted: String,
    },
    Fixed {
        raw_bits: i32,
        formatted: String,
    },
    Color {
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    },
    ColorToken {
        disc: u32,
        name: String,
        custom_key: Option<u64>,
    },
    Dimension {
        kind: DimensionKind,
        raw_bits: i32,
        formatted: String,
    },
    Entity {
        raw: u64,
        formatted: String,
    },
    /// Mutable `alloc::string::String`.
    String(String),
    /// Immutable `&'static str`.
    StaticStr(String),
    /// Live adopted `mirui::ui::widgets::TextDocument` handle.
    TextDocument {
        text: String,
        len: usize,
        capacity: Option<usize>,
    },
    Option {
        is_some: bool,
        inner_type: String,
        value: Option<Box<InspectedValue>>,
    },
    Result {
        is_ok: bool,
        ok_type: String,
        err_type: String,
        value: Box<InspectedValue>,
    },
    Enum {
        type_name: String,
        disc: u32,
        variant_name: String,
        style: ReflectVariantStyle,
        variants: Vec<InspectedEnumVariant>,
        fields: Vec<InspectedNamedValue>,
    },
    Struct {
        type_name: String,
        fields: Vec<InspectedNamedValue>,
    },
    Tuple {
        elements: Vec<InspectedNamedValue>,
    },
    Array {
        elem_type: String,
        elements: Vec<InspectedValue>,
    },
    Vec {
        elem_type: String,
        elements: Vec<InspectedValue>,
    },
    CowSlice {
        elem_type: String,
        is_owned: bool,
        elements: Vec<InspectedValue>,
    },
    Opaque {
        type_name: String,
        summary: String,
    },
}

/// One logical declared field on a [`ModelNodeSnapshot`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectedField {
    /// Logical field index (used in [`FieldPathSeg::Field`]).
    pub index: u16,
    pub slot_offset: u16,
    pub slot_count: u16,
    pub name: String,
    pub type_name: String,
    pub observed: bool,
    pub persisted: bool,
    pub editable: bool,
    pub value: InspectedValue,
}

/// One entry inside an [`InspectedChild::Map`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectedMapEntry {
    pub raw_key: Vec<u8>,
    pub key_label: String,
    pub key: InspectedValue,
    pub node: ModelNodeSnapshot,
}

/// One key inside an [`InspectedChild::Set`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectedSetEntry {
    pub raw_key: Vec<u8>,
    pub key_label: String,
    pub key: InspectedValue,
}

/// Owned child model or reactive model collection attached to a [`ModelNodeSnapshot`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InspectedChild {
    Model {
        child_idx: u16,
        field_name: String,
        node: Box<ModelNodeSnapshot>,
    },
    List {
        child_idx: u16,
        field_name: String,
        item_type: String,
        items: Vec<ModelNodeSnapshot>,
    },
    Map {
        child_idx: u16,
        field_name: String,
        key_type: String,
        item_type: String,
        entries: Vec<InspectedMapEntry>,
    },
    Set {
        child_idx: u16,
        field_name: String,
        key_type: String,
        entries: Vec<InspectedSetEntry>,
    },
}

/// Tree snapshot of one live `#[mirui::model]` instance (root singleton, owned child, or collection item).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelNodeSnapshot {
    pub slot: ModelSlotId,
    pub generation: u32,
    pub model_idx: u16,
    pub name: String,
    pub exported: bool,
    pub fields: Vec<InspectedField>,
    pub children: Vec<InspectedChild>,
}

/// Path segment addressing a nested value inside a [`ModelNodeSnapshot`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldPathSeg {
    /// Logical field index on the target model slot.
    Field(u16),
    /// Physical `DynamicModelSlot` slot offset on the target model slot (for flat wire protocols).
    SlotOffset(u16),
    /// Field index inside a [`ReflectType::Struct`] (or `Transition` inner ADT).
    StructField(u16),
    /// Element index inside a [`ReflectType::Tuple`].
    TupleIndex(u16),
    /// Element index inside a fixed-size `[T; N]` array.
    ArrayIndex(u32),
    /// Element index inside a `Vec<T>` or `Cow<'static, [T]>`.
    VecIndex(u32),
    /// Unwrap `Some(v)` payload of an `Option<T>`.
    OptionPayload,
    /// Unwrap active `Ok(v)` or `Err(e)` payload of a `Result<T, E>`.
    ResultPayload,
    /// Field index inside the currently active `Enum` variant.
    VariantField(u16),
}

/// Address of a model slot (and optional nested value path) for [`crate::VmRuntime::edit_model`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelEditTarget {
    pub slot: ModelSlotId,
    /// Optional expected slot generation (guards against stale collection item edits).
    pub generation: Option<u32>,
    pub path: Vec<FieldPathSeg>,
}

impl ModelEditTarget {
    pub fn slot_only(slot: ModelSlotId, generation: Option<u32>) -> Self {
        Self {
            slot,
            generation,
            path: Vec::new(),
        }
    }

    pub fn field(slot: ModelSlotId, generation: Option<u32>, field_idx: u16) -> Self {
        Self {
            slot,
            generation,
            path: alloc::vec![FieldPathSeg::Field(field_idx)],
        }
    }

    pub fn slot_offset(slot: ModelSlotId, generation: Option<u32>, slot_offset: u16) -> Self {
        Self {
            slot,
            generation,
            path: alloc::vec![FieldPathSeg::SlotOffset(slot_offset)],
        }
    }
}

/// Typed scalar value supplied to [`ModelEditOp::SetScalar`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScalarInput {
    Bool(bool),
    Char(char),
    Signed(i64),
    Unsigned(u64),
    Float(f64),
    FixedBits(i32),
    FixedFloat(f64),
    Color { r: u8, g: u8, b: u8, a: u8 },
    ColorToken(u32),
    Dimension { kind: DimensionKind, raw_bits: i32 },
}

/// Mutation command executed by [`crate::VmRuntime::edit_model`].
#[derive(Clone, Debug, PartialEq)]
pub enum ModelEditOp {
    SetScalar(ScalarInput),
    /// Update a mutable `String` field/element in place or set text on a `TextDocument`.
    SetString(String),
    /// Toggle `Option<T>` between `None` (`false`) and `Some(default)` (`true`).
    SetOptionSome(bool),
    /// Toggle `Result<T, E>` between `Ok(default)` (`true`) and `Err(default)` (`false`).
    SetResultOk(bool),
    /// Switch an `Enum` to variant `disc`, dropping any previous owned handles and filling defaults.
    SetEnumVariant {
        disc: u32,
    },
    /// Push a deterministic default element onto `Vec<T>` (or promote `Cow<'static, [T]>`).
    VecPushDefault,
    /// Remove element `index` from `Vec<T>` (or `Cow<'static, [T]>`), dropping owned handles.
    VecRemove {
        index: u32,
    },
    /// Clear all elements from `Vec<T>` (or `Cow<'static, [T]>`), dropping owned handles.
    VecClear,
    /// Append/insert a default entry into `ModelList` (`key = None`), `ModelMap`, or `ModelSet`.
    /// When `key` is `None` for `ModelMap` / `ModelSet`, an unused deterministic key is chosen.
    CollectionPushDefault {
        child_idx: u16,
        key: Option<String>,
    },
    /// Remove item at `index` from `ModelList<M>`, releasing its item slot tree and owned handles.
    CollectionRemoveIndex {
        child_idx: u16,
        index: u32,
    },
    /// Remove entry matching `raw_key` from `ModelMap<K, M>` or `ModelSet<K>`.
    CollectionRemoveKey {
        child_idx: u16,
        raw_key: Vec<u8>,
    },
    /// Clear all entries from `ModelList<M>`, `ModelMap<K, M>`, or `ModelSet<K>`.
    CollectionClear {
        child_idx: u16,
    },
}

/// Parse `#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA` into `(r, g, b, a)` with zero allocation.
pub fn parse_hex_color(raw: &str) -> Option<(u8, u8, u8, u8)> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    let hex_byte = |pair: &str| u8::from_str_radix(pair, 16).ok();
    let hex_nib = |ch: &str| u8::from_str_radix(ch, 16).ok().map(|v| v * 17);
    match hex.len() {
        3 => Some((
            hex_nib(&hex[0..1])?,
            hex_nib(&hex[1..2])?,
            hex_nib(&hex[2..3])?,
            255,
        )),
        4 => Some((
            hex_nib(&hex[0..1])?,
            hex_nib(&hex[1..2])?,
            hex_nib(&hex[2..3])?,
            hex_nib(&hex[3..4])?,
        )),
        6 => Some((
            hex_byte(&hex[0..2])?,
            hex_byte(&hex[2..4])?,
            hex_byte(&hex[4..6])?,
            255,
        )),
        8 => Some((
            hex_byte(&hex[0..2])?,
            hex_byte(&hex[2..4])?,
            hex_byte(&hex[4..6])?,
            hex_byte(&hex[6..8])?,
        )),
        _ => None,
    }
}
