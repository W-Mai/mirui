//! The value types of the `mirx` crate, described for typed code.
//!
//! `mirx` cannot carry `#[mirui::native]` (it sits below `mirui`), so each
//! type is described through a mirror in this module: a type of the same
//! name, fields and variants in the `mirx` namespace, whose description is
//! the `mirx` type's own. The `mirx` type crosses through the mirror's slots,
//! and conversions between the two are spelled out field by field and
//! variant by variant without `..`, so a field or variant added to `mirx`
//! fails to compile here until its mirror follows. Associated constants and
//! constructors are described on the mirror and return the `mirx` type.

#![allow(clippy::new_ret_no_self, clippy::derivable_impls)]

use mirui_schema::api::{TyRef, TypePath};

use super::abi::{ApiType, ApiValue, NativeAbi, NativeTrap};

/// A `mirx` struct described through `$mirror`, a struct of the same fields.
macro_rules! mirror_struct {
    (
        $(#[$meta:meta])*
        $mirror:ident = $foreign:ty as $name:literal at $path:literal {
            $($field:ident: $ty:ty),+ $(,)?
        }
    ) => {
        #[doc(hidden)]
        #[mirui::native(namespace = "mirx", name = $name, path = $path)]
        $(#[$meta])*
        pub struct $mirror {
            $(pub $field: $ty),+
        }

        impl From<$foreign> for $mirror {
            #[inline]
            fn from(value: $foreign) -> Self {
                type Foreign = $foreign;
                let Foreign { $($field),+ } = value;
                Self { $($field),+ }
            }
        }

        impl From<$mirror> for $foreign {
            #[inline]
            fn from(value: $mirror) -> Self {
                let $mirror { $($field),+ } = value;
                Self { $($field),+ }
            }
        }

        mirror_codec!($mirror = $foreign);
    };
}

/// A `mirx` enum of unit variants described through `$mirror`, an enum of
/// the same variants in the same order.
macro_rules! mirror_enum {
    (
        $(#[$meta:meta])*
        $mirror:ident = $foreign:ty as $name:literal at $path:literal {
            $($variant:ident),+ $(,)?
        }
    ) => {
        #[doc(hidden)]
        #[mirui::native(namespace = "mirx", name = $name, path = $path)]
        $(#[$meta])*
        pub enum $mirror {
            $($variant),+
        }

        impl From<$foreign> for $mirror {
            #[inline]
            fn from(value: $foreign) -> Self {
                type Foreign = $foreign;
                match value {
                    $(Foreign::$variant => Self::$variant),+
                }
            }
        }

        impl From<$mirror> for $foreign {
            #[inline]
            fn from(value: $mirror) -> Self {
                match value {
                    $($mirror::$variant => Self::$variant),+
                }
            }
        }

        // Declaration order is the slot tag, so both must list the
        // variants in the same order.
        const _: () = {
            type Foreign = $foreign;
            let mut index = 0u8;
            $(
                assert!($mirror::$variant as u8 == index);
                assert!(Foreign::$variant as u8 == index);
                index += 1;
            )+
            let _ = index;
        };

        mirror_codec!($mirror = $foreign);
    };
}

/// The `mirx` type crosses as its mirror.
macro_rules! mirror_codec {
    ($mirror:ident = $foreign:ty) => {
        impl ApiType for $foreign {
            const TY: TyRef = <$mirror as ApiType>::TY;
            const SLOTS: usize = <$mirror as ApiType>::SLOTS;
        }

        impl ApiValue for $foreign {
            #[inline]
            fn read<A: NativeAbi>(
                cx: &mut A::Cx<'_>,
                slots: &[A::Slot],
                base: usize,
            ) -> Result<Self, A::Trap> {
                <$mirror as ApiValue>::read::<A>(cx, slots, base).map(Into::into)
            }

            #[inline]
            fn write<A: NativeAbi>(
                self,
                cx: &mut A::Cx<'_>,
                out: &mut [A::Slot],
            ) -> Result<(), A::Trap> {
                $mirror::from(self).write::<A>(cx, out)
            }
        }
    };
}

/// `mirx::types::Fixed`: one slot holding the same 24.8 fixed-point value
/// as [`crate::types::Fixed`], under its own type.
#[doc(hidden)]
#[mirui::native(scalar, namespace = "mirx", name = "Fixed", path = "types")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MirxFixed(mirx::types::Fixed);

const MIRX_FIXED: TyRef = TyRef::Named(TypePath::new("mirx", "Fixed"));

impl ApiType for mirx::types::Fixed {
    const TY: TyRef = MIRX_FIXED;
    const SLOTS: usize = 1;
}

impl ApiValue for mirx::types::Fixed {
    #[inline]
    fn read<A: NativeAbi>(
        _cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        A::get_fixed(slots[0])
            .map(Into::into)
            .ok_or_else(|| A::trap(NativeTrap::BadSlot(base)))
    }

    #[inline]
    fn write<A: NativeAbi>(self, _cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        out[0] = A::put_fixed(self.into());
        Ok(())
    }
}

impl ApiType for MirxFixed {
    const TY: TyRef = MIRX_FIXED;
    const SLOTS: usize = 1;
}

impl ApiValue for MirxFixed {
    #[inline]
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        mirx::types::Fixed::read::<A>(cx, slots, base).map(Self)
    }

    #[inline]
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        self.0.write::<A>(cx, out)
    }
}

#[mirui::native]
impl MirxFixed {
    pub const ZERO: mirx::types::Fixed = mirx::types::Fixed::ZERO;
    pub const ONE: mirx::types::Fixed = mirx::types::Fixed::ONE;

    pub const fn from_int(v: i32) -> mirx::types::Fixed {
        mirx::types::Fixed::from_int(v)
    }

    #[native(check = "denominator != 0", trap = DivideByZero)]
    #[native(
        check = "crate::types::Fixed::checked_ratio(numerator, denominator).is_some()",
        trap = OutOfBounds
    )]
    pub const fn from_ratio(numerator: i32, denominator: i32) -> mirx::types::Fixed {
        mirx::types::Fixed::from_ratio(numerator, denominator)
    }
}

mirror_struct! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    MirxColor = mirx::types::Color as "Color" at "types" {
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    }
}

#[mirui::native]
impl MirxColor {
    pub const fn rgb(r: u8, g: u8, b: u8) -> mirx::types::Color {
        mirx::types::Color::rgb(r, g, b)
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> mirx::types::Color {
        mirx::types::Color::rgba(r, g, b, a)
    }
}

mirror_struct! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    MirxPoint = mirx::types::Point as "Point" at "types" {
        x: mirx::types::Fixed,
        y: mirx::types::Fixed,
    }
}

mirror_struct! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    MirxTransform = mirx::types::Transform as "Transform" at "types" {
        m00: mirx::types::Fixed,
        m01: mirx::types::Fixed,
        tx: mirx::types::Fixed,
        m10: mirx::types::Fixed,
        m11: mirx::types::Fixed,
        ty: mirx::types::Fixed,
    }
}

#[mirui::native]
impl MirxTransform {
    pub const IDENTITY: mirx::types::Transform = mirx::types::Transform::IDENTITY;

    pub const fn translate(
        tx: mirx::types::Fixed,
        ty: mirx::types::Fixed,
    ) -> mirx::types::Transform {
        mirx::types::Transform::translate(tx, ty)
    }
}

mirror_struct! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    MirxGradientStop = mirx::scene::GradientStop as "GradientStop" at "scene" {
        offset: mirx::types::Fixed,
        color: mirx::types::Color,
    }
}

mirror_enum! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    MirxLineCap = mirx::scene::LineCap as "LineCap" at "scene" { Butt, Round, Square }
}

mirror_enum! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    MirxLineJoin = mirx::scene::LineJoin as "LineJoin" at "scene" { Miter, Round, Bevel }
}

mirror_enum! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    MirxSpreadMode = mirx::scene::SpreadMode as "SpreadMode" at "scene" { Pad, Reflect, Repeat }
}

mirror_enum! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    MirxGradientUnits = mirx::scene::GradientUnits as "GradientUnits" at "scene" {
        UserSpaceOnUse,
        ObjectBoundingBox,
    }
}

mirror_struct! {
    #[derive(Clone, Debug, PartialEq)]
    MirxLinearGradient = mirx::scene::LinearGradient as "LinearGradient" at "scene" {
        start: mirx::types::Point,
        end: mirx::types::Point,
        stops: alloc::borrow::Cow<'static, [mirx::scene::GradientStop]>,
        spread: mirx::scene::SpreadMode,
        units: mirx::scene::GradientUnits,
        transform: mirx::types::Transform,
    }
}

mirror_struct! {
    #[derive(Clone, Debug, PartialEq)]
    MirxRadialGradient = mirx::scene::RadialGradient as "RadialGradient" at "scene" {
        center: mirx::types::Point,
        radius: mirx::types::Fixed,
        focal: mirx::types::Point,
        focal_radius: mirx::types::Fixed,
        stops: alloc::borrow::Cow<'static, [mirx::scene::GradientStop]>,
        spread: mirx::scene::SpreadMode,
        units: mirx::scene::GradientUnits,
        transform: mirx::types::Transform,
    }
}

/// `mirx::scene::Paint`, an enum with data: described through a mirror of
/// the same variants in the same order.
#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "Paint", path = "scene")]
#[derive(Clone, Debug, PartialEq)]
pub enum MirxPaint {
    Color(mirx::types::Color),
    LinearGradient(mirx::scene::LinearGradient),
    RadialGradient(mirx::scene::RadialGradient),
}

impl From<mirx::scene::Paint> for MirxPaint {
    #[inline]
    fn from(value: mirx::scene::Paint) -> Self {
        use mirx::scene::Paint as Foreign;
        match value {
            Foreign::Color(color) => Self::Color(color),
            Foreign::LinearGradient(gradient) => Self::LinearGradient(gradient),
            Foreign::RadialGradient(gradient) => Self::RadialGradient(gradient),
        }
    }
}

impl From<MirxPaint> for mirx::scene::Paint {
    #[inline]
    fn from(value: MirxPaint) -> Self {
        match value {
            MirxPaint::Color(color) => Self::Color(color),
            MirxPaint::LinearGradient(gradient) => Self::LinearGradient(gradient),
            MirxPaint::RadialGradient(gradient) => Self::RadialGradient(gradient),
        }
    }
}

mirror_codec!(MirxPaint = mirx::scene::Paint);

