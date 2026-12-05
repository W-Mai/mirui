//! Strict 8-byte `Copy` VM value representation, stack `TempArena`, and reusable `ScratchBuf`.

use alloc::vec::Vec;
use core::fmt::{self, Write};

use mirui::types::{Color, Dimension, Fixed, Fixed64, Transform, Transform3D};
use mirui::ui::layout::Padding;
use mirui::ui::theme::{ColorToken, ColorTokenKey, ThemedColor};
use mirui_schema::color::ColorTokenId;

use crate::error::VmError;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValTag {
    Unit = 0,
    Bool = 1,
    I32 = 2,
    U32 = 3,
    Fixed = 4,
    Color = 5,
    BuiltinColorToken = 6,
    CustomColorToken = 7,
    Dimension = 8,
    Enum = 9,
    ConstStr = 10,
    ScratchStr = 11,
    ConstBlob = 12,
    TempArena = 13,
    Handle = 14,
    EventRef = 15,
    Entity = 16,
    None = 17,
    EnumPayload = 18,
    Transition = 19,
    /// IEEE-754 binary32 bits.
    F32 = 20,
    /// One 32-bit half of a two-slot `i64` / `u64` / `f64` (low half first).
    Word = 21,
    /// Reference: `aux` = [`RefRegion`], `flags` = region key, `data` = slot offset.
    Ref = 22,
    /// Function pointer: `data` = function index in the owning module.
    FnRef = 23,
    /// Module heap vector (D1): `flags` = generation, `data` = object index.
    Vec = 24,
}

impl ValTag {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Unit),
            1 => Some(Self::Bool),
            2 => Some(Self::I32),
            3 => Some(Self::U32),
            4 => Some(Self::Fixed),
            5 => Some(Self::Color),
            6 => Some(Self::BuiltinColorToken),
            7 => Some(Self::CustomColorToken),
            8 => Some(Self::Dimension),
            9 => Some(Self::Enum),
            10 => Some(Self::ConstStr),
            11 => Some(Self::ScratchStr),
            12 => Some(Self::ConstBlob),
            13 => Some(Self::TempArena),
            14 => Some(Self::Handle),
            15 => Some(Self::EventRef),
            16 => Some(Self::Entity),
            17 => Some(Self::None),
            18 => Some(Self::EnumPayload),
            19 => Some(Self::Transition),
            20 => Some(Self::F32),
            21 => Some(Self::Word),
            22 => Some(Self::Ref),
            23 => Some(Self::FnRef),
            24 => Some(Self::Vec),
            _ => None,
        }
    }
}

/// Storage a [`ValTag::Ref`] points into.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RefRegion {
    /// Absolute slot index in the runtime value stack (a local of the current
    /// or of a calling frame).
    Stack = 0,
    /// Slot offset in the module's constant data section (read-only).
    Const = 1,
    /// Field index of a model slot; `flags` holds the module-local model index.
    Model = 2,
    /// Element slots of a module heap vector; `flags` holds the object index.
    Heap = 3,
}

