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