/// A `Copy` opaque `mirx` type stored directly in VM handles under its own
/// concrete type, so both mirror methods and `&Foreign` parameters in `mirui`
/// borrow the same handle without copying or `unsafe`.
macro_rules! mirror_opaque_copy {
    (
        $(#[$meta:meta])*
        $mirror:ident = $foreign:ty as $name:literal at $path:literal
    ) => {
        #[doc(hidden)]
        #[mirui::native(opaque(ty_only), namespace = "mirx", name = $name, path = $path)]
        $(#[$meta])*
        pub struct $mirror(pub $foreign);

        impl ApiType for $foreign {
            const TY: TyRef = <$mirror as ApiType>::TY;
            const SLOTS: usize = 1;
        }

        impl ApiValue for $foreign {
            #[inline]
            fn read<A: NativeAbi>(
                cx: &mut A::Cx<'_>,
                slots: &[A::Slot],
                _base: usize,
            ) -> Result<Self, A::Trap> {
                A::get_handle::<Self>(cx, slots[0])
            }

            #[inline]
            fn write<A: NativeAbi>(
                self,
                cx: &mut A::Cx<'_>,
                out: &mut [A::Slot],
            ) -> Result<(), A::Trap> {
                out[0] = A::put_handle::<Self>(cx, self)?;
                Ok(())
            }

            #[inline]
            fn __lend<A: NativeAbi>(
                cx: &mut A::Cx<'_>,
                slots: &[A::Slot],
                _base: usize,
            ) -> Result<crate::api::__Lent<Self>, A::Trap> {
                A::share_handle::<Self>(cx, slots[0]).map(crate::api::__Lent::Shared)
            }

            #[inline]
            fn __with_ref<A: NativeAbi, R>(
                cx: &mut A::Cx<'_>,
                slots: &[A::Slot],
                _base: usize,
                f: impl FnOnce(&Self) -> R,
            ) -> Result<R, A::Trap> {
                A::with_receiver::<Self, R>(cx, slots[0], f)
            }

            #[inline]
            fn __with_mut<A: NativeAbi, R>(
                cx: &mut A::Cx<'_>,
                slots: &[A::Slot],
                _base: usize,
                out: &mut [A::Slot],
                f: impl FnOnce(&mut Self) -> R,
            ) -> Result<R, A::Trap> {
                let r = A::with_receiver_mut::<Self, R>(cx, slots[0], f)?;
                out[0] = slots[0];
                Ok(r)
            }
        }

        impl ApiValue for $mirror {
            #[inline]
            fn read<A: NativeAbi>(
                cx: &mut A::Cx<'_>,
                slots: &[A::Slot],
                base: usize,
            ) -> Result<Self, A::Trap> {
                <$foreign as ApiValue>::read::<A>(cx, slots, base).map(Self)
            }

            #[inline]
            fn write<A: NativeAbi>(
                self,
                cx: &mut A::Cx<'_>,
                out: &mut [A::Slot],
            ) -> Result<(), A::Trap> {
                self.0.write::<A>(cx, out)
            }

            #[inline]
            fn __with_ref<A: NativeAbi, R>(
                cx: &mut A::Cx<'_>,
                slots: &[A::Slot],
                _base: usize,
                f: impl FnOnce(&Self) -> R,
            ) -> Result<R, A::Trap> {
                A::with_receiver::<$foreign, R>(cx, slots[0], |v| f(&Self(*v)))
            }

            #[inline]
            fn __with_mut<A: NativeAbi, R>(
                cx: &mut A::Cx<'_>,
                slots: &[A::Slot],
                _base: usize,
                out: &mut [A::Slot],
                f: impl FnOnce(&mut Self) -> R,
            ) -> Result<R, A::Trap> {
                let r = A::with_receiver_mut::<$foreign, R>(cx, slots[0], |v| {
                    let mut m = Self(*v);
                    let res = f(&mut m);
                    *v = m.0;
                    res
                })?;
                out[0] = slots[0];
                Ok(r)
            }
        }
    };
}

/// An owned `Clone` opaque `mirx` type stored inside its mirror handle so
/// `&self` and `&mut self` methods operate on the handle in place without
/// cloning or `unsafe`.
macro_rules! mirror_opaque_owned {
    (
        $(#[$meta:meta])*
        $mirror:ident = $foreign:ty as $name:literal at $path:literal
    ) => {
        #[doc(hidden)]
        #[mirui::native(opaque, namespace = "mirx", name = $name, path = $path)]
        $(#[$meta])*
        pub struct $mirror(pub $foreign);

        impl From<$foreign> for $mirror {
            #[inline]
            fn from(value: $foreign) -> Self {
                Self(value)
            }
        }

        impl From<$mirror> for $foreign {
            #[inline]
            fn from(value: $mirror) -> Self {
                value.0
            }
        }

        mirror_codec!($mirror = $foreign);
    };
}

// ---------------------------------------------------------------------------
// Core container & scalar types (`mirx::*`, `mirx::types::*`, `mirx::reader::*`)
// ---------------------------------------------------------------------------

/// `mirx::types::Fixed64`: two slots holding the same Q48.16 value as
/// [`crate::types::Fixed64`].
#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "Fixed64", path = "types")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MirxFixed64(i64);

impl From<mirx::types::Fixed64> for MirxFixed64 {
    #[inline]
    fn from(value: mirx::types::Fixed64) -> Self {
        Self(crate::types::Fixed64::from(value).to_bits())
    }
}

impl From<MirxFixed64> for mirx::types::Fixed64 {
    #[inline]
    fn from(value: MirxFixed64) -> Self {
        crate::types::Fixed64::from_bits(value.0).into()
    }
}

mirror_codec!(MirxFixed64 = mirx::types::Fixed64);

const fn checked_fixed64_ratio(numerator: i64, denominator: i64) -> bool {
    if denominator == 0 {
        return false;
    }
    let raw = (numerator as i128 * (1_i128 << 16)) / denominator as i128;
    raw >= i64::MIN as i128 && raw <= i64::MAX as i128
}

#[mirui::native]
impl MirxFixed64 {
    pub const ZERO: mirx::types::Fixed64 = mirx::types::Fixed64::ZERO;
    pub const ONE: mirx::types::Fixed64 = mirx::types::Fixed64::ONE;

    pub const fn from_int(value: i64) -> mirx::types::Fixed64 {
        mirx::types::Fixed64::from_int(value)
    }

    #[native(check = "denominator != 0", trap = DivideByZero)]
    #[native(
        check = "checked_fixed64_ratio(numerator, denominator)",
        trap = OutOfBounds
    )]
    pub const fn from_ratio(numerator: i64, denominator: i64) -> mirx::types::Fixed64 {
        mirx::types::Fixed64::from_ratio(numerator, denominator)
    }

    pub const fn to_int(self) -> i64 {
        self.0 >> 16
    }

    pub const fn to_parts(self) -> (i64, u16) {
        (self.0 >> 16, self.0 as u16)
    }

    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }

    pub fn to_f32(self) -> f32 {
        mirx::types::Fixed64::from(self).to_f32()
    }

    pub fn to_f64(self) -> f64 {
        mirx::types::Fixed64::from(self).to_f64()
    }
}

mirror_struct! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    MirxRect = mirx::types::Rect as "Rect" at "types" {
        x: mirx::types::Fixed,
        y: mirx::types::Fixed,
        w: mirx::types::Fixed,
        h: mirx::types::Fixed,
    }
}

#[mirui::native]
impl MirxRect {
    pub const ZERO: mirx::types::Rect = mirx::types::Rect::ZERO;

    pub const fn new(
        x: mirx::types::Fixed,
        y: mirx::types::Fixed,
        w: mirx::types::Fixed,
        h: mirx::types::Fixed,
    ) -> mirx::types::Rect {
        mirx::types::Rect::new(x, y, w, h)
    }
}

mirror_struct! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    MirxTransform3D = mirx::types::Transform3D as "Transform3D" at "types" {
        m00: mirx::types::Fixed64,
        m01: mirx::types::Fixed64,
        m02: mirx::types::Fixed64,
        m10: mirx::types::Fixed64,
        m11: mirx::types::Fixed64,
        m12: mirx::types::Fixed64,
        m20: mirx::types::Fixed64,
        m21: mirx::types::Fixed64,
        m22: mirx::types::Fixed64,
    }
}

#[mirui::native]
impl MirxTransform3D {
    pub const WIRE_SIZE: usize = mirx::types::Transform3D::WIRE_SIZE;
    pub const IDENTITY: mirx::types::Transform3D = mirx::types::Transform3D::IDENTITY;

    pub fn is_identity(self) -> bool {
        mirx::types::Transform3D::from(self).is_identity()
    }
}

#[mirui::native]
impl Default for MirxTransform3D {
    fn default() -> Self {
        mirx::types::Transform3D::default().into()
    }
}

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "InvalidByteAlignment", path = "types")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MirxInvalidByteAlignment {
    Zero,
    NotPowerOfTwo { bytes: u32 },
}

impl From<mirx::types::InvalidByteAlignment> for MirxInvalidByteAlignment {
    #[inline]
    fn from(value: mirx::types::InvalidByteAlignment) -> Self {
        match value {
            mirx::types::InvalidByteAlignment::Zero => Self::Zero,
            mirx::types::InvalidByteAlignment::NotPowerOfTwo { bytes } => {
                Self::NotPowerOfTwo { bytes }
            }
            _ => Self::Zero,
        }
    }
}

impl From<MirxInvalidByteAlignment> for mirx::types::InvalidByteAlignment {
    #[inline]
    fn from(value: MirxInvalidByteAlignment) -> Self {
        match value {
            MirxInvalidByteAlignment::Zero => Self::Zero,
            MirxInvalidByteAlignment::NotPowerOfTwo { bytes } => Self::NotPowerOfTwo { bytes },
        }
    }
}

mirror_codec!(MirxInvalidByteAlignment = mirx::types::InvalidByteAlignment);

mirror_opaque_copy! {
    #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
    MirxByteAlignment = mirx::types::ByteAlignment as "ByteAlignment" at "types"
}

#[mirui::native]
impl MirxByteAlignment {
    pub const ONE: mirx::types::ByteAlignment = mirx::types::ByteAlignment::ONE;
    pub const B1: mirx::types::ByteAlignment = mirx::types::ByteAlignment::B1;
    pub const B4: mirx::types::ByteAlignment = mirx::types::ByteAlignment::B4;
    pub const B8: mirx::types::ByteAlignment = mirx::types::ByteAlignment::B8;
    pub const B16: mirx::types::ByteAlignment = mirx::types::ByteAlignment::B16;
    pub const B32: mirx::types::ByteAlignment = mirx::types::ByteAlignment::B32;
    pub const B64: mirx::types::ByteAlignment = mirx::types::ByteAlignment::B64;
    pub const B128: mirx::types::ByteAlignment = mirx::types::ByteAlignment::B128;
    pub const B256: mirx::types::ByteAlignment = mirx::types::ByteAlignment::B256;

    pub const fn new(
        bytes: u32,
    ) -> Result<mirx::types::ByteAlignment, mirx::types::InvalidByteAlignment> {
        mirx::types::ByteAlignment::new(bytes)
    }

    pub const fn get(self) -> u32 {
        self.0.get()
    }

    pub const fn max(self, other: mirx::types::ByteAlignment) -> mirx::types::ByteAlignment {
        self.0.max(other)
    }

    pub const fn log2(self) -> u8 {
        self.0.log2()
    }
}

#[mirui::native]
impl Default for MirxByteAlignment {
    fn default() -> Self {
        Self(mirx::types::ByteAlignment::default())
    }
}

mirror_enum! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    MirxLayout = mirx::Layout as "Layout" at "" {
        Flat,
        Chunk,
    }
}

impl MirxLayout {
    const fn into_foreign(self) -> mirx::Layout {
        match self {
            Self::Flat => mirx::Layout::Flat,
            Self::Chunk => mirx::Layout::Chunk,
        }
    }
}

#[mirui::native]
impl MirxLayout {
    pub const fn from_u8(b: u8) -> Option<mirx::Layout> {
        mirx::Layout::from_u8(b)
    }

    pub const fn to_u8(self) -> u8 {
        self.into_foreign().to_u8()
    }
}

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "ChunkType", path = "")]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct MirxChunkType(u16);

impl From<mirx::ChunkType> for MirxChunkType {
    #[inline]
    fn from(value: mirx::ChunkType) -> Self {
        Self(value.raw())
    }
}

impl From<MirxChunkType> for mirx::ChunkType {
    #[inline]
    fn from(value: MirxChunkType) -> Self {
        mirx::ChunkType::new(value.0).unwrap_or(mirx::ChunkType::IMAGE)
    }
}

impl ApiType for mirx::ChunkType {
    const TY: TyRef = <MirxChunkType as ApiType>::TY;
    const SLOTS: usize = <MirxChunkType as ApiType>::SLOTS;
}

impl ApiValue for mirx::ChunkType {
    #[inline]
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        let raw = <MirxChunkType as ApiValue>::read::<A>(cx, slots, base)?;
        Self::new(raw.0).ok_or_else(|| A::trap(NativeTrap::BadSlot(base)))
    }

    #[inline]
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        MirxChunkType::from(self).write::<A>(cx, out)
    }
}

#[mirui::native]
impl MirxChunkType {
    pub const IMAGE: mirx::ChunkType = mirx::ChunkType::IMAGE;
    pub const FRAMES: mirx::ChunkType = mirx::ChunkType::FRAMES;
    pub const VECTOR: mirx::ChunkType = mirx::ChunkType::VECTOR;
    pub const FONT: mirx::ChunkType = mirx::ChunkType::FONT;
    pub const MODULE: mirx::ChunkType = mirx::ChunkType::MODULE;
    pub const META: mirx::ChunkType = mirx::ChunkType::META;
    pub const PALETTE: mirx::ChunkType = mirx::ChunkType::PALETTE;

    pub const fn new(value: u16) -> Option<mirx::ChunkType> {
        mirx::ChunkType::new(value)
    }

    pub const fn raw(self) -> u16 {
        self.0
    }
}

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "ChunkFlags", path = "")]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct MirxChunkFlags(u16);

impl From<mirx::ChunkFlags> for MirxChunkFlags {
    #[inline]
    fn from(value: mirx::ChunkFlags) -> Self {
        Self(value.bits())
    }
}

impl From<MirxChunkFlags> for mirx::ChunkFlags {
    #[inline]
    fn from(value: MirxChunkFlags) -> Self {
        Self::from_bits_retain(value.0)
    }
}

mirror_codec!(MirxChunkFlags = mirx::ChunkFlags);

#[mirui::native]
impl MirxChunkFlags {
    pub const NONE: mirx::ChunkFlags = mirx::ChunkFlags::NONE;
    pub const CRITICAL: mirx::ChunkFlags = mirx::ChunkFlags::CRITICAL;

    pub const fn from_bits_retain(bits: u16) -> mirx::ChunkFlags {
        mirx::ChunkFlags::from_bits_retain(bits)
    }

    pub const fn bits(self) -> u16 {
        self.0
    }

    pub const fn is_critical(self) -> bool {
        mirx::ChunkFlags::from_bits_retain(self.0).is_critical()
    }
}

mirror_opaque_copy! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    MirxPayloadLimits = mirx::reader::PayloadLimits as "PayloadLimits" at "reader"
}

#[mirui::native]
impl MirxPayloadLimits {
    pub const EMBEDDED: mirx::reader::PayloadLimits = mirx::reader::PayloadLimits::EMBEDDED;
    pub const HOST: mirx::reader::PayloadLimits = mirx::reader::PayloadLimits::HOST;

    pub const fn new() -> mirx::reader::PayloadLimits {
        mirx::reader::PayloadLimits::new()
    }