impl RefRegion {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Stack),
            1 => Some(Self::Const),
            2 => Some(Self::Model),
            3 => Some(Self::Heap),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DimKind {
    Auto = 0,
    Content = 1,
    Px = 2,
    Percent = 3,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TempKind {
    Transform = 0,
    Padding = 1,
    Origin = 2,
    Transform3D = 3,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HandleKind {
    ModelSlot = 0,
    HostModel = 1,
    HostResource = 2,
    Opaque = 3,
    Signal = 4,
    StringSlot = 5,
    Motion = 6,
    InstallStyleSheet = 7,
    TextDocument = 8,
}

/// Strictly 8-byte, `Copy`, heap-free VM stack/field value.
///
/// A 64-slot VM execution stack (`[Val; 64]`) occupies exactly 512 bytes on
/// the native Rust stack with zero heap allocations.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Val {
    pub tag: u8,
    pub aux: u8,
    pub flags: u16,
    pub data: u32,
}

const _: () = assert!(core::mem::size_of::<Val>() == 8);

impl Val {
    /// The slot as 64 raw bits, as native code holding an erased value
    /// keeps it.
    pub const fn to_bits(self) -> u64 {
        (self.tag as u64)
            | ((self.aux as u64) << 8)
            | ((self.flags as u64) << 16)
            | ((self.data as u64) << 32)
    }

    /// The slot [`Self::to_bits`] gave.
    pub const fn from_bits(bits: u64) -> Self {
        Self {
            tag: bits as u8,
            aux: (bits >> 8) as u8,
            flags: (bits >> 16) as u16,
            data: (bits >> 32) as u32,
        }
    }
}

impl Default for Val {
    fn default() -> Self {
        Self::UNIT
    }
}

/// Conversion into an 8-byte VM scalar [`Val`] for passing native Rust arguments
/// directly to [`crate::mount`] without manual `Val::*` constructors.
pub trait IntoVal {
    fn into_val(self) -> Val;
}

impl IntoVal for Val {
    #[inline]
    fn into_val(self) -> Val {
        self
    }
}

impl IntoVal for () {
    #[inline]
    fn into_val(self) -> Val {
        Val::UNIT
    }
}

impl IntoVal for bool {
    #[inline]
    fn into_val(self) -> Val {
        Val::bool(self)
    }
}

impl IntoVal for i8 {
    #[inline]
    fn into_val(self) -> Val {
        Val::i32(i32::from(self))
    }
}

impl IntoVal for i16 {
    #[inline]
    fn into_val(self) -> Val {
        Val::i32(i32::from(self))
    }
}

impl IntoVal for i32 {
    #[inline]
    fn into_val(self) -> Val {
        Val::i32(self)
    }
}

impl IntoVal for u8 {
    #[inline]
    fn into_val(self) -> Val {
        Val::u32(u32::from(self))
    }
}

impl IntoVal for u16 {
    #[inline]
    fn into_val(self) -> Val {
        Val::u32(u32::from(self))
    }
}

impl IntoVal for u32 {
    #[inline]
    fn into_val(self) -> Val {
        Val::u32(self)
    }
}

impl IntoVal for Fixed {
    #[inline]
    fn into_val(self) -> Val {
        Val::fixed(self)
    }
}

impl IntoVal for Color {
    #[inline]
    fn into_val(self) -> Val {
        Val::color(self)
    }
}

impl IntoVal for ColorTokenId {
    #[inline]
    fn into_val(self) -> Val {
        Val::builtin_color_token(self)
    }
}

impl IntoVal for ColorToken {
    /// Converts a built-in [`ColorToken`] losslessly into a [`Val`].
    ///
    /// Note: `ColorToken::Custom` carries a 64-bit key that does not fit inside
    /// an 8-byte `Val`; it falls back to mirui's missing-token magenta literal.
    #[inline]
    fn into_val(self) -> Val {
        ColorTokenId::try_from(self).map_or_else(
            |_| Val::color(Color::rgb(255, 0, 255)),
            Val::builtin_color_token,
        )
    }
}

impl IntoVal for Dimension {
    #[inline]
    fn into_val(self) -> Val {
        Val::from_dimension(self)
    }
}

impl<T: IntoVal> IntoVal for Option<T> {
    #[inline]
    fn into_val(self) -> Val {
        match self {
            Some(v) => v.into_val(),
            None => Val::NONE,
        }
    }
}

impl From<()> for Val {
    fn from(_: ()) -> Self {
        Self::UNIT
    }
}

impl From<bool> for Val {
    fn from(v: bool) -> Self {
        Self::bool(v)
    }
}

impl From<i8> for Val {
    fn from(v: i8) -> Self {
        Self::i32(i32::from(v))
    }
}

impl From<i16> for Val {
    fn from(v: i16) -> Self {
        Self::i32(i32::from(v))
    }
}

impl From<i32> for Val {
    fn from(v: i32) -> Self {
        Self::i32(v)
    }
}

impl From<u8> for Val {
    fn from(v: u8) -> Self {
        Self::u32(u32::from(v))
    }
}

impl From<u16> for Val {
    fn from(v: u16) -> Self {
        Self::u32(u32::from(v))
    }
}

impl From<u32> for Val {
    fn from(v: u32) -> Self {
        Self::u32(v)
    }
}

impl From<Fixed> for Val {
    fn from(v: Fixed) -> Self {
        Self::fixed(v)
    }
}

impl From<Color> for Val {
    fn from(v: Color) -> Self {
        Self::color(v)
    }
}

impl From<ColorTokenId> for Val {
    fn from(v: ColorTokenId) -> Self {
        Self::builtin_color_token(v)
    }
}

impl From<ColorToken> for Val {
    fn from(v: ColorToken) -> Self {
        v.into_val()
    }
}

impl From<Dimension> for Val {
    fn from(v: Dimension) -> Self {
        Self::from_dimension(v)
    }
}

impl<T: IntoVal> From<Option<T>> for Val {
    fn from(v: Option<T>) -> Self {
        v.into_val()
    }
}

impl Val {
    pub const UNIT: Self = Self {
        tag: ValTag::Unit as u8,
        aux: 0,
        flags: 0,
        data: 0,
    };

    pub const NONE: Self = Self {
        tag: ValTag::None as u8,
        aux: 0,
        flags: 0,
        data: 0,
    };

    pub const fn is_none(self) -> bool {
        self.tag == ValTag::None as u8
    }

    pub const fn is_some(self) -> bool {
        self.tag != ValTag::None as u8
    }

    pub const fn signal(slot_id: u32) -> Self {
        Self {
            tag: ValTag::Handle as u8,
            aux: HandleKind::Signal as u8,
            flags: 0,
            data: slot_id,
        }
    }

    pub fn as_signal_slot(self) -> Result<u32, VmError> {
        if self.tag == ValTag::Handle as u8 && self.aux == HandleKind::Signal as u8 {
            Ok(self.data)
        } else {
            Err(VmError::TypeMismatch)
        }
    }

    pub const fn f32(value: f32) -> Self {
        Self {
            tag: ValTag::F32 as u8,
            aux: 0,
            flags: 0,
            data: value.to_bits(),
        }
    }

    /// One half of a two-slot 64-bit value.
    pub const fn word(bits: u32) -> Self {
        Self {
            tag: ValTag::Word as u8,
            aux: 0,
            flags: 0,
            data: bits,
        }
    }

    pub const fn reference(region: RefRegion, key: u16, offset: u32) -> Self {
        Self {
            tag: ValTag::Ref as u8,
            aux: region as u8,
            flags: key,
            data: offset,
        }
    }

    /// Decode a reference into `(region, key, offset)`.
    pub const fn as_reference(self) -> Option<(RefRegion, u16, u32)> {
        if self.tag != ValTag::Ref as u8 {
            return None;
        }
        match RefRegion::from_u8(self.aux) {
            Some(region) => Some((region, self.flags, self.data)),
            None => None,
        }
    }

    pub const fn fn_ref(fn_idx: u16) -> Self {
        Self {
            tag: ValTag::FnRef as u8,
            aux: 0,
            flags: 0,
            data: fn_idx as u32,
        }
    }

    /// Handle of a module heap vector.
    pub const fn vec_handle(index: u16, generation: u16) -> Self {
        Self {
            tag: ValTag::Vec as u8,
            aux: 0,
            flags: generation,
            data: index as u32,
        }
    }

    /// Decode a heap vector handle into `(index, generation)`.
    pub const fn as_vec_handle(self) -> Option<(u16, u16)> {
        if self.tag == ValTag::Vec as u8 && self.data <= u16::MAX as u32 {
            Some((self.data as u16, self.flags))
        } else {
            None
        }
    }

    pub const fn as_f32(self) -> Result<f32, VmError> {
        if self.tag == ValTag::F32 as u8 {
            Ok(f32::from_bits(self.data))
        } else {
            Err(VmError::TypeMismatch)
        }
    }

    pub const fn bool(value: bool) -> Self {
        Self {
            tag: ValTag::Bool as u8,
            aux: 0,
            flags: 0,
            data: value as u32,
        }
    }

    pub const fn i32(value: i32) -> Self {
        Self {
            tag: ValTag::I32 as u8,
            aux: 0,
            flags: 0,
            data: value as u32,
        }
    }

    pub const fn u32(value: u32) -> Self {
        Self {
            tag: ValTag::U32 as u8,
            aux: 0,
            flags: 0,
            data: value,
        }
    }

    pub const fn fixed(value: Fixed) -> Self {
        Self {
            tag: ValTag::Fixed as u8,
            aux: 0,
            flags: 0,
            data: value.to_bits() as u32,
        }
    }

    pub const fn color(color: Color) -> Self {
        Self {
            tag: ValTag::Color as u8,
            aux: 0,
            flags: 0,
            data: u32::from_le_bytes([color.r, color.g, color.b, color.a]),
        }
    }

    pub const fn builtin_color_token(token: ColorTokenId) -> Self {
        Self {
            tag: ValTag::BuiltinColorToken as u8,
            aux: token as u8,
            flags: 0,
            data: 0,
        }
    }

    /// Reference a custom colour token by string pool index (hashed via `ColorTokenKey`).
    pub const fn custom_color_token(str_idx: u16) -> Self {
        Self {
            tag: ValTag::CustomColorToken as u8,
            aux: 0,
            flags: str_idx,
            data: 0,
        }
    }

    pub const fn dimension_auto() -> Self {
        Self {
            tag: ValTag::Dimension as u8,
            aux: DimKind::Auto as u8,
            flags: 0,
            data: 0,
        }
    }

    pub const fn dimension_content() -> Self {
        Self {
            tag: ValTag::Dimension as u8,
            aux: DimKind::Content as u8,
            flags: 0,
            data: 0,
        }
    }

    pub const fn dimension_px(px: i32) -> Self {
        Self {
            tag: ValTag::Dimension as u8,
            aux: DimKind::Px as u8,
            flags: 0,
            data: Fixed::from_int(px).to_bits() as u32,
        }
    }

    pub const fn dimension_px_fixed(px: Fixed) -> Self {
        Self {
            tag: ValTag::Dimension as u8,
            aux: DimKind::Px as u8,
            flags: 0,
            data: px.to_bits() as u32,
        }
    }

    pub const fn dimension_percent(pct: Fixed) -> Self {
        Self {
            tag: ValTag::Dimension as u8,
            aux: DimKind::Percent as u8,
            flags: 0,
            data: pct.to_bits() as u32,
        }
    }

    pub const fn from_dimension(dim: Dimension) -> Self {
        match dim {
            Dimension::Auto => Self::dimension_auto(),
            Dimension::Content => Self::dimension_content(),
            Dimension::Px(px) => Self::dimension_px_fixed(px),
            Dimension::Percent(pct) => Self::dimension_percent(pct),
        }
    }

    pub const fn enum_val(type_id: u16, discriminant: u32) -> Self {
        Self {
            tag: ValTag::Enum as u8,
            aux: 0,
            flags: type_id,
            data: discriminant,
        }
    }

    /// High bit of `Val.tag` reserved for `Result::Err(payload)` wrapping (zero alloc, 8 bytes).
    pub const VAL_ERR_BIT: u8 = 0x80;

    /// Wrap any `Val` as `Result::Err(val)` without heap allocation.
    pub const fn wrap_err(val: Self) -> Self {
        Self {
            tag: val.tag | Self::VAL_ERR_BIT,
            aux: val.aux,
            flags: val.flags,
            data: val.data,
        }
    }

    pub const fn is_err(self) -> bool {
        (self.tag & Self::VAL_ERR_BIT) != 0
    }

    pub const fn is_ok(self) -> bool {
        (self.tag & Self::VAL_ERR_BIT) == 0
    }

    /// Unwrap `Result::Err(payload)` back into its original `Val`.
    pub const fn unwrap_err(self) -> Self {
        Self {
            tag: self.tag & !Self::VAL_ERR_BIT,
            aux: self.aux,
            flags: self.flags,
            data: self.data,
        }
    }

    /// Pack a single-scalar-payload enum variant into 8 bytes (zero alloc).
    ///
    /// Supports `Unit`, `Bool`, `I32`, `U32`, `Fixed`, `ConstStr`, `Enum`, and `StringSlot` payloads.
    pub fn enum_payload(discriminant: u16, payload: Self) -> Result<Self, VmError> {
        let (kind_byte, data) = match payload.tag_enum() {
            Some(ValTag::Unit) => (ValTag::Unit as u8, 0),
            Some(ValTag::Bool | ValTag::I32 | ValTag::U32 | ValTag::Fixed | ValTag::Enum) => {
                (payload.tag, payload.data)
            }
            Some(ValTag::ConstStr) => (ValTag::ConstStr as u8, u32::from(payload.flags)),
            Some(ValTag::Handle) if payload.aux == HandleKind::StringSlot as u8 => {
                (ValTag::Handle as u8, payload.data)
            }
            _ => return Err(VmError::TypeMismatch),
        };
        Ok(Self {
            tag: ValTag::EnumPayload as u8,
            aux: kind_byte,
            flags: discriminant,
            data,
        })
    }

    /// Extract the variant discriminant from either a unit `Enum` or a payload `EnumPayload`.
    pub fn enum_discriminant(self) -> Result<u32, VmError> {
        match self.tag_enum() {
            Some(ValTag::Enum) => Ok(self.data),
            Some(ValTag::EnumPayload) => Ok(u32::from(self.flags)),
            _ => Err(VmError::TypeMismatch),
        }
    }

    /// Unwrap the packed scalar payload of a `ValTag::EnumPayload`.
    pub fn enum_unwrap_payload(self) -> Result<Self, VmError> {
        if self.tag != ValTag::EnumPayload as u8 {
            return Err(VmError::TypeMismatch);
        }
        match ValTag::from_u8(self.aux) {
            Some(ValTag::Unit) => Ok(Self::UNIT),
            Some(ValTag::Bool) => Ok(Self::bool(self.data != 0)),
            Some(ValTag::I32) => Ok(Self::i32(self.data as i32)),
            Some(ValTag::U32) => Ok(Self::u32(self.data)),
            Some(ValTag::Fixed) => Ok(Self::fixed(Fixed::from_bits(self.data as i32))),
            Some(ValTag::ConstStr) => Ok(Self::const_str(self.data as u16)),
            Some(ValTag::Enum) => Ok(Self::enum_val(0, self.data)),
            Some(ValTag::Handle) => Ok(Self::string_slot(self.data)),
            _ => Err(VmError::TypeMismatch),
        }
    }

    /// A module `TextDocument`, indexed into the runtime's document storage.
    pub(crate) const fn text_document(index: u32) -> Self {
        Self::handle(HandleKind::TextDocument, index)
    }

    pub(crate) fn as_text_document(self) -> Result<u32, VmError> {
        if self.tag == ValTag::Handle as u8 && self.aux == HandleKind::TextDocument as u8 {
            Ok(self.data)
        } else {
            Err(VmError::TypeMismatch)
        }
    }

    pub const fn string_slot(slot_id: u32) -> Self {
        Self::handle(HandleKind::StringSlot, slot_id)
    }

    pub fn as_string_slot(self) -> Result<u32, VmError> {
        if self.tag == ValTag::Handle as u8 && self.aux == HandleKind::StringSlot as u8 {
            Ok(self.data)
        } else {
            Err(VmError::TypeMismatch)
        }
    }

    pub const fn const_str(str_idx: u16) -> Self {
        Self {
            tag: ValTag::ConstStr as u8,
            aux: 0,
            flags: str_idx,
            data: 0,
        }
    }

    pub const fn scratch_str(offset: u16, len: u16) -> Self {
        Self {
            tag: ValTag::ScratchStr as u8,
            aux: 0,
            flags: len,
            data: offset as u32,
        }
    }

    pub const fn const_blob(blob_idx: u16) -> Self {
        Self {
            tag: ValTag::ConstBlob as u8,
            aux: 0,
            flags: blob_idx,
            data: 0,
        }
    }

    /// Read a 2D affine transform from a constant or temporary value.
    pub fn as_transform(
        self,
        view: crate::format::ModuleView<'_>,
        arena: &TempArena,
    ) -> Result<Transform, VmError> {
        if self.tag_enum() == Some(ValTag::ConstBlob) {
            let matrix = self.as_transform_3d(view, arena)?;
            if matrix.m20 != Fixed64::ZERO
                || matrix.m21 != Fixed64::ZERO
                || matrix.m22 != Fixed64::ONE
            {
                return Err(VmError::TypeMismatch);
            }
            Ok(Transform {
                m00: matrix.m00.to_fixed(),
                m01: matrix.m01.to_fixed(),
                m10: matrix.m10.to_fixed(),
                m11: matrix.m11.to_fixed(),
                tx: matrix.m02.to_fixed(),
                ty: matrix.m12.to_fixed(),
            })
        } else {
            arena.get_transform(self).ok_or(VmError::TypeMismatch)
        }
    }

    /// Borrow a constant or scratch string for the current VM evaluation.
    pub fn as_transient_str<'a>(
        self,
        view: crate::format::ModuleView<'a>,
        scratch: &'a ScratchBuf,
    ) -> Result<&'a str, VmError> {
        match self.tag_enum() {
            Some(ValTag::ConstStr) => view.get_str(self.flags),
            Some(ValTag::ScratchStr) => scratch.slice(self.data as u16, self.flags),
            _ => None,
        }
        .ok_or(VmError::TypeMismatch)
    }

    /// Read a homography from a module constant or the current evaluation arena.
    pub fn as_transform_3d(
        self,
        view: crate::format::ModuleView<'_>,
        arena: &TempArena,
    ) -> Result<Transform3D, VmError> {
        match self.tag_enum() {
            Some(ValTag::ConstBlob) => {
                let bytes = view
                    .get_const_blob(self.flags)
                    .ok_or(VmError::TypeMismatch)?;
                let raw = |index: usize| {
                    Fixed64::from_bits(i64::from_le_bytes(
                        bytes[index * 8..(index + 1) * 8].try_into().unwrap(),
                    ))
                };
                Ok(Transform3D {
                    m00: raw(0),
                    m01: raw(1),
                    m02: raw(2),
                    m10: raw(3),
                    m11: raw(4),
                    m12: raw(5),
                    m20: raw(6),
                    m21: raw(7),
                    m22: raw(8),
                })
            }
            Some(ValTag::TempArena)
                if self.flags == TempKind::Transform3D as u16 && self.aux < arena.len =>
            {
                match arena.get(self.aux) {
                    Some(TempValue::Transform3D(value)) => Ok(*value),
                    _ => Err(VmError::TypeMismatch),
                }
            }
            _ => Err(VmError::TypeMismatch),
        }
    }

    pub fn encode_transform_3d(value: Transform3D) -> [u8; 72] {
        let mut bytes = [0; 72];
        for (raw, chunk) in [
            value.m00, value.m01, value.m02, value.m10, value.m11, value.m12, value.m20, value.m21,
            value.m22,
        ]
        .into_iter()
        .zip(bytes.chunks_exact_mut(8))
        {
            chunk.copy_from_slice(&raw.to_bits().to_le_bytes());
        }
        bytes
    }

    pub const fn temp_arena(slot: u8, kind: TempKind) -> Self {
        Self {
            tag: ValTag::TempArena as u8,
            aux: slot,
            flags: kind as u16,
            data: 0,
        }
    }

    pub(crate) fn motion_slot(self) -> Option<u32> {
        (self.tag == ValTag::Handle as u8 && self.aux == HandleKind::Motion as u8)
            .then_some(self.data)
    }

    pub const fn handle(kind: HandleKind, id: u32) -> Self {
        Self {
            tag: ValTag::Handle as u8,
            aux: kind as u8,
            flags: 0,
            data: id,
        }
    }

    pub const fn entity(entity_id: u32, generation: u16) -> Self {
        Self {
            tag: ValTag::Entity as u8,
            aux: 0,
            flags: generation,
            data: entity_id,
        }
    }

    /// Pack a [`mirui::ecs::Entity`] into an 8-byte `Val` preserving 24 bits of generation
    /// (up to 16,777,215 recycles of a single entity slot).
    pub const fn from_entity(entity: mirui::ecs::Entity) -> Self {
        Self {
            tag: ValTag::Entity as u8,
            aux: ((entity.generation >> 16) & 0xff) as u8,
            flags: (entity.generation & 0xffff) as u16,
            data: entity.id,
        }
    }

    /// Decode a `ValTag::Entity` back into a [`mirui::ecs::Entity`].
    pub const fn as_entity(self) -> Option<mirui::ecs::Entity> {
        if self.tag == ValTag::Entity as u8 {
            Some(mirui::ecs::Entity {
                id: self.data,
                generation: ((self.aux as u32) << 16) | (self.flags as u32),
            })
        } else {
            None
        }
    }

    pub const fn tag_enum(self) -> Option<ValTag> {
        ValTag::from_u8(self.tag)
    }

    pub const fn as_bool(self) -> Result<bool, VmError> {
        if self.tag == ValTag::Bool as u8 {
            Ok(self.data != 0)
        } else {
            Err(VmError::TypeMismatch)
        }
    }

    pub const fn as_i32(self) -> Result<i32, VmError> {
        if self.tag == ValTag::I32 as u8 {
            Ok(self.data as i32)
        } else {
            Err(VmError::TypeMismatch)
        }
    }

    pub const fn as_u32(self) -> Result<u32, VmError> {
        if self.tag == ValTag::U32 as u8
            || (self.tag == ValTag::I32 as u8 && (self.data as i32) >= 0)
        {
            Ok(self.data)
        } else {
            Err(VmError::TypeMismatch)
        }
    }

    pub const fn as_fixed(self) -> Result<Fixed, VmError> {
        if self.tag == ValTag::Fixed as u8 {
            Ok(Fixed::from_bits(self.data as i32))
        } else if self.tag == ValTag::I32 as u8 {
            Ok(Fixed::from_int(self.data as i32))
        } else {
            Err(VmError::TypeMismatch)
        }
    }

    pub const fn as_color(self) -> Result<Color, VmError> {
        if self.tag == ValTag::Color as u8 {
            let [r, g, b, a] = self.data.to_le_bytes();
            Ok(Color::rgba(r, g, b, a))
        } else {
            Err(VmError::TypeMismatch)
        }
    }

    pub fn as_themed_color_with<'a>(
        self,
        resolve_str: impl FnOnce(u16) -> Option<&'a str>,
    ) -> Result<ThemedColor, VmError> {
        match self.tag_enum() {
            Some(ValTag::Color) => Ok(ThemedColor::Raw(self.as_color()?)),
            Some(ValTag::BuiltinColorToken) => {
                Ok(ThemedColor::Token(builtin_color_token(self.aux)?))
            }
            Some(ValTag::CustomColorToken) => {
                let name = resolve_str(self.flags).ok_or(VmError::TypeMismatch)?;
                Ok(ThemedColor::Token(ColorToken::from_key(
                    ColorTokenKey::from_str(name),
                )))
            }
            _ => Err(VmError::TypeMismatch),
        }
    }

    pub const fn as_dimension(self) -> Result<Dimension, VmError> {
        if self.tag == ValTag::Dimension as u8 {
            match self.aux {
                0 => Ok(Dimension::Auto),
                1 => Ok(Dimension::Content),
                2 => Ok(Dimension::Px(Fixed::from_bits(self.data as i32))),
                3 => Ok(Dimension::Percent(Fixed::from_bits(self.data as i32))),
                _ => Err(VmError::TypeMismatch),
            }
        } else if self.tag == ValTag::I32 as u8 {
            Ok(Dimension::px(self.data as i32))
        } else if self.tag == ValTag::Fixed as u8 {
            Ok(Dimension::Px(Fixed::from_bits(self.data as i32)))
        } else {
            Err(VmError::TypeMismatch)
        }
    }

    pub const fn to_le_bytes(self) -> [u8; 8] {
        let flags = self.flags.to_le_bytes();
        let data = self.data.to_le_bytes();
        [
            self.tag, self.aux, flags[0], flags[1], data[0], data[1], data[2], data[3],
        ]
    }

    pub const fn from_le_bytes(bytes: [u8; 8]) -> Self {
        Self {
            tag: bytes[0],
            aux: bytes[1],
            flags: u16::from_le_bytes([bytes[2], bytes[3]]),
            data: u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        }
    }
}

pub(crate) fn builtin_color_token(raw: u8) -> Result<ColorToken, VmError> {
    ColorTokenId::from_u16(raw.into())
        .map(ColorToken::from)
        .ok_or(VmError::TypeMismatch)
}

/// Decodes a wire code into the native enum mirroring the schema table `W`.
pub(crate) fn decode_wire<W, T: From<W>>(
    raw: u32,
    from_u8: fn(u8) -> Option<W>,
) -> Result<T, VmError> {
    u8::try_from(raw)
        .ok()
        .and_then(from_u8)
        .map(T::from)
        .ok_or(VmError::TypeMismatch)
}

#[derive(Clone, Copy, Debug)]
pub enum TempValue {
    Empty,
    Transform(Transform),
    Padding(Padding),
    Origin(mirui::ui::widgets::TransformOrigin),
    Transform3D(Transform3D),
}

/// Constructors shared by the compiler constant evaluator and the VM.
#[repr(u8)]
#[derive(Clone, Copy)]
pub enum Transform3DConstructor {
    Translate,
    Scale,
    RotateZ,
    RotateX,
    RotateY,
    Perspective,
    RotateXPerspective,
    RotateYPerspective,
    PerspectiveXY,
}

impl Transform3DConstructor {
    pub fn from_u8(value: u8) -> Option<Self> {
        use Transform3DConstructor::*;
        [
            Translate,
            Scale,
            RotateZ,
            RotateX,
            RotateY,
            Perspective,
            RotateXPerspective,
            RotateYPerspective,
            PerspectiveXY,
        ]
        .get(usize::from(value))
        .copied()
    }