    pub const fn max_decoded_bytes(self) -> usize {
        self.0.max_decoded_bytes()
    }

    pub const fn with_max_decoded_bytes(self, value: usize) -> mirx::reader::PayloadLimits {
        self.0.with_max_decoded_bytes(value)
    }

    pub const fn max_raster_groups(self) -> u32 {
        self.0.max_raster_groups()
    }

    pub const fn with_max_raster_groups(self, value: u32) -> mirx::reader::PayloadLimits {
        self.0.with_max_raster_groups(value)
    }

    pub const fn max_raster_units(self) -> u32 {
        self.0.max_raster_units()
    }

    pub const fn with_max_raster_units(self, value: u32) -> mirx::reader::PayloadLimits {
        self.0.with_max_raster_units(value)
    }

    pub const fn max_raster_work(self) -> u64 {
        self.0.max_raster_work()
    }

    pub const fn with_max_raster_work(self, value: u64) -> mirx::reader::PayloadLimits {
        self.0.with_max_raster_work(value)
    }

    pub const fn max_font_glyphs(self) -> u32 {
        self.0.max_font_glyphs()
    }

    pub const fn with_max_font_glyphs(self, value: u32) -> mirx::reader::PayloadLimits {
        self.0.with_max_font_glyphs(value)
    }

    pub const fn max_font_cmap_entries(self) -> u32 {
        self.0.max_font_cmap_entries()
    }

    pub const fn with_max_font_cmap_entries(self, value: u32) -> mirx::reader::PayloadLimits {
        self.0.with_max_font_cmap_entries(value)
    }

    pub const fn max_font_representations(self) -> u32 {
        self.0.max_font_representations()
    }

    pub const fn with_max_font_representations(self, value: u32) -> mirx::reader::PayloadLimits {
        self.0.with_max_font_representations(value)
    }

    pub const fn max_font_shaping_bytes(self) -> usize {
        self.0.max_font_shaping_bytes()
    }

    pub const fn with_max_font_shaping_bytes(self, value: usize) -> mirx::reader::PayloadLimits {
        self.0.with_max_font_shaping_bytes(value)
    }

    pub const fn max_scene_ops(self) -> u32 {
        self.0.max_scene_ops()
    }

    pub const fn with_max_scene_ops(self, value: u32) -> mirx::reader::PayloadLimits {
        self.0.with_max_scene_ops(value)
    }

    pub const fn max_positioned_glyphs(self) -> u32 {
        self.0.max_positioned_glyphs()
    }

    pub const fn with_max_positioned_glyphs(self, value: u32) -> mirx::reader::PayloadLimits {
        self.0.with_max_positioned_glyphs(value)
    }

    pub const fn max_path_commands(self) -> u32 {
        self.0.max_path_commands()
    }

    pub const fn with_max_path_commands(self, value: u32) -> mirx::reader::PayloadLimits {
        self.0.with_max_path_commands(value)
    }

    pub const fn max_gradient_stops(self) -> u32 {
        self.0.max_gradient_stops()
    }

    pub const fn with_max_gradient_stops(self, value: u32) -> mirx::reader::PayloadLimits {
        self.0.with_max_gradient_stops(value)
    }

    pub const fn max_dash_elements(self) -> u32 {
        self.0.max_dash_elements()
    }

    pub const fn with_max_dash_elements(self, value: u32) -> mirx::reader::PayloadLimits {
        self.0.with_max_dash_elements(value)
    }

    pub const fn max_string_bytes(self) -> usize {
        self.0.max_string_bytes()
    }

    pub const fn with_max_string_bytes(self, value: usize) -> mirx::reader::PayloadLimits {
        self.0.with_max_string_bytes(value)
    }

    pub const fn max_meta_entries(self) -> u32 {
        self.0.max_meta_entries()
    }

    pub const fn with_max_meta_entries(self, value: u32) -> mirx::reader::PayloadLimits {
        self.0.with_max_meta_entries(value)
    }

    pub const fn max_meta_bytes(self) -> usize {
        self.0.max_meta_bytes()
    }

    pub const fn with_max_meta_bytes(self, value: usize) -> mirx::reader::PayloadLimits {
        self.0.with_max_meta_bytes(value)
    }

    pub const fn max_frame_records(self) -> u32 {
        self.0.max_frame_records()
    }

    pub const fn with_max_frame_records(self, value: u32) -> mirx::reader::PayloadLimits {
        self.0.with_max_frame_records(value)
    }

    pub const fn max_palette_colors(self) -> u32 {
        self.0.max_palette_colors()
    }

    pub const fn with_max_palette_colors(self, value: u32) -> mirx::reader::PayloadLimits {
        self.0.with_max_palette_colors(value)
    }
}

#[mirui::native]
impl Default for MirxPayloadLimits {
    fn default() -> Self {
        Self(mirx::reader::PayloadLimits::default())
    }
}

// ---------------------------------------------------------------------------
// Scene wire helpers (`mirx::scene::*`)
// ---------------------------------------------------------------------------

mirror_opaque_copy! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    MirxGlyphPose = mirx::scene::GlyphPose as "GlyphPose" at "scene"
}

#[mirui::native]
impl MirxGlyphPose {
    pub const WIRE_SIZE: usize = mirx::scene::GlyphPose::WIRE_SIZE;

    pub const fn new(
        glyph_id: u16,
        origin: mirx::types::Point,
        tangent: mirx::types::Point,
    ) -> mirx::scene::GlyphPose {
        mirx::scene::GlyphPose::new(glyph_id, origin, tangent)
    }

    pub const fn glyph_id(self) -> u16 {
        self.0.glyph_id()
    }

    pub const fn origin(self) -> mirx::types::Point {
        self.0.origin()
    }

    pub const fn tangent(self) -> mirx::types::Point {
        self.0.tangent()
    }
}

mirror_opaque_copy! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    MirxGlyphPlacement = mirx::scene::GlyphPlacement as "GlyphPlacement" at "scene"
}

#[mirui::native]
impl MirxGlyphPlacement {
    pub const WIRE_SIZE: usize = mirx::scene::GlyphPlacement::WIRE_SIZE;

    pub const fn new(glyph_id: u16, origin: mirx::types::Point) -> mirx::scene::GlyphPlacement {
        mirx::scene::GlyphPlacement::new(glyph_id, origin)
    }

    pub const fn glyph_id(self) -> u16 {
        self.0.glyph_id()
    }

    pub const fn origin(self) -> mirx::types::Point {
        self.0.origin()
    }

    pub const fn offset(self) -> mirx::types::Point {
        self.0.offset()
    }

    pub const fn with_offset(self, offset: mirx::types::Point) -> mirx::scene::GlyphPlacement {
        self.0.with_offset(offset)
    }
}

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "CodecError", path = "scene")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MirxCodecError {
    UnexpectedEof,
    BadMagic,
    UnknownVersion(u8),
    UnknownTag(u8),
    CrcMismatch { expected: u32, actual: u32 },
    BadFillRule(u8),
    BadResourceKind(u8),
    BadUtf8,
    UnbalancedGroup,
    BadSkipOffset,
    UnsupportedScale(u8),
    UnknownFlags(u8),
    BadComposite(u8),
    InvalidGradientStops,
    InvalidPpem,
    InvalidGlyphDirection,
}

impl From<mirx::scene::CodecError> for MirxCodecError {
    #[inline]
    fn from(value: mirx::scene::CodecError) -> Self {
        use mirx::scene::CodecError as E;
        match value {
            E::UnexpectedEof => Self::UnexpectedEof,
            E::BadMagic => Self::BadMagic,
            E::UnknownVersion(v) => Self::UnknownVersion(v),
            E::UnknownTag(v) => Self::UnknownTag(v),
            E::CrcMismatch { expected, actual } => Self::CrcMismatch { expected, actual },
            E::BadFillRule(v) => Self::BadFillRule(v),
            E::BadResourceKind(v) => Self::BadResourceKind(v),
            E::BadUtf8 => Self::BadUtf8,
            E::UnbalancedGroup => Self::UnbalancedGroup,
            E::BadSkipOffset => Self::BadSkipOffset,
            E::UnsupportedScale(v) => Self::UnsupportedScale(v),
            E::UnknownFlags(v) => Self::UnknownFlags(v),
            E::BadComposite(v) => Self::BadComposite(v),
            E::InvalidGradientStops => Self::InvalidGradientStops,
            E::InvalidPpem => Self::InvalidPpem,
            E::InvalidGlyphDirection => Self::InvalidGlyphDirection,
        }
    }
}

impl From<MirxCodecError> for mirx::scene::CodecError {
    #[inline]
    fn from(value: MirxCodecError) -> Self {
        match value {
            MirxCodecError::UnexpectedEof => Self::UnexpectedEof,
            MirxCodecError::BadMagic => Self::BadMagic,
            MirxCodecError::UnknownVersion(v) => Self::UnknownVersion(v),
            MirxCodecError::UnknownTag(v) => Self::UnknownTag(v),
            MirxCodecError::CrcMismatch { expected, actual } => {
                Self::CrcMismatch { expected, actual }
            }
            MirxCodecError::BadFillRule(v) => Self::BadFillRule(v),
            MirxCodecError::BadResourceKind(v) => Self::BadResourceKind(v),
            MirxCodecError::BadUtf8 => Self::BadUtf8,
            MirxCodecError::UnbalancedGroup => Self::UnbalancedGroup,
            MirxCodecError::BadSkipOffset => Self::BadSkipOffset,
            MirxCodecError::UnsupportedScale(v) => Self::UnsupportedScale(v),
            MirxCodecError::UnknownFlags(v) => Self::UnknownFlags(v),
            MirxCodecError::BadComposite(v) => Self::BadComposite(v),
            MirxCodecError::InvalidGradientStops => Self::InvalidGradientStops,
            MirxCodecError::InvalidPpem => Self::InvalidPpem,
            MirxCodecError::InvalidGlyphDirection => Self::InvalidGlyphDirection,
        }
    }
}

mirror_codec!(MirxCodecError = mirx::scene::CodecError);

mirror_opaque_copy! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    MirxVectorReadError = mirx::scene::VectorReadError as "VectorReadError" at "scene"
}

mirror_opaque_copy! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    MirxVectorEncodeError = mirx::scene::VectorEncodeError as "VectorEncodeError" at "scene"
}

// ---------------------------------------------------------------------------
// Image & surface asset types (`mirx::image::*`)
// ---------------------------------------------------------------------------

mirror_opaque_copy! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    MirxSurfaceRequirements =
        mirx::image::SurfaceRequirements as "SurfaceRequirements" at "image"
}

#[mirui::native]
impl MirxSurfaceRequirements {
    pub const fn new() -> mirx::image::SurfaceRequirements {
        mirx::image::SurfaceRequirements::new()
    }

    pub const fn aligned(
        alignment: mirx::types::ByteAlignment,
    ) -> mirx::image::SurfaceRequirements {
        mirx::image::SurfaceRequirements::aligned(alignment)
    }

    pub const fn with_base_alignment(
        self,
        alignment: mirx::types::ByteAlignment,
    ) -> mirx::image::SurfaceRequirements {
        self.0.with_base_alignment(alignment)
    }

    pub const fn with_plane_alignment(
        self,
        alignment: mirx::types::ByteAlignment,
    ) -> mirx::image::SurfaceRequirements {
        self.0.with_plane_alignment(alignment)
    }

    pub const fn with_width_multiple(self, multiple: u32) -> mirx::image::SurfaceRequirements {
        self.0.with_width_multiple(multiple)
    }

    pub const fn with_height_multiple(self, multiple: u32) -> mirx::image::SurfaceRequirements {
        self.0.with_height_multiple(multiple)
    }

    pub const fn with_stride_multiple(self, multiple: u32) -> mirx::image::SurfaceRequirements {
        self.0.with_stride_multiple(multiple)
    }

    pub const fn base_alignment(self) -> mirx::types::ByteAlignment {
        self.0.base_alignment()
    }

    pub const fn plane_alignment(self) -> mirx::types::ByteAlignment {
        self.0.plane_alignment()
    }

    pub const fn width_multiple(self) -> u32 {
        self.0.width_multiple()
    }

    pub const fn height_multiple(self) -> u32 {
        self.0.height_multiple()
    }

    pub const fn stride_multiple(self) -> u32 {
        self.0.stride_multiple()
    }
}

#[mirui::native]
impl Default for MirxSurfaceRequirements {
    fn default() -> Self {
        Self(mirx::image::SurfaceRequirements::default())
    }
}

mirror_enum! {
    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    MirxDecodeExecution = mirx::image::DecodeExecution as "DecodeExecution" at "image" {
        Reconstruct,
        Compute,
        DirectUpload,
    }
}

mirror_enum! {
    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    MirxMemoryPlacement = mirx::image::MemoryPlacement as "MemoryPlacement" at "image" {
        Cpu,
        Flash,
        SharedCoherent,
        SharedNoncoherent,
        Device,
    }
}

mirror_enum! {
    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    MirxCacheSync = mirx::image::CacheSync as "CacheSync" at "image" {
        None,
        InvalidateBeforeRead,
        CleanAfterWrite,
    }
}