    pub const fn arity(self) -> u8 {
        use Transform3DConstructor::*;
        match self {
            RotateZ | RotateX | RotateY | Perspective => 1,
            _ => 2,
        }
    }

    pub fn apply(self, a: Fixed, b: Fixed) -> Transform3D {
        use Transform3DConstructor::*;
        match self {
            Translate => Transform3D::translate(a, b),
            Scale => Transform3D::scale(a, b),
            RotateZ => Transform3D::rotate_deg(a),
            RotateX => Transform3D::rotate_x_deg(a),
            RotateY => Transform3D::rotate_y_deg(a),
            Perspective => Transform3D::perspective(a),
            RotateXPerspective => Transform3D::rotate_x_perspective(a, b),
            RotateYPerspective => Transform3D::rotate_y_perspective(a, b),
            PerspectiveXY => Transform3D::perspective_xy(a, b),
        }
    }
}

/// Fixed 8-slot stack arena for dynamic compound values (`Transform`, `Padding`)
/// constructed during a single VM frame without heap allocation.
#[derive(Clone, Copy, Debug)]
pub struct TempArena {
    slots: [TempValue; 8],
    len: u8,
}

impl Default for TempArena {
    fn default() -> Self {
        Self::new()
    }
}

impl TempArena {
    pub const fn new() -> Self {
        Self {
            slots: [TempValue::Empty; 8],
            len: 0,
        }
    }

    pub fn reset(&mut self) {
        self.len = 0;
    }

    pub(crate) fn len(&self) -> u8 {
        self.len
    }

    pub(crate) fn truncate(&mut self, len: u8) {
        self.len = len;
    }

    pub fn get_transform(&self, val: Val) -> Option<Transform> {
        if val.tag != ValTag::TempArena as u8
            || val.flags != TempKind::Transform as u16
            || val.aux >= self.len
        {
            return None;
        }
        match self.slots.get(usize::from(val.aux))? {
            TempValue::Transform(t) => Some(*t),
            _ => None,
        }
    }

    pub fn alloc_transform(&mut self, value: Transform) -> Result<Val, VmError> {
        let slot = self.len;
        if usize::from(slot) >= self.slots.len() {
            return Err(VmError::TempArenaExhausted);
        }
        self.slots[usize::from(slot)] = TempValue::Transform(value);
        self.len += 1;
        Ok(Val::temp_arena(slot, TempKind::Transform))
    }

    pub fn alloc_transform_3d(&mut self, value: Transform3D) -> Result<Val, VmError> {
        let slot = self.len;
        *self
            .slots
            .get_mut(usize::from(slot))
            .ok_or(VmError::TempArenaExhausted)? = TempValue::Transform3D(value);
        self.len += 1;
        Ok(Val::temp_arena(slot, TempKind::Transform3D))
    }