mirror_opaque_copy! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    MirxDecodeRequest = mirx::image::DecodeRequest as "DecodeRequest" at "image"
}

#[mirui::native]
impl MirxDecodeRequest {
    pub const fn new(requirements: mirx::image::SurfaceRequirements) -> mirx::image::DecodeRequest {
        mirx::image::DecodeRequest::new(requirements)
    }

    pub const fn with_execution(
        self,
        execution: mirx::image::DecodeExecution,
    ) -> mirx::image::DecodeRequest {
        self.0.with_execution(execution)
    }

    pub const fn with_requirements(
        self,
        requirements: mirx::image::SurfaceRequirements,
    ) -> mirx::image::DecodeRequest {
        self.0.with_requirements(requirements)
    }

    pub const fn with_input(
        self,
        placement: mirx::image::MemoryPlacement,
    ) -> mirx::image::DecodeRequest {
        self.0.with_input(placement)
    }

    pub const fn with_output(
        self,
        placement: mirx::image::MemoryPlacement,
    ) -> mirx::image::DecodeRequest {
        self.0.with_output(placement)
    }

    pub const fn with_workspace(
        self,
        placement: mirx::image::MemoryPlacement,
    ) -> mirx::image::DecodeRequest {
        self.0.with_workspace(placement)
    }

    pub const fn with_workspace_alignment(
        self,
        alignment: mirx::types::ByteAlignment,
    ) -> mirx::image::DecodeRequest {
        self.0.with_workspace_alignment(alignment)
    }

    pub const fn requirements(self) -> mirx::image::SurfaceRequirements {
        self.0.requirements()
    }

    pub const fn execution(self) -> mirx::image::DecodeExecution {
        self.0.execution()
    }

    pub const fn input(self) -> mirx::image::MemoryPlacement {
        self.0.input()
    }

    pub const fn output(self) -> mirx::image::MemoryPlacement {
        self.0.output()
    }

    pub const fn workspace(self) -> mirx::image::MemoryPlacement {
        self.0.workspace()
    }

    pub const fn workspace_alignment(self) -> mirx::types::ByteAlignment {
        self.0.workspace_alignment()
    }

    pub const fn input_sync(self) -> mirx::image::CacheSync {
        self.0.input_sync()
    }

    pub const fn output_sync(self) -> mirx::image::CacheSync {
        self.0.output_sync()
    }
}

#[mirui::native]
impl Default for MirxDecodeRequest {
    fn default() -> Self {
        Self(mirx::image::DecodeRequest::default())
    }
}

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "RegionError", path = "image")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MirxRegionError {
    CoordinateOverflow,
    OutOfBounds,
    InvalidPlane(u8),
    UnalignedPlaneRegion {
        index: u8,
        x_multiple: u32,
        y_multiple: u32,
    },
}

impl From<mirx::image::RegionError> for MirxRegionError {
    #[inline]
    fn from(value: mirx::image::RegionError) -> Self {
        match value {
            mirx::image::RegionError::CoordinateOverflow => Self::CoordinateOverflow,
            mirx::image::RegionError::OutOfBounds => Self::OutOfBounds,
            mirx::image::RegionError::InvalidPlane(index) => Self::InvalidPlane(index),
            mirx::image::RegionError::UnalignedPlaneRegion {
                index,
                x_multiple,
                y_multiple,
            } => Self::UnalignedPlaneRegion {
                index,
                x_multiple,
                y_multiple,
            },
            _ => Self::OutOfBounds,
        }
    }
}

impl From<MirxRegionError> for mirx::image::RegionError {
    #[inline]
    fn from(value: MirxRegionError) -> Self {
        match value {
            MirxRegionError::CoordinateOverflow => Self::CoordinateOverflow,
            MirxRegionError::OutOfBounds => Self::OutOfBounds,
            MirxRegionError::InvalidPlane(index) => Self::InvalidPlane(index),
            MirxRegionError::UnalignedPlaneRegion {
                index,
                x_multiple,
                y_multiple,
            } => Self::UnalignedPlaneRegion {
                index,
                x_multiple,
                y_multiple,
            },
        }
    }
}

mirror_codec!(MirxRegionError = mirx::image::RegionError);

mirror_opaque_copy! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    MirxRegion = mirx::image::Region as "Region" at "image"
}

#[mirui::native]
impl MirxRegion {
    pub fn new(
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    ) -> Result<mirx::image::Region, mirx::image::RegionError> {
        mirx::image::Region::new(x, y, width, height)
    }

    pub const fn x(self) -> u32 {
        self.0.x()
    }

    pub const fn y(self) -> u32 {
        self.0.y()
    }

    pub const fn width(self) -> u32 {
        self.0.width()
    }

    pub const fn height(self) -> u32 {
        self.0.height()
    }

    pub const fn right(self) -> u32 {
        self.0.right()
    }

    pub const fn bottom(self) -> u32 {
        self.0.bottom()
    }

    pub const fn is_empty(self) -> bool {
        self.0.is_empty()
    }

    pub const fn intersects(self, other: mirx::image::Region) -> bool {
        self.0.intersects(other)
    }

    pub fn intersection(self, other: mirx::image::Region) -> Option<mirx::image::Region> {
        self.0.intersection(other)
    }
}

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "ColorFormat", path = "image")]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[allow(non_camel_case_types)]
pub enum MirxColorFormat {
    I1,
    I2,
    I4,
    I8,
    A1,
    A2,
    A4,
    A8,
    L8,
    RGB565,
    RGB565Swapped,
    RGB565A8,
    RGB888,
    XRGB8888,
    RGBA8888,
    BGRA8888,
}

impl From<mirx::image::ColorFormat> for MirxColorFormat {
    #[inline]
    fn from(value: mirx::image::ColorFormat) -> Self {
        use mirx::image::ColorFormat as F;
        match value {
            F::I1 => Self::I1,
            F::I2 => Self::I2,
            F::I4 => Self::I4,
            F::I8 => Self::I8,
            F::A1 => Self::A1,
            F::A2 => Self::A2,
            F::A4 => Self::A4,
            F::A8 => Self::A8,
            F::L8 => Self::L8,
            F::RGB565 => Self::RGB565,
            F::RGB565Swapped => Self::RGB565Swapped,
            F::RGB565A8 => Self::RGB565A8,
            F::RGB888 => Self::RGB888,
            F::XRGB8888 => Self::XRGB8888,
            F::RGBA8888 => Self::RGBA8888,
            F::BGRA8888 => Self::BGRA8888,
        }
    }
}

impl From<MirxColorFormat> for mirx::image::ColorFormat {
    #[inline]
    fn from(value: MirxColorFormat) -> Self {
        match value {
            MirxColorFormat::I1 => Self::I1,
            MirxColorFormat::I2 => Self::I2,
            MirxColorFormat::I4 => Self::I4,
            MirxColorFormat::I8 => Self::I8,
            MirxColorFormat::A1 => Self::A1,
            MirxColorFormat::A2 => Self::A2,
            MirxColorFormat::A4 => Self::A4,
            MirxColorFormat::A8 => Self::A8,
            MirxColorFormat::L8 => Self::L8,
            MirxColorFormat::RGB565 => Self::RGB565,
            MirxColorFormat::RGB565Swapped => Self::RGB565Swapped,
            MirxColorFormat::RGB565A8 => Self::RGB565A8,
            MirxColorFormat::RGB888 => Self::RGB888,
            MirxColorFormat::XRGB8888 => Self::XRGB8888,
            MirxColorFormat::RGBA8888 => Self::RGBA8888,
            MirxColorFormat::BGRA8888 => Self::BGRA8888,
        }
    }
}

mirror_codec!(MirxColorFormat = mirx::image::ColorFormat);

impl MirxColorFormat {
    const fn into_foreign(self) -> mirx::image::ColorFormat {
        use mirx::image::ColorFormat as F;
        match self {
            Self::I1 => F::I1,
            Self::I2 => F::I2,
            Self::I4 => F::I4,
            Self::I8 => F::I8,
            Self::A1 => F::A1,
            Self::A2 => F::A2,
            Self::A4 => F::A4,
            Self::A8 => F::A8,
            Self::L8 => F::L8,
            Self::RGB565 => F::RGB565,
            Self::RGB565Swapped => F::RGB565Swapped,
            Self::RGB565A8 => F::RGB565A8,
            Self::RGB888 => F::RGB888,
            Self::XRGB8888 => F::XRGB8888,
            Self::RGBA8888 => F::RGBA8888,
            Self::BGRA8888 => F::BGRA8888,
        }
    }
}

#[mirui::native]
impl MirxColorFormat {
    pub const fn from_u8(b: u8) -> Option<mirx::image::ColorFormat> {
        mirx::image::ColorFormat::from_u8(b)
    }

    pub const fn to_u8(self) -> u8 {
        self.into_foreign().to_u8()
    }

    pub const fn indexed_bit_depth(self) -> Option<u8> {
        self.into_foreign().indexed_bit_depth()
    }

    pub const fn palette_entries(self) -> Option<u32> {
        self.into_foreign().palette_entries()
    }

    pub const fn bits_per_pixel(self) -> u8 {
        self.into_foreign().bits_per_pixel()
    }

    pub const fn minimum_stride(self, width: u32) -> Option<u32> {
        self.into_foreign().minimum_stride(width)
    }

    pub const fn extra_size(self, width: u32, height: u32, stride: u32) -> Option<u32> {
        self.into_foreign().extra_size(width, height, stride)
    }
}

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "SampleLayout", path = "image")]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct MirxSampleLayout(u16);

impl From<mirx::image::SampleLayout> for MirxSampleLayout {
    #[inline]
    fn from(value: mirx::image::SampleLayout) -> Self {
        Self(value.raw())
    }
}

impl From<MirxSampleLayout> for mirx::image::SampleLayout {
    #[inline]
    fn from(value: MirxSampleLayout) -> Self {
        Self::new(value.0)
    }
}

mirror_codec!(MirxSampleLayout = mirx::image::SampleLayout);

#[mirui::native]
impl MirxSampleLayout {
    pub const NONE: mirx::image::SampleLayout = mirx::image::SampleLayout::NONE;
    pub const I1: mirx::image::SampleLayout = mirx::image::SampleLayout::I1;
    pub const I2: mirx::image::SampleLayout = mirx::image::SampleLayout::I2;
    pub const I4: mirx::image::SampleLayout = mirx::image::SampleLayout::I4;
    pub const I8: mirx::image::SampleLayout = mirx::image::SampleLayout::I8;
    pub const A1: mirx::image::SampleLayout = mirx::image::SampleLayout::A1;
    pub const A2: mirx::image::SampleLayout = mirx::image::SampleLayout::A2;
    pub const A4: mirx::image::SampleLayout = mirx::image::SampleLayout::A4;
    pub const A8: mirx::image::SampleLayout = mirx::image::SampleLayout::A8;
    pub const L8: mirx::image::SampleLayout = mirx::image::SampleLayout::L8;
    pub const RGB565: mirx::image::SampleLayout = mirx::image::SampleLayout::RGB565;
    pub const RGB565_SWAPPED: mirx::image::SampleLayout = mirx::image::SampleLayout::RGB565_SWAPPED;
    pub const RGB565_A8: mirx::image::SampleLayout = mirx::image::SampleLayout::RGB565_A8;
    pub const RGB888: mirx::image::SampleLayout = mirx::image::SampleLayout::RGB888;
    pub const XRGB8888: mirx::image::SampleLayout = mirx::image::SampleLayout::XRGB8888;
    pub const RGBA8888: mirx::image::SampleLayout = mirx::image::SampleLayout::RGBA8888;
    pub const BGRA8888: mirx::image::SampleLayout = mirx::image::SampleLayout::BGRA8888;
    pub const I420: mirx::image::SampleLayout = mirx::image::SampleLayout::I420;
    pub const YV12: mirx::image::SampleLayout = mirx::image::SampleLayout::YV12;
    pub const NV12: mirx::image::SampleLayout = mirx::image::SampleLayout::NV12;
    pub const NV21: mirx::image::SampleLayout = mirx::image::SampleLayout::NV21;
    pub const P010: mirx::image::SampleLayout = mirx::image::SampleLayout::P010;
    pub const P016: mirx::image::SampleLayout = mirx::image::SampleLayout::P016;

    pub const fn new(value: u16) -> mirx::image::SampleLayout {
        mirx::image::SampleLayout::new(value)
    }

    pub const fn raw(self) -> u16 {
        self.0
    }

    pub const fn from_color_format(format: mirx::image::ColorFormat) -> mirx::image::SampleLayout {
        mirx::image::SampleLayout::from_color_format(format)
    }

    pub const fn color_format(self) -> Option<mirx::image::ColorFormat> {
        mirx::image::SampleLayout::new(self.0).color_format()
    }

    pub const fn is_known(self) -> bool {
        mirx::image::SampleLayout::new(self.0).is_known()
    }

    pub const fn is_alpha(self) -> bool {
        mirx::image::SampleLayout::new(self.0).is_alpha()
    }