    pub fn alloc_origin(
        &mut self,
        origin: mirui::ui::widgets::TransformOrigin,
    ) -> Result<Val, VmError> {
        let slot = self.len;
        *self
            .slots
            .get_mut(usize::from(slot))
            .ok_or(VmError::TempArenaExhausted)? = TempValue::Origin(origin);
        self.len += 1;
        Ok(Val::temp_arena(slot, TempKind::Origin))
    }

    pub fn alloc_padding(&mut self, value: Padding) -> Result<Val, VmError> {
        let slot = self.len;
        if usize::from(slot) >= self.slots.len() {
            return Err(VmError::TempArenaExhausted);
        }
        self.slots[usize::from(slot)] = TempValue::Padding(value);
        self.len += 1;
        Ok(Val::temp_arena(slot, TempKind::Padding))
    }

    pub fn get(&self, slot: u8) -> Option<&TempValue> {
        self.slots.get(usize::from(slot))
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }
}

/// Reused byte buffer owned by [`crate::VmRuntime`] for zero-allocation string formatting.
pub struct ScratchBuf {
    bytes: Vec<u8>,
}

impl ScratchBuf {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(capacity),
        }
    }

    pub fn clear(&mut self) {
        self.bytes.clear();
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub(crate) fn truncate(&mut self, len: usize) {
        self.bytes.truncate(len);
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn slice(&self, offset: u16, len: u16) -> Option<&str> {
        let start = usize::from(offset);
        let end = start.checked_add(usize::from(len))?;
        let slice = self.bytes.get(start..end)?;
        core::str::from_utf8(slice).ok()
    }

    pub fn push_str_bounded(&mut self, s: &str) -> Result<(), VmError> {
        let cap = self.bytes.capacity();
        if self.bytes.len().saturating_add(s.len()) > cap {
            return Err(VmError::ScratchBufferOverflow);
        }
        self.bytes.extend_from_slice(s.as_bytes());
        Ok(())
    }

    /// Copy an existing slice inside this `ScratchBuf` to its tail without allocating.
    pub fn copy_internal_slice(&mut self, offset: u16, len: u16) -> Result<(), VmError> {
        let start = usize::from(offset);
        let end = start.saturating_add(usize::from(len));
        if end > self.bytes.len() {
            return Err(VmError::TypeMismatch);
        }
        if self.bytes.len().saturating_add(usize::from(len)) > self.bytes.capacity() {
            return Err(VmError::ScratchBufferOverflow);
        }
        self.bytes.extend_from_within(start..end);
        Ok(())
    }

    /// Format one integer with optional zero-padding width (e.g. `{:04}` -> `width = 4`),
    /// never exceeding pre-allocated capacity (0 heap allocations).
    pub fn write_i32_padded(&mut self, value: i32, zero_pad_width: u8) -> Result<(), VmError> {
        let flags = if zero_pad_width > 0 { 1 << 3 } else { 0 };
        self.write_i32_formatted(value, zero_pad_width, flags)
    }

    pub fn write_i32_formatted(&mut self, value: i32, width: u8, flags: u8) -> Result<(), VmError> {
        let mut writer = BoundedBufWriter {
            buf: &mut self.bytes,
            overflowed: false,
        };
        let zero_pad = (flags & (1 << 3)) != 0;
        let sign_plus = (flags & (1 << 4)) != 0;
        let kind = (flags >> 5) & 0x03;
        let w = usize::from(width);
        let res = match (kind, zero_pad, sign_plus, w > 0) {
            (1, true, _, true) => write!(writer, "{value:0w$x}"),
            (1, false, _, true) => write!(writer, "{value:w$x}"),
            (1, _, _, false) => write!(writer, "{value:x}"),
            (2, true, _, true) => write!(writer, "{value:0w$X}"),
            (2, false, _, true) => write!(writer, "{value:w$X}"),
            (2, _, _, false) => write!(writer, "{value:X}"),
            (3, true, _, true) => write!(writer, "{value:0w$b}"),
            (3, false, _, true) => write!(writer, "{value:w$b}"),
            (3, _, _, false) => write!(writer, "{value:b}"),
            (_, true, true, true) => write!(writer, "{value:+0w$}"),
            (_, true, false, true) => write!(writer, "{value:0w$}"),
            (_, false, true, true) => write!(writer, "{value:+w$}"),
            (_, false, false, true) => write!(writer, "{value:w$}"),
            (_, _, true, false) => write!(writer, "{value:+}"),
            (_, _, false, false) => write!(writer, "{value}"),
        };
        if res.is_err() || writer.overflowed {
            return Err(VmError::ScratchBufferOverflow);
        }
        Ok(())
    }

    pub fn write_u32_padded(&mut self, value: u32, zero_pad_width: u8) -> Result<(), VmError> {
        let flags = if zero_pad_width > 0 { 1 << 3 } else { 0 };
        self.write_u32_formatted(value, zero_pad_width, flags)
    }

    pub fn write_u32_formatted(&mut self, value: u32, width: u8, flags: u8) -> Result<(), VmError> {
        let mut writer = BoundedBufWriter {
            buf: &mut self.bytes,
            overflowed: false,
        };
        let zero_pad = (flags & (1 << 3)) != 0;
        let sign_plus = (flags & (1 << 4)) != 0;
        let kind = (flags >> 5) & 0x03;
        let w = usize::from(width);
        let res = match (kind, zero_pad, sign_plus, w > 0) {
            (1, true, _, true) => write!(writer, "{value:0w$x}"),
            (1, false, _, true) => write!(writer, "{value:w$x}"),
            (1, _, _, false) => write!(writer, "{value:x}"),
            (2, true, _, true) => write!(writer, "{value:0w$X}"),
            (2, false, _, true) => write!(writer, "{value:w$X}"),
            (2, _, _, false) => write!(writer, "{value:X}"),
            (3, true, _, true) => write!(writer, "{value:0w$b}"),
            (3, false, _, true) => write!(writer, "{value:w$b}"),
            (3, _, _, false) => write!(writer, "{value:b}"),
            (_, true, true, true) => write!(writer, "{value:+0w$}"),
            (_, true, false, true) => write!(writer, "{value:0w$}"),
            (_, false, true, true) => write!(writer, "{value:+w$}"),
            (_, false, false, true) => write!(writer, "{value:w$}"),
            (_, _, true, false) => write!(writer, "{value:+}"),
            (_, _, false, false) => write!(writer, "{value}"),
        };
        if res.is_err() || writer.overflowed {
            return Err(VmError::ScratchBufferOverflow);
        }
        Ok(())
    }

    pub fn write_fixed(&mut self, value: Fixed) -> Result<(), VmError> {
        self.write_fixed_formatted(value, 0, 0)
    }

    /// Format a Q16.16 `Fixed` with optional precision (`.0`..=`.6`), sign (`+`), and width
    /// using pure integer arithmetic (zero float, zero heap allocations).
    pub fn write_fixed_formatted(
        &mut self,
        value: Fixed,
        width: u8,
        flags: u8,
    ) -> Result<(), VmError> {
        let prec_raw = flags & 0x07;
        let sign_plus = (flags & (1 << 4)) != 0;
        let zero_pad = (flags & (1 << 3)) != 0;
        let mut writer = BoundedBufWriter {
            buf: &mut self.bytes,
            overflowed: false,
        };
        if prec_raw == 0 && !sign_plus && width == 0 {
            let res = write!(writer, "{value}");
            if res.is_err() || writer.overflowed {
                return Err(VmError::ScratchBufferOverflow);
            }
            return Ok(());
        }
        let prec = if prec_raw == 0 { 2 } else { prec_raw - 1 };
        let frac_bits = Fixed::ONE.to_bits().trailing_zeros();
        let half = 1u64 << (frac_bits - 1);
        let bits = value.to_bits();
        let neg = bits < 0;
        let abs = i64::from(bits).unsigned_abs();
        let scale = 10u64.pow(u32::from(prec));
        let scaled = (abs.saturating_mul(scale).saturating_add(half)) >> frac_bits;
        let int_part = scaled / scale;
        let frac_part = scaled % scale;
        let sign_str = if neg {
            "-"
        } else if sign_plus {
            "+"
        } else {
            ""
        };
        let frac_digits = usize::from(prec);
        let res = if width > 0 {
            let int_digits = if int_part == 0 {
                1
            } else {
                let mut n = int_part;
                let mut d = 0usize;
                while n > 0 {
                    n /= 10;
                    d += 1;
                }
                d
            };
            let total_len =
                sign_str.len() + int_digits + if frac_digits > 0 { 1 + frac_digits } else { 0 };
            let pad = usize::from(width).saturating_sub(total_len);
            let mut ok = Ok(());
            if zero_pad {
                ok = ok.and_then(|_| writer.write_str(sign_str));
                for _ in 0..pad {
                    ok = ok.and_then(|_| writer.write_str("0"));
                }
            } else {
                for _ in 0..pad {
                    ok = ok.and_then(|_| writer.write_str(" "));
                }
                ok = ok.and_then(|_| writer.write_str(sign_str));
            }
            ok.and_then(|_| {
                if frac_digits > 0 {
                    write!(writer, "{int_part}.{frac_part:0frac_digits$}")
                } else {
                    write!(writer, "{int_part}")
                }
            })
        } else if frac_digits > 0 {
            write!(writer, "{sign_str}{int_part}.{frac_part:0frac_digits$}")
        } else {
            write!(writer, "{sign_str}{int_part}")
        };
        if res.is_err() || writer.overflowed {
            return Err(VmError::ScratchBufferOverflow);
        }
        Ok(())
    }
}

struct BoundedBufWriter<'a> {
    buf: &'a mut Vec<u8>,
    overflowed: bool,
}

impl Write for BoundedBufWriter<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if self.buf.len().saturating_add(s.len()) > self.buf.capacity() {
            self.overflowed = true;
            return Err(fmt::Error);
        }
        self.buf.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

impl Val {
    pub const fn transition(spec: mirui_schema::anim::AnimTransitionSpec) -> Self {
        Self {
            tag: ValTag::Transition as u8,
            aux: spec.kind_or_ease,
            flags: spec.duration_ms,
            data: spec.param_raw as u32,
        }
    }

    pub fn transition_spec(self) -> Option<mirui_schema::anim::AnimTransitionSpec> {
        (self.tag_enum() == Some(ValTag::Transition)).then_some(
            mirui_schema::anim::AnimTransitionSpec {
                kind_or_ease: self.aux,
                pad: 0,
                duration_ms: self.flags,
                param_raw: self.data as i32,
            },
        )
    }

    pub fn as_transition(self) -> Result<mirui::anim::Transition, VmError> {
        self.transition_spec()
            .and_then(|spec| spec.try_into().ok())
            .ok_or(VmError::TypeMismatch)
    }
}

impl TryFrom<mirui::anim::Transition> for Val {
    type Error = VmError;

    fn try_from(transition: mirui::anim::Transition) -> Result<Self, Self::Error> {
        Ok(Self::transition(
            transition.try_into().map_err(|_| VmError::TypeMismatch)?,
        ))
    }
}