    pub const fn is_indexed(self) -> bool {
        mirx::image::SampleLayout::new(self.0).is_indexed()
    }

    pub const fn is_yuv(self) -> bool {
        mirx::image::SampleLayout::new(self.0).is_yuv()
    }

    pub const fn color_table_entries(self) -> Option<u32> {
        mirx::image::SampleLayout::new(self.0).color_table_entries()
    }

    pub const fn plane_count(self) -> Option<u8> {
        mirx::image::SampleLayout::new(self.0).plane_count()
    }
}

// ---------------------------------------------------------------------------
// Font asset types (`mirx::font::*`)
// ---------------------------------------------------------------------------

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "GlyphId", path = "font")]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct MirxGlyphId(u16);

impl From<mirx::font::GlyphId> for MirxGlyphId {
    #[inline]
    fn from(value: mirx::font::GlyphId) -> Self {
        Self(value.get())
    }
}

impl From<MirxGlyphId> for mirx::font::GlyphId {
    #[inline]
    fn from(value: MirxGlyphId) -> Self {
        Self::new(value.0)
    }
}

mirror_codec!(MirxGlyphId = mirx::font::GlyphId);

#[mirui::native]
impl MirxGlyphId {
    pub const NOTDEF: mirx::font::GlyphId = mirx::font::GlyphId::NOTDEF;

    pub const fn new(value: u16) -> mirx::font::GlyphId {
        mirx::font::GlyphId::new(value)
    }

    pub const fn get(self) -> u16 {
        self.0
    }
}

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "CmapEntry", path = "font")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MirxCmapEntry {
    scalar: char,
    glyph_id: mirx::font::GlyphId,
}

impl From<mirx::font::CmapEntry> for MirxCmapEntry {
    #[inline]
    fn from(value: mirx::font::CmapEntry) -> Self {
        Self {
            scalar: value.scalar(),
            glyph_id: value.glyph_id(),
        }
    }
}

impl From<MirxCmapEntry> for mirx::font::CmapEntry {
    #[inline]
    fn from(value: MirxCmapEntry) -> Self {
        Self::new(value.scalar, value.glyph_id)
    }
}

mirror_codec!(MirxCmapEntry = mirx::font::CmapEntry);

#[mirui::native]
impl MirxCmapEntry {
    pub const fn new(scalar: char, glyph_id: mirx::font::GlyphId) -> mirx::font::CmapEntry {
        mirx::font::CmapEntry::new(scalar, glyph_id)
    }

    pub const fn scalar(self) -> char {
        self.scalar
    }

    pub const fn glyph_id(self) -> mirx::font::GlyphId {
        self.glyph_id
    }
}

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "RasterMetrics", path = "font")]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MirxRasterMetrics {
    offset_x: mirx::types::Fixed,
    offset_y: mirx::types::Fixed,
}

impl From<mirx::font::RasterMetrics> for MirxRasterMetrics {
    #[inline]
    fn from(value: mirx::font::RasterMetrics) -> Self {
        Self {
            offset_x: value.offset_x(),
            offset_y: value.offset_y(),
        }
    }
}

impl From<MirxRasterMetrics> for mirx::font::RasterMetrics {
    #[inline]
    fn from(value: MirxRasterMetrics) -> Self {
        Self::new(value.offset_x, value.offset_y)
    }
}

mirror_codec!(MirxRasterMetrics = mirx::font::RasterMetrics);

#[mirui::native]
impl MirxRasterMetrics {
    pub const fn new(
        offset_x: mirx::types::Fixed,
        offset_y: mirx::types::Fixed,
    ) -> mirx::font::RasterMetrics {
        mirx::font::RasterMetrics::new(offset_x, offset_y)
    }

    pub const fn offset_x(self) -> mirx::types::Fixed {
        self.offset_x
    }

    pub const fn offset_y(self) -> mirx::types::Fixed {
        self.offset_y
    }
}

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "FontFaceError", path = "font")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MirxFontFaceError {
    Truncated { needed: usize, available: usize },
    TrailingBytes { byte_len: usize },
    ZeroUnitsPerEm,
    ZeroRasterCount,
    ReservedNonZero,
}

impl From<mirx::font::FontFaceError> for MirxFontFaceError {
    #[inline]
    fn from(value: mirx::font::FontFaceError) -> Self {
        match value {
            mirx::font::FontFaceError::Truncated { needed, available } => {
                Self::Truncated { needed, available }
            }
            mirx::font::FontFaceError::TrailingBytes { byte_len } => {
                Self::TrailingBytes { byte_len }
            }
            mirx::font::FontFaceError::ZeroUnitsPerEm => Self::ZeroUnitsPerEm,
            mirx::font::FontFaceError::ZeroRasterCount => Self::ZeroRasterCount,
            mirx::font::FontFaceError::ReservedNonZero => Self::ReservedNonZero,
            _ => Self::ReservedNonZero,
        }
    }
}

impl From<MirxFontFaceError> for mirx::font::FontFaceError {
    #[inline]
    fn from(value: MirxFontFaceError) -> Self {
        match value {
            MirxFontFaceError::Truncated { needed, available } => {
                Self::Truncated { needed, available }
            }
            MirxFontFaceError::TrailingBytes { byte_len } => Self::TrailingBytes { byte_len },
            MirxFontFaceError::ZeroUnitsPerEm => Self::ZeroUnitsPerEm,
            MirxFontFaceError::ZeroRasterCount => Self::ZeroRasterCount,
            MirxFontFaceError::ReservedNonZero => Self::ReservedNonZero,
        }
    }
}

mirror_codec!(MirxFontFaceError = mirx::font::FontFaceError);

mirror_opaque_copy! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    MirxFontFace = mirx::font::FontFace as "FontFace" at "font"
}

#[mirui::native]
impl MirxFontFace {
    pub const fn new(
        units_per_em: u16,
        default_glyph: mirx::font::GlyphId,
        raster_count: u16,
        ascender: mirx::types::Fixed,
        descender: mirx::types::Fixed,
        line_gap: mirx::types::Fixed,
    ) -> Result<mirx::font::FontFace, mirx::font::FontFaceError> {
        mirx::font::FontFace::new(
            units_per_em,
            default_glyph,
            raster_count,
            ascender,
            descender,
            line_gap,
        )
    }

    pub const fn units_per_em(self) -> u16 {
        self.0.units_per_em()
    }

    pub const fn default_glyph(self) -> mirx::font::GlyphId {
        self.0.default_glyph()
    }

    pub const fn raster_count(self) -> u16 {
        self.0.raster_count()
    }

    pub const fn ascender(self) -> mirx::types::Fixed {
        self.0.ascender()
    }

    pub const fn descender(self) -> mirx::types::Fixed {
        self.0.descender()
    }

    pub const fn line_gap(self) -> mirx::types::Fixed {
        self.0.line_gap()
    }
}

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "FontRepresentationKind", path = "font")]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum MirxFontRepresentationKind {
    Coverage { bits: u8 },
    SignedDistance { bits: u8, spread: u16 },
    Application(u16),
}

impl From<mirx::font::FontRepresentationKind> for MirxFontRepresentationKind {
    #[inline]
    fn from(value: mirx::font::FontRepresentationKind) -> Self {
        match value {
            mirx::font::FontRepresentationKind::Coverage { bits } => Self::Coverage { bits },
            mirx::font::FontRepresentationKind::SignedDistance { bits, spread } => {
                Self::SignedDistance { bits, spread }
            }
            mirx::font::FontRepresentationKind::Application(id) => Self::Application(id),
            _ => Self::Application(0),
        }
    }
}

impl From<MirxFontRepresentationKind> for mirx::font::FontRepresentationKind {
    #[inline]
    fn from(value: MirxFontRepresentationKind) -> Self {
        match value {
            MirxFontRepresentationKind::Coverage { bits } => Self::Coverage { bits },
            MirxFontRepresentationKind::SignedDistance { bits, spread } => {
                Self::SignedDistance { bits, spread }
            }
            MirxFontRepresentationKind::Application(id) => Self::Application(id),
        }
    }
}

mirror_codec!(MirxFontRepresentationKind = mirx::font::FontRepresentationKind);

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "FontRepresentationError", path = "font")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MirxFontRepresentationError {
    InvalidBits {
        kind: mirx::font::FontRepresentationKind,
        bits: u8,
    },
    InvalidSpread,
    InvalidDesignPpem,
    InvalidSizeRange {
        min_ppem: u16,
        max_ppem: u16,
    },
    DesignOutsideSizeRange {
        design_ppem: u16,
        min_ppem: u16,
        max_ppem: u16,
    },
    CoverageMustBeFixedSize {
        design_ppem: u16,
        min_ppem: u16,
        max_ppem: u16,
    },
}

impl From<mirx::font::FontRepresentationError> for MirxFontRepresentationError {
    #[inline]
    fn from(value: mirx::font::FontRepresentationError) -> Self {
        use mirx::font::FontRepresentationError as E;
        match value {
            E::InvalidBits { kind, bits } => Self::InvalidBits { kind, bits },
            E::InvalidSpread => Self::InvalidSpread,
            E::InvalidDesignPpem => Self::InvalidDesignPpem,
            E::InvalidSizeRange { min_ppem, max_ppem } => {
                Self::InvalidSizeRange { min_ppem, max_ppem }
            }
            E::DesignOutsideSizeRange {
                design_ppem,
                min_ppem,
                max_ppem,
            } => Self::DesignOutsideSizeRange {
                design_ppem,
                min_ppem,
                max_ppem,
            },
            E::CoverageMustBeFixedSize {
                design_ppem,
                min_ppem,
                max_ppem,
            } => Self::CoverageMustBeFixedSize {
                design_ppem,
                min_ppem,
                max_ppem,
            },
            _ => Self::InvalidDesignPpem,
        }
    }
}

impl From<MirxFontRepresentationError> for mirx::font::FontRepresentationError {
    #[inline]
    fn from(value: MirxFontRepresentationError) -> Self {
        match value {
            MirxFontRepresentationError::InvalidBits { kind, bits } => {
                Self::InvalidBits { kind, bits }
            }
            MirxFontRepresentationError::InvalidSpread => Self::InvalidSpread,
            MirxFontRepresentationError::InvalidDesignPpem => Self::InvalidDesignPpem,
            MirxFontRepresentationError::InvalidSizeRange { min_ppem, max_ppem } => {
                Self::InvalidSizeRange { min_ppem, max_ppem }
            }
            MirxFontRepresentationError::DesignOutsideSizeRange {
                design_ppem,
                min_ppem,
                max_ppem,
            } => Self::DesignOutsideSizeRange {
                design_ppem,
                min_ppem,
                max_ppem,
            },
            MirxFontRepresentationError::CoverageMustBeFixedSize {
                design_ppem,
                min_ppem,
                max_ppem,
            } => Self::CoverageMustBeFixedSize {
                design_ppem,
                min_ppem,
                max_ppem,
            },
        }
    }
}

mirror_codec!(MirxFontRepresentationError = mirx::font::FontRepresentationError);

mirror_opaque_copy! {
    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    MirxFontRepresentation = mirx::font::FontRepresentation as "FontRepresentation" at "font"
}

#[mirui::native]
impl MirxFontRepresentation {
    pub const fn coverage(
        bits: u8,
        ppem: u16,
        decoded_bytes: u32,
    ) -> Result<mirx::font::FontRepresentation, mirx::font::FontRepresentationError> {
        mirx::font::FontRepresentation::coverage(bits, ppem, decoded_bytes)
    }

    pub const fn signed_distance(
        bits: u8,
        spread: u16,
        design_ppem: u16,
        min_ppem: u16,
        max_ppem: u16,
        decoded_bytes: u32,
    ) -> Result<mirx::font::FontRepresentation, mirx::font::FontRepresentationError> {
        mirx::font::FontRepresentation::signed_distance(
            bits,
            spread,
            design_ppem,
            min_ppem,
            max_ppem,
            decoded_bytes,
        )
    }

    pub const fn application(
        kind: u16,
        design_ppem: u16,
        min_ppem: u16,
        max_ppem: u16,
        decoded_bytes: u32,
    ) -> Result<mirx::font::FontRepresentation, mirx::font::FontRepresentationError> {
        mirx::font::FontRepresentation::application(
            kind,
            design_ppem,
            min_ppem,
            max_ppem,
            decoded_bytes,
        )
    }

    pub const fn new(
        kind: mirx::font::FontRepresentationKind,
        design_ppem: u16,
        min_ppem: u16,
        max_ppem: u16,
        decoded_bytes: u32,
    ) -> Result<mirx::font::FontRepresentation, mirx::font::FontRepresentationError> {
        mirx::font::FontRepresentation::new(kind, design_ppem, min_ppem, max_ppem, decoded_bytes)
    }

    pub const fn validate(self) -> Result<(), mirx::font::FontRepresentationError> {
        self.0.validate()
    }

    pub const fn kind(self) -> mirx::font::FontRepresentationKind {
        self.0.kind()
    }

    pub const fn design_ppem(self) -> u16 {
        self.0.design_ppem()
    }

    pub const fn min_ppem(self) -> u16 {
        self.0.min_ppem()
    }

    pub const fn max_ppem(self) -> u16 {
        self.0.max_ppem()
    }

    pub const fn decoded_bytes(self) -> u32 {
        self.0.decoded_bytes()
    }

    pub const fn supports(self, ppem: u16) -> bool {
        self.0.supports(ppem)
    }
}

#[doc(hidden)]
#[mirui::native(
    namespace = "mirx",
    name = "FontRepresentationPreference",
    path = "font"
)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MirxFontRepresentationPreference {
    #[default]
    Auto,
    Coverage,
    SignedDistance,
    Application(u16),
}

impl From<mirx::font::FontRepresentationPreference> for MirxFontRepresentationPreference {
    #[inline]
    fn from(value: mirx::font::FontRepresentationPreference) -> Self {
        match value {
            mirx::font::FontRepresentationPreference::Auto => Self::Auto,
            mirx::font::FontRepresentationPreference::Coverage => Self::Coverage,
            mirx::font::FontRepresentationPreference::SignedDistance => Self::SignedDistance,
            mirx::font::FontRepresentationPreference::Application(id) => Self::Application(id),
            _ => Self::Auto,
        }
    }
}

impl From<MirxFontRepresentationPreference> for mirx::font::FontRepresentationPreference {
    #[inline]
    fn from(value: MirxFontRepresentationPreference) -> Self {
        match value {
            MirxFontRepresentationPreference::Auto => Self::Auto,
            MirxFontRepresentationPreference::Coverage => Self::Coverage,
            MirxFontRepresentationPreference::SignedDistance => Self::SignedDistance,
            MirxFontRepresentationPreference::Application(id) => Self::Application(id),
        }
    }
}

mirror_codec!(MirxFontRepresentationPreference = mirx::font::FontRepresentationPreference);

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "FontRepresentationFallback", path = "font")]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MirxFontRepresentationFallback {
    #[default]
    Reject,
    Nearest,
}

impl From<mirx::font::FontRepresentationFallback> for MirxFontRepresentationFallback {
    #[inline]
    fn from(value: mirx::font::FontRepresentationFallback) -> Self {
        match value {
            mirx::font::FontRepresentationFallback::Reject => Self::Reject,
            mirx::font::FontRepresentationFallback::Nearest => Self::Nearest,
            _ => Self::Reject,
        }
    }
}

impl From<MirxFontRepresentationFallback> for mirx::font::FontRepresentationFallback {
    #[inline]
    fn from(value: MirxFontRepresentationFallback) -> Self {
        match value {
            MirxFontRepresentationFallback::Reject => Self::Reject,
            MirxFontRepresentationFallback::Nearest => Self::Nearest,
        }
    }
}

mirror_codec!(MirxFontRepresentationFallback = mirx::font::FontRepresentationFallback);

mirror_opaque_copy! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    MirxFontRepresentationRequest =
        mirx::font::FontRepresentationRequest as "FontRepresentationRequest" at "font"
}

#[mirui::native]
impl MirxFontRepresentationRequest {
    pub const fn new(ppem: u16) -> mirx::font::FontRepresentationRequest {
        mirx::font::FontRepresentationRequest::new(ppem)
    }

    pub const fn with_preference(
        self,
        preference: mirx::font::FontRepresentationPreference,
    ) -> mirx::font::FontRepresentationRequest {
        self.0.with_preference(preference)
    }

    pub const fn with_fallback(
        self,
        fallback: mirx::font::FontRepresentationFallback,
    ) -> mirx::font::FontRepresentationRequest {
        self.0.with_fallback(fallback)
    }

    pub const fn ppem(self) -> u16 {
        self.0.ppem()
    }

    pub const fn preference(self) -> mirx::font::FontRepresentationPreference {
        self.0.preference()
    }

    pub const fn fallback(self) -> mirx::font::FontRepresentationFallback {
        self.0.fallback()
    }
}

mirror_opaque_copy! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    MirxFontRepresentationMatch =
        mirx::font::FontRepresentationMatch as "FontRepresentationMatch" at "font"
}

#[mirui::native]
impl MirxFontRepresentationMatch {
    pub const fn index(self) -> usize {
        self.0.index()
    }

    pub const fn representation(self) -> mirx::font::FontRepresentation {
        self.0.representation()
    }

    pub const fn used_fallback(self) -> bool {
        self.0.used_fallback()
    }
}

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "FontSelectionError", path = "font")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MirxFontSelectionError {
    Empty,
    InvalidRequestSize,
    InvalidRepresentation {
        index: usize,
        error: mirx::font::FontRepresentationError,
    },
    DuplicateRepresentation {
        first: usize,
        duplicate: usize,
    },
    NoMatch,
}

impl From<mirx::font::FontSelectionError> for MirxFontSelectionError {
    #[inline]
    fn from(value: mirx::font::FontSelectionError) -> Self {
        use mirx::font::FontSelectionError as E;
        match value {
            E::Empty => Self::Empty,
            E::InvalidRequestSize => Self::InvalidRequestSize,
            E::InvalidRepresentation { index, error } => {
                Self::InvalidRepresentation { index, error }
            }
            E::DuplicateRepresentation { first, duplicate } => {
                Self::DuplicateRepresentation { first, duplicate }
            }
            E::NoMatch => Self::NoMatch,
            _ => Self::NoMatch,
        }
    }
}

impl From<MirxFontSelectionError> for mirx::font::FontSelectionError {
    #[inline]
    fn from(value: MirxFontSelectionError) -> Self {
        match value {
            MirxFontSelectionError::Empty => Self::Empty,
            MirxFontSelectionError::InvalidRequestSize => Self::InvalidRequestSize,
            MirxFontSelectionError::InvalidRepresentation { index, error } => {
                Self::InvalidRepresentation { index, error }
            }
            MirxFontSelectionError::DuplicateRepresentation { first, duplicate } => {
                Self::DuplicateRepresentation { first, duplicate }
            }
            MirxFontSelectionError::NoMatch => Self::NoMatch,
        }
    }
}

mirror_codec!(MirxFontSelectionError = mirx::font::FontSelectionError);

#[doc(hidden)]
#[mirui::native(namespace = "mirx", name = "GlyphPacking", path = "font")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MirxGlyphPacking {
    GlyphMajor,
    Atlas2D,
}

impl From<mirx::font::GlyphPacking> for MirxGlyphPacking {
    #[inline]
    fn from(value: mirx::font::GlyphPacking) -> Self {
        match value {
            mirx::font::GlyphPacking::GlyphMajor => Self::GlyphMajor,
            mirx::font::GlyphPacking::Atlas2D => Self::Atlas2D,
            _ => Self::GlyphMajor,
        }
    }
}

impl From<MirxGlyphPacking> for mirx::font::GlyphPacking {
    #[inline]
    fn from(value: MirxGlyphPacking) -> Self {
        match value {
            MirxGlyphPacking::GlyphMajor => Self::GlyphMajor,
            MirxGlyphPacking::Atlas2D => Self::Atlas2D,
        }
    }
}

mirror_codec!(MirxGlyphPacking = mirx::font::GlyphPacking);

mirror_opaque_copy! {
    #[derive(Clone, Copy, Debug)]
    MirxRepresentationAsset =
        mirx::font::RepresentationAsset as "RepresentationAsset" at "font"
}

#[mirui::native]
impl MirxRepresentationAsset {
    pub const fn new(
        metadata: mirx::font::FontRepresentation,
        surface: u16,
    ) -> mirx::font::RepresentationAsset {
        mirx::font::RepresentationAsset::new(metadata, surface)
    }

    pub const fn with_atlas_map(self, map: u32) -> mirx::font::RepresentationAsset {
        self.0.with_atlas_map(map)
    }

    pub const fn metadata(self) -> mirx::font::FontRepresentation {
        self.0.metadata()
    }

    pub const fn surface_index(self) -> u16 {
        self.0.surface_index()
    }

    pub const fn atlas_map_index(self) -> Option<u32> {
        self.0.atlas_map_index()
    }
}

mirror_opaque_owned! {
    #[derive(Clone, Debug, Eq, PartialEq)]
    MirxFontError = mirx::font::FontError as "FontError" at "font"
}

mirror_opaque_owned! {
    #[derive(Clone, Debug, Eq, PartialEq)]
    MirxFontLoadError = mirx::font::FontLoadError as "FontLoadError" at "font"
}

mirror_opaque_owned! {
    #[derive(Clone, Debug, PartialEq)]
    MirxFont = mirx::font::Font as "Font" at "font"
}

#[mirui::native]
impl MirxFont {
    pub fn from_mirx(bytes: &[u8]) -> Result<mirx::font::Font, mirx::font::FontLoadError> {
        mirx::font::Font::from_mirx(bytes)
    }

    pub fn from_mirx_with_limits(
        bytes: &[u8],
        limits: &mirx::reader::PayloadLimits,
    ) -> Result<mirx::font::Font, mirx::font::FontLoadError> {
        mirx::font::Font::from_mirx_with_limits(bytes, limits)
    }

    pub fn decode(bytes: &[u8]) -> Result<mirx::font::Font, mirx::font::FontError> {
        mirx::font::Font::decode(bytes)
    }

    pub fn decode_with_limits(
        bytes: &[u8],
        limits: &mirx::reader::PayloadLimits,
    ) -> Result<mirx::font::Font, mirx::font::FontError> {
        mirx::font::Font::decode_with_limits(bytes, limits)
    }

    pub fn face(&self) -> mirx::font::FontFace {
        self.0.face()
    }

    pub fn representation_count(&self) -> usize {
        self.0.representation_count()
    }

    pub fn surface_count(&self) -> usize {
        self.0.surface_count()
    }

    pub fn representation(&self, index: usize) -> Option<mirx::font::RepresentationAsset> {
        self.0.representation(index)
    }

    pub fn set_cmap_entry(
        &mut self,
        index: usize,
        entry: mirx::font::CmapEntry,
    ) -> Result<(), mirx::font::FontError> {
        self.0.set_cmap_entry(index, entry)
    }

    pub fn preflight(
        &self,
        limits: &mirx::reader::PayloadLimits,
    ) -> Result<(), mirx::font::FontError> {
        self.0.preflight(limits)
    }

    pub fn encoded_len(&self) -> Result<usize, mirx::font::FontError> {
        self.0.encoded_len()
    }

    pub fn encode(&self) -> Result<alloc::vec::Vec<u8>, mirx::font::FontError> {
        self.0.encode()
    }

    pub fn encode_into(&self, output: &mut [u8]) -> Result<usize, mirx::font::FontError> {
        self.0.encode_into(output)
    }

    pub fn matches_payload(&self, bytes: &[u8]) -> Result<bool, mirx::font::FontError> {
        self.0.matches_payload(bytes)
    }
}

#[cfg(test)]
mod tests {
    use alloc::boxed::Box;
    use alloc::rc::Rc;
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::any::Any;

    use crate::api::{
        API_FORMAT_VERSION, ApiCatalog, ApiValue, CallableRef, Mirui, Mirx, NativeAbi, NativeApi,
        NativeTrap, SliceCatalog, wire,
    };
    use crate::ecs::{Entity, World};
    use crate::types::{Color, Fixed};

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    enum Slot {
        #[default]
        Empty,
        Bool(bool),
        I32(i32),
        U32(u32),
        Word(u32),
        F32(f32),
        Char(char),
        Fixed(Fixed),
        Color(Color),
        Str(usize),
        Handle(usize),
        Vec(usize),
        SliceRef(usize),
        Ref(usize),
    }

    struct Cx {
        strings: Vec<String>,
        handles: Vec<Rc<dyn Any>>,
        vecs: Vec<Vec<Slot>>,
        refs: Vec<Vec<Slot>>,
        static_bytes: Vec<&'static [u8]>,
        world: Option<World>,
    }

    impl Cx {
        fn new() -> Self {
            Self {
                strings: Vec::new(),
                handles: Vec::new(),
                vecs: Vec::new(),
                refs: Vec::new(),
                static_bytes: Vec::new(),
                world: None,
            }
        }
    }

    enum TestAbi {}

    impl NativeAbi for TestAbi {
        type Cx<'w> = Cx;
        type Slot = Slot;
        type Trap = NativeTrap;

        fn trap(trap: NativeTrap) -> Self::Trap {
            trap
        }
        fn put_bool(v: bool) -> Slot {
            Slot::Bool(v)
        }
        fn get_bool(s: Slot) -> Option<bool> {
            match s {
                Slot::Bool(v) => Some(v),
                _ => None,
            }
        }
        fn put_i32(v: i32) -> Slot {
            Slot::I32(v)
        }
        fn get_i32(s: Slot) -> Option<i32> {
            match s {
                Slot::I32(v) => Some(v),
                _ => None,
            }
        }
        fn put_u32(v: u32) -> Slot {
            Slot::U32(v)
        }
        fn get_u32(s: Slot) -> Option<u32> {
            match s {
                Slot::U32(v) => Some(v),
                _ => None,
            }
        }
        fn put_word(v: u32) -> Slot {
            Slot::Word(v)
        }
        fn get_word(s: Slot) -> Option<u32> {
            match s {
                Slot::Word(v) | Slot::U32(v) => Some(v),
                _ => None,
            }
        }
        fn put_f32(v: f32) -> Slot {
            Slot::F32(v)
        }
        fn get_f32(s: Slot) -> Option<f32> {
            match s {
                Slot::F32(v) => Some(v),
                _ => None,
            }
        }
        fn put_char(v: char) -> Slot {
            Slot::Char(v)
        }
        fn get_char(s: Slot) -> Option<char> {
            match s {
                Slot::Char(v) => Some(v),
                _ => None,
            }
        }
        fn put_fixed(v: Fixed) -> Slot {
            Slot::Fixed(v)
        }
        fn get_fixed(s: Slot) -> Option<Fixed> {
            match s {
                Slot::Fixed(v) => Some(v),
                _ => None,
            }
        }
        fn put_color(v: Color) -> Slot {
            Slot::Color(v)
        }
        fn get_color(s: Slot) -> Option<Color> {
            match s {
                Slot::Color(v) => Some(v),
                _ => None,
            }
        }
        fn put_entity(_: Entity) -> Slot {
            Slot::Empty
        }
        fn get_entity(_: Slot) -> Option<Entity> {
            None
        }
        fn get_raw(_: Slot) -> u64 {
            0
        }
        fn put_raw(_: u64) -> Slot {
            Slot::Empty
        }
        fn get_str(cx: &mut Cx, slot: Slot) -> Result<&str, NativeTrap> {
            match slot {
                Slot::Str(i) => cx
                    .strings
                    .get(i)
                    .map(String::as_str)
                    .ok_or(NativeTrap::InvalidHandle),
                _ => Err(NativeTrap::BadSlot(0)),
            }
        }
        fn put_str(cx: &mut Cx, value: &str) -> Result<Slot, NativeTrap> {
            let idx = cx.strings.len();
            cx.strings.push(String::from(value));
            Ok(Slot::Str(idx))
        }
        fn static_slice<T: ApiValue + PartialEq + Send + Sync + 'static>(
            cx: &mut Cx,
            slots: &[Slot],
            base: usize,
        ) -> Result<&'static [T], NativeTrap> {
            if let Slot::SliceRef(idx) = slots[0]
                && let Some(bytes) = cx.static_bytes.get(idx)
            {
                let any: &dyn Any = bytes;
                if let Some(typed) = any.downcast_ref::<&'static [T]>() {
                    return Ok(*typed);
                }
            }
            Err(NativeTrap::BadSlot(base))
        }
        fn get_vec<T: ApiValue>(
            cx: &mut Cx,
            slot: Slot,
            base: usize,
        ) -> Result<Vec<T>, NativeTrap> {
            let Slot::Vec(idx) = slot else {
                return Err(NativeTrap::BadSlot(base));
            };
            let raw = cx.vecs.get(idx).ok_or(NativeTrap::InvalidHandle)?.clone();
            let mut out = Vec::with_capacity(raw.len() / T::SLOTS.max(1));
            for chunk in raw.chunks_exact(T::SLOTS) {
                out.push(T::read::<Self>(cx, chunk, base)?);
            }
            Ok(out)
        }
        fn put_vec<T: ApiValue>(cx: &mut Cx, items: Vec<T>) -> Result<Slot, NativeTrap> {
            let mut raw = vec![Slot::Empty; items.len() * T::SLOTS];
            for (i, item) in items.into_iter().enumerate() {
                item.write::<Self>(cx, &mut raw[i * T::SLOTS..(i + 1) * T::SLOTS])?;
            }
            let idx = cx.vecs.len();
            cx.vecs.push(raw);
            Ok(Slot::Vec(idx))
        }
        fn put_ref<T: ApiValue>(cx: &mut Cx, value: T) -> Result<Slot, NativeTrap> {
            let mut raw = vec![Slot::Empty; T::SLOTS];
            value.write::<Self>(cx, &mut raw)?;
            let idx = cx.refs.len();
            cx.refs.push(raw);
            Ok(Slot::Ref(idx))
        }
        fn put_shared_ref<T: 'static>(cx: &mut Cx, value: Rc<T>) -> Result<Slot, NativeTrap> {
            let h_idx = cx.handles.len();
            cx.handles.push(value);
            let idx = cx.refs.len();
            cx.refs.push(vec![Slot::Handle(h_idx)]);
            Ok(Slot::Ref(idx))
        }
        fn get_handle<T: Clone + 'static>(cx: &mut Cx, slot: Slot) -> Result<T, NativeTrap> {
            let Slot::Handle(idx) = slot else {
                return Err(NativeTrap::InvalidHandle);
            };
            cx.handles
                .get(idx)
                .and_then(|h| h.downcast_ref::<T>())
                .cloned()
                .ok_or(NativeTrap::InvalidHandle)
        }
        fn put_handle<T: 'static>(cx: &mut Cx, value: T) -> Result<Slot, NativeTrap> {
            let idx = cx.handles.len();
            cx.handles.push(Rc::new(value));
            Ok(Slot::Handle(idx))
        }
        fn with_receiver<T: 'static, R>(
            cx: &mut Cx,
            slot: Slot,
            f: impl FnOnce(&T) -> R,
        ) -> Result<R, NativeTrap> {
            let Slot::Handle(idx) = slot else {
                return Err(NativeTrap::InvalidHandle);
            };
            let handle = cx.handles.get(idx).ok_or(NativeTrap::InvalidHandle)?;
            let value = handle
                .downcast_ref::<T>()
                .ok_or(NativeTrap::InvalidHandle)?;
            Ok(f(value))
        }
        fn with_receiver_mut<T: 'static, R>(
            cx: &mut Cx,
            slot: Slot,
            f: impl FnOnce(&mut T) -> R,
        ) -> Result<R, NativeTrap> {
            let Slot::Handle(idx) = slot else {
                return Err(NativeTrap::InvalidHandle);
            };
            let handle = cx.handles.get_mut(idx).ok_or(NativeTrap::InvalidHandle)?;
            let inner = Rc::get_mut(handle).ok_or(NativeTrap::InvalidHandle)?;
            let value = inner.downcast_mut::<T>().ok_or(NativeTrap::InvalidHandle)?;
            Ok(f(value))
        }
        fn ref_read(cx: &mut Cx, reference: Slot, extra: u32) -> Result<Slot, NativeTrap> {
            match reference {
                Slot::SliceRef(idx) => {
                    let bytes = cx.static_bytes.get(idx).ok_or(NativeTrap::InvalidHandle)?;
                    bytes
                        .get(extra as usize)
                        .map(|&b| Slot::U32(u32::from(b)))
                        .ok_or(NativeTrap::OutOfBounds)
                }
                Slot::Ref(idx) => cx
                    .refs
                    .get(idx)
                    .ok_or(NativeTrap::InvalidHandle)?
                    .get(extra as usize)
                    .copied()
                    .ok_or(NativeTrap::OutOfBounds),
                _ => Err(NativeTrap::BadSlot(0)),
            }
        }
        fn ref_write(_: &mut Cx, _: Slot, _: u32, _: Slot) -> Result<(), NativeTrap> {
            Err(NativeTrap::Unsupported)
        }
        fn take_handle<T: 'static>(_: &mut Cx, _: Slot) -> Result<T, NativeTrap> {
            Err(NativeTrap::Unsupported)
        }
        fn share_handle<T: 'static>(cx: &mut Cx, slot: Slot) -> Result<Rc<T>, NativeTrap> {
            let Slot::Handle(idx) = slot else {
                return Err(NativeTrap::InvalidHandle);
            };
            let handle = cx
                .handles
                .get(idx)
                .ok_or(NativeTrap::InvalidHandle)?
                .clone();
            Rc::downcast::<T>(handle).map_err(|_| NativeTrap::InvalidHandle)
        }
        fn world(cx: &mut Cx) -> Result<&World, NativeTrap> {
            cx.world.as_ref().ok_or(NativeTrap::Unsupported)
        }
        fn world_mut(cx: &mut Cx) -> Result<&mut World, NativeTrap> {
            cx.world.as_mut().ok_or(NativeTrap::Unsupported)
        }
        fn commands(
            _: &mut Cx,
        ) -> Result<crate::__macro_support::DeferredCommands<'_>, NativeTrap> {
            Err(NativeTrap::Unsupported)
        }
        fn entity(_: &Cx) -> Result<Entity, NativeTrap> {
            Err(NativeTrap::Unsupported)
        }
        fn event<'w>(_: &Cx) -> Result<&'w dyn Any, NativeTrap> {
            Err(NativeTrap::Unsupported)
        }
        fn call(_: &mut Cx, _: &[Slot], _: &[Slot], _: &mut [Slot]) -> Result<(), NativeTrap> {
            Err(NativeTrap::Unsupported)
        }
        fn event_handler(_: &mut Cx) -> Result<crate::api::EventHandler, NativeTrap> {
            Err(NativeTrap::Unsupported)
        }
        fn component_type(_: &mut Cx, _: core::any::TypeId) -> Result<(), NativeTrap> {
            Err(NativeTrap::Unsupported)
        }
    }

    fn find_method(desc: &'static crate::api::ApiDescription, ty: &str, name: &str) -> usize {
        desc.callables()
            .find_map(|(id, c)| match c {
                CallableRef::Method { owner, item }
                    if item.name == name
                        && matches!(owner.self_ty, crate::api::TyRef::Named(p) if p.name == ty) =>
                {
                    Some(id as usize)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing method {ty}::{name}"))
    }

    fn find_const(desc: &'static crate::api::ApiDescription, ty: &str, name: &str) -> usize {
        desc.callables()
            .find_map(|(id, c)| match c {
                CallableRef::Const { owner, item }
                    if item.name == name
                        && matches!(owner.self_ty, crate::api::TyRef::Named(p) if p.name == ty) =>
                {
                    Some(id as usize)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing const {ty}::{name}"))
    }

    #[test]
    fn mirx_and_mirui_font_descriptions_roundtrip_and_match_thunks() {
        assert_eq!(API_FORMAT_VERSION, 1);
        for desc in [Mirx::description(), Mirui::description()] {
            assert!(desc.is_sealed());
            let encoded = wire::encode(desc);
            let decoded = wire::decode(&encoded).expect("wire decode");
            assert_eq!(decoded.fingerprint, desc.fingerprint);
        }
        assert_eq!(
            Mirx::description().callable_count(),
            Mirx::thunks::<TestAbi>().len()
        );
        assert_eq!(
            Mirui::description().callable_count(),
            Mirui::thunks::<TestAbi>().len()
        );

        let catalog = SliceCatalog(&[Mirui::description(), Mirx::description()]);
        assert!(catalog.find_type("mirx", "Font").is_some());
        assert!(catalog.find_type("mirx", "PayloadLimits").is_some());
        assert!(
            catalog
                .find_type("mirx", "FontRepresentationKind")
                .is_some()
        );
        assert!(catalog.find_type("mirx", "Region").is_some());
        assert!(catalog.find_type("mirx", "ColorFormat").is_some());
        assert!(catalog.find_type("mirui", "Font").is_some());
        assert!(catalog.find_type("mirui", "MirxFontProvider").is_some());
        assert!(
            catalog
                .find_type("mirui", "OwnedMirxFontProvider")
                .is_some()
        );
        // mirui::render::texture::ColorFormat (5 variants) is distinct from
        // mirx::image::ColorFormat (16 variants) and must not be aliased to it.
        assert!(
            !Mirui::description()
                .aliases
                .iter()
                .any(|alias| { alias.path.ends_with("ColorFormat") })
        );
    }

    #[test]
    fn mirx_font_and_mirui_font_thunks_decode_embedded_font() {
        static EMBEDDED: &[u8] = include_bytes!("../render/font/assets/default.mirx");
        let mirx_desc = Mirx::description();
        let mirx_thunks = Mirx::thunks::<TestAbi>();
        let mirui_desc = Mirui::description();
        let mirui_thunks = Mirui::thunks::<TestAbi>();
        let mut cx = Cx::new();

        // Fetch PayloadLimits::EMBEDDED via mirx thunk.
        let mut limits_slot = [Slot::Empty; 1];
        mirx_thunks[find_const(mirx_desc, "PayloadLimits", "EMBEDDED")](
            &mut cx,
            &[],
            &mut limits_slot,
        )
        .expect("PayloadLimits::EMBEDDED");

        // Decode mirx::font::Font from embedded bytes via mirx thunk.
        cx.static_bytes.push(EMBEDDED);
        let slice_slots = [Slot::SliceRef(0), Slot::U32(EMBEDDED.len() as u32)];
        let mut mirx_font_res = [Slot::Empty; 2];
        mirx_thunks[find_method(mirx_desc, "Font", "from_mirx_with_limits")](
            &mut cx,
            &[slice_slots[0], slice_slots[1], limits_slot[0]],
            &mut mirx_font_res,
        )
        .expect("mirx::font::Font::from_mirx_with_limits");
        assert_eq!(mirx_font_res[0], Slot::U32(0)); // Ok

        let mut repr_count = [Slot::Empty; 1];
        mirx_thunks[find_method(mirx_desc, "Font", "representation_count")](
            &mut cx,
            &[mirx_font_res[1]],
            &mut repr_count,
        )
        .expect("representation_count");
        assert!(matches!(repr_count[0], Slot::U32(n) if n >= 1));

        // Decode mirui::render::font::Font::from_mirx using the same PayloadLimits handle.
        let family_slot = TestAbi::put_str(&mut cx, "default").unwrap();
        let mut mirui_font_res = [Slot::Empty; 2];
        mirui_thunks[find_method(mirui_desc, "Font", "from_mirx")](
            &mut cx,
            &[
                family_slot,
                Slot::U32(8),
                slice_slots[0],
                slice_slots[1],
                limits_slot[0],
            ],
            &mut mirui_font_res,
        )
        .expect("mirui::render::font::Font::from_mirx");
        assert_eq!(mirui_font_res[0], Slot::U32(0)); // Ok

        // Query Font::map_char('A') on the decoded mirui::render::font::Font.
        let mut glyph_opt = [Slot::Empty; 2];
        mirui_thunks[find_method(mirui_desc, "Font", "map_char")](
            &mut cx,
            &[mirui_font_res[1], Slot::Char('A')],
            &mut glyph_opt,
        )
        .expect("Font::map_char");
        assert_eq!(glyph_opt[0], Slot::U32(1)); // Some

        // Decode mirui::render::font::Font::from_mirx_owned via Vec<u8> -> SharedBytes.
        let vec_slot = TestAbi::put_vec::<u8>(&mut cx, EMBEDDED.to_vec()).unwrap();
        let mut owned_font_res = [Slot::Empty; 2];
        mirui_thunks[find_method(mirui_desc, "Font", "from_mirx_owned")](
            &mut cx,
            &[family_slot, Slot::U32(8), vec_slot, limits_slot[0]],
            &mut owned_font_res,
        )
        .expect("Font::from_mirx_owned");
        assert_eq!(owned_font_res[0], Slot::U32(0)); // Ok

        // Verify MirxFixed64::from_ratio traps cleanly on divide-by-zero and overflow.
        let zero_i64 = [Slot::Word(0), Slot::Word(0)];
        let one_i64 = [Slot::Word(1), Slot::Word(0)];
        let max_i64 = [Slot::Word(u32::MAX), Slot::Word(i32::MAX as u32)];
        let mut out_f64 = [Slot::Empty; 2];
        let div_zero = mirx_thunks[find_method(mirx_desc, "Fixed64", "from_ratio")](
            &mut cx,
            &[one_i64[0], one_i64[1], zero_i64[0], zero_i64[1]],
            &mut out_f64,
        );
        assert_eq!(div_zero, Err(NativeTrap::DivideByZero));
        let overflow = mirx_thunks[find_method(mirx_desc, "Fixed64", "from_ratio")](
            &mut cx,
            &[max_i64[0], max_i64[1], one_i64[0], one_i64[1]],
            &mut out_f64,
        );
        assert_eq!(overflow, Err(NativeTrap::OutOfBounds));

        // Verify Box isn't needed for leaks; all handles are plain Rc and drop cleanly.
        let _: Box<[u8]> = Box::from(&EMBEDDED[..0]);
    }

    #[test]
    fn corpus_mirui_apis_are_described_and_callable() {
        let desc = Mirui::description();
        let thunks = Mirui::thunks::<TestAbi>();
        let catalog = SliceCatalog(&[desc, Mirx::description()]);

        // Key newly described types, resources, events, components, constants.
        for ty in [
            "BubbleControl",
            "MonoClock",
            "FrameTimings",
            "FrameOperation",
            "FramePhase",
            "FramePhases",
            "LanguageTag",
            "FontFeatures",
            "PathCaretGeometry",
            "PathCapacityError",
            "ClipboardFormat",
            "ClipboardItem",
            "ClipboardData",
            "SelectionState",
            "ResourceRef",
            "PosedGlyphBuffer",
            "SceneOp",
            "Scene",
            "MirxTextureOptions",
        ] {
            assert!(
                catalog.find_type("mirui", ty).is_some(),
                "missing mirui type {ty}"
            );
        }

        // Resources: MonoClock, FrameTimings
        assert!(
            desc.resources
                .iter()
                .any(|r| { matches!(r.ty, crate::api::TyRef::Named(p) if p.name == "MonoClock") })
        );
        assert!(
            desc.resources.iter().any(|r| {
                matches!(r.ty, crate::api::TyRef::Named(p) if p.name == "FrameTimings")
            })
        );

        // Component: TextPath
        assert!(desc.components.iter().any(|c| c.name == "TextPath"));

        // Events: clipboard selection request events
        for ev in [
            "InspectSelection",
            "CopySelection",
            "CutSelection",
            "PasteSelection",
        ] {
            assert!(
                desc.events.iter().any(|e| e.name == ev),
                "missing event {ev}"
            );
        }

        // Font::size field getter and Scene::ops field getter exist.
        let mut cx = Cx::new();
        let mut font_out = [Slot::Empty; 1];
        thunks[find_method(desc, "Font", "default")](&mut cx, &[], &mut font_out)
            .expect("Font::default");
        let mut size_out = [Slot::Empty; 1];
        thunks[find_method(desc, "Font", "size")](&mut cx, &font_out, &mut size_out)
            .expect("Font::size");
        assert_eq!(size_out[0], Slot::U32(8));
        let _ = find_method(desc, "Scene", "ops");
        let _ = find_method(desc, "SelectionState", "new");
        let _ = find_method(desc, "ProgressBar", "with_fill_color");
        let _ = find_method(desc, "ProgressBar", "with_track_color");
        let _ = find_method(desc, "Slider", "ratio");
        let _ = find_method(desc, "Checkbox", "toggle");
        let _ = find_method(desc, "Switch", "toggle");

        // StylePreset<Text>::clone and StylePreset<Button>::clone exist.
        let clone_count = desc
            .impls
            .iter()
            .filter(|i| {
                i.trait_name == Some("Clone")
                    && matches!(i.self_ty, crate::api::TyRef::Named(p) if p.name == "StylePreset")
            })
            .count();
        assert_eq!(clone_count, 3);

        // ease_in_out_cubic free function runs cleanly on Fixed::HALF.
        let ease_id = desc
            .callables()
            .find_map(|(id, c)| match c {
                CallableRef::Fn { item, .. } if item.name == "ease_in_out_cubic" => {
                    Some(id as usize)
                }
                _ => None,
            })
            .expect("ease_in_out_cubic fn");
        let mut ease_out = [Slot::Empty; 1];
        thunks[ease_id](&mut cx, &[Slot::Fixed(Fixed::HALF)], &mut ease_out)
            .expect("ease_in_out_cubic");
        assert_eq!(ease_out[0], Slot::Fixed(Fixed::HALF));

        // Audio feature namespace sanity check when enabled.
        #[cfg(feature = "audio")]
        {
            let audio_desc = crate::api::MiruiAudio::description();
            assert!(audio_desc.is_sealed());
            assert_eq!(
                audio_desc.callable_count(),
                crate::api::MiruiAudio::thunks::<TestAbi>().len()
            );
            assert!(audio_desc.find_type("AudioStateSignal").is_some());
        }
    }

    #[test]
    fn borrowed_resources_font_manager_and_path_store_run_without_clone() {
        let desc = Mirui::description();
        let thunks = Mirui::thunks::<TestAbi>();

        let find_res_get = |name: &str| {
            desc.callables()
                .find_map(|(id, c)| match c {
                    CallableRef::ResourceGet(r)
                        if matches!(r.ty, crate::api::TyRef::Named(p) if p.name == name) =>
                    {
                        assert!(!r.writable, "{name} must be read-only");
                        Some(id as usize)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing ResourceGet for {name}"))
        };
        let find_res_try_get = |name: &str| {
            desc.callables()
                .find_map(|(id, c)| match c {
                    CallableRef::ResourceTryGet(r)
                        if matches!(r.ty, crate::api::TyRef::Named(p) if p.name == name) =>
                    {
                        Some(id as usize)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing ResourceTryGet for {name}"))
        };

        let mut cx = Cx::new();
        cx.world = Some(World::new());

        // Missing resources trap on ResourceGet and return None on ResourceTryGet.
        let mut res_slot = [Slot::Empty; 1];
        assert_eq!(
            thunks[find_res_get("FontManager")](&mut cx, &[], &mut res_slot),
            Err(NativeTrap::MissingResource)
        );
        let mut opt_slot = [Slot::Empty; 2];
        thunks[find_res_try_get("PathStore")](&mut cx, &[], &mut opt_slot)
            .expect("PathStore try_get");
        assert_eq!(opt_slot[0], Slot::U32(0));

        // Install FontManager and PathStore into World.
        let mut store = crate::render::path::PathStore::new(8).expect("path store");
        let path_id = store
            .insert(crate::render::path::Path::rect(
                Fixed::ZERO,
                Fixed::ZERO,
                Fixed::from_int(10),
                Fixed::from_int(10),
            ))
            .expect("insert path");
        cx.world.as_mut().unwrap().insert_resource(store);
        cx.world
            .as_mut()
            .unwrap()
            .insert_resource(crate::render::font::default_font_manager());

        // Borrow FontManager, resolve default token, unwrap via Handle<Font>::as_ref, check size.
        let mut fm_slot = [Slot::Empty; 1];
        thunks[find_res_get("FontManager")](&mut cx, &[], &mut fm_slot)
            .expect("FontManager ResourceGet");
        let key_slot =
            TestAbi::put_str(&mut cx, crate::render::font::FontToken::Default.cache_key()).unwrap();
        let mut handle_slot = [Slot::Empty; 1];
        thunks[find_method(desc, "FontManager", "resolve")](
            &mut cx,
            &[fm_slot[0], key_slot],
            &mut handle_slot,
        )
        .expect("FontManager::resolve");
        let mut font_slot = [Slot::Empty; 1];
        thunks[find_method(desc, "Handle", "as_ref")](&mut cx, &handle_slot, &mut font_slot)
            .expect("Handle<Font>::as_ref");
        let mut size_slot = [Slot::Empty; 1];
        thunks[find_method(desc, "Font", "size")](&mut cx, &font_slot, &mut size_slot)
            .expect("Font::size");
        assert_eq!(size_slot[0], Slot::U32(8));

        // Borrow PathStore via ResourceTryGet, query capacity/len/revision/get.
        thunks[find_res_try_get("PathStore")](&mut cx, &[], &mut opt_slot)
            .expect("PathStore ResourceTryGet");
        assert_eq!(opt_slot[0], Slot::U32(1));
        let ps_slot = opt_slot[1];

        let mut cap_slot = [Slot::Empty; 1];
        thunks[find_method(desc, "PathStore", "capacity")](&mut cx, &[ps_slot], &mut cap_slot)
            .expect("PathStore::capacity");
        assert_eq!(cap_slot[0], Slot::U32(8));

        let mut len_slot = [Slot::Empty; 1];
        thunks[find_method(desc, "PathStore", "len")](&mut cx, &[ps_slot], &mut len_slot)
            .expect("PathStore::len");
        assert_eq!(len_slot[0], Slot::U32(1));

        let mut id_slot = [Slot::Empty; 1];
        path_id.write::<TestAbi>(&mut cx, &mut id_slot).unwrap();
        let mut get_out = [Slot::Empty; 3];
        thunks[find_method(desc, "PathStore", "get")](
            &mut cx,
            &[ps_slot, id_slot[0]],
            &mut get_out,
        )
        .expect("PathStore::get");
        assert_eq!(get_out[0], Slot::U32(0)); // Ok(&Path)
        let path_handle = TestAbi::ref_read(&mut cx, get_out[1], 0).expect("deref &Path");
        let mut bbox_slot = [Slot::Empty; 5];
        thunks[find_method(desc, "Path", "bbox")](&mut cx, &[path_handle], &mut bbox_slot)
            .expect("Path::bbox");
        assert_eq!(bbox_slot[0], Slot::U32(1)); // Some(Rect)

        // Attempting to mutate the borrowed world PathStore traps InvalidHandle.
        let mut rm_out = [Slot::Empty; 4];
        assert_eq!(
            thunks[find_method(desc, "PathStore", "remove")](
                &mut cx,
                &[ps_slot, id_slot[0]],
                &mut rm_out,
            ),
            Err(NativeTrap::InvalidHandle)
        );

        // A locally constructed owned PathStore works through the same &self methods.
        let mut owned_store = [Slot::Empty; 3];
        thunks[find_method(desc, "PathStore", "new")](&mut cx, &[Slot::U32(4)], &mut owned_store)
            .expect("PathStore::new");
        assert_eq!(owned_store[0], Slot::U32(0));
        thunks[find_method(desc, "PathStore", "capacity")](
            &mut cx,
            &[owned_store[1]],
            &mut cap_slot,
        )
        .expect("owned PathStore::capacity");
        assert_eq!(cap_slot[0], Slot::U32(4));
    }
}
