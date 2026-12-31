//! Slot codecs for language types and core `mirui` scalars.

use alloc::string::String;

use mirui_schema::api::TyRef;

use super::abi::{ApiType, ApiValue, NativeAbi, NativeTrap};
use crate::ecs::Entity;
use crate::types::{Color, Fixed};

fn bad<A: NativeAbi>(index: usize) -> A::Trap {
    A::trap(NativeTrap::BadSlot(index))
}

macro_rules! scalar {
    ($($t:ty => $ty:expr, $get:ident, $put:ident, |$v:ident| $to:expr, |$w:ident| $from:expr;)*) => {$(
        impl ApiType for $t {
            const TY: TyRef = $ty;
            const SLOTS: usize = 1;
        }
        impl ApiValue for $t {
            #[inline]
            fn read<A: NativeAbi>(
                _cx: &mut A::Cx<'_>,
                slots: &[A::Slot],
                base: usize,
            ) -> Result<Self, A::Trap> {
                let $w = A::$get(slots[0]).ok_or_else(|| bad::<A>(base))?;
                Ok($from)
            }
            #[inline]
            fn write<A: NativeAbi>(
                self,
                _cx: &mut A::Cx<'_>,
                out: &mut [A::Slot],
            ) -> Result<(), A::Trap> {
                let $v = self;
                out[0] = A::$put($to);
                Ok(())
            }
        }
    )*};
}

scalar! {
    bool => TyRef::Bool, get_bool, put_bool, |v| v, |w| w;
    i8 => TyRef::I8, get_i32, put_i32, |v| i32::from(v), |w| w as i8;
    i16 => TyRef::I16, get_i32, put_i32, |v| i32::from(v), |w| w as i16;
    i32 => TyRef::I32, get_i32, put_i32, |v| v, |w| w;
    isize => TyRef::Isize, get_i32, put_i32, |v| v as i32, |w| w as isize;
    u8 => TyRef::U8, get_u32, put_u32, |v| u32::from(v), |w| w as u8;
    u16 => TyRef::U16, get_u32, put_u32, |v| u32::from(v), |w| w as u16;
    u32 => TyRef::U32, get_u32, put_u32, |v| v, |w| w;
    usize => TyRef::Usize, get_u32, put_u32, |v| v as u32, |w| w as usize;
    f32 => TyRef::F32, get_f32, put_f32, |v| v, |w| w;
    char => TyRef::Char, get_char, put_char, |v| v, |w| w;
    Fixed => TyRef::Named(mirui_schema::api::TypePath::new("mirui", "Fixed")), get_fixed, put_fixed, |v| v, |w| w;
    Color => TyRef::Named(mirui_schema::api::TypePath::new("mirui", "Color")), get_color, put_color, |v| v, |w| w;
    Entity => TyRef::Named(mirui_schema::api::TypePath::new("mirui", "Entity")), get_entity, put_entity, |v| v, |w| w;
}

/// `core::num::NonZero*`: one slot holding a value other than zero. Dynamic
/// modules name it as the `core` type, which their prelude defines.
macro_rules! non_zero {
    ($($t:ident => $name:literal;)*) => {$(
        impl ApiType for core::num::$t {
            const TY: TyRef = TyRef::Named(mirui_schema::api::TypePath::new("core", $name));
            const SLOTS: usize = 1;
        }
        impl ApiValue for core::num::$t {
            fn read<A: NativeAbi>(
                _cx: &mut A::Cx<'_>,
                slots: &[A::Slot],
                base: usize,
            ) -> Result<Self, A::Trap> {
                let w = A::get_u32(slots[0]).ok_or_else(|| bad::<A>(base))?;
                Self::new(w.try_into().map_err(|_| bad::<A>(base))?).ok_or_else(|| bad::<A>(base))
            }
            fn write<A: NativeAbi>(
                self,
                _cx: &mut A::Cx<'_>,
                out: &mut [A::Slot],
            ) -> Result<(), A::Trap> {
                out[0] = A::put_u32(u32::from(self.get()));
                Ok(())
            }
        }
    )*};
}

non_zero! {
    NonZeroU8 => "NonZeroU8";
    NonZeroU16 => "NonZeroU16";
    NonZeroU32 => "NonZeroU32";
}

macro_rules! wide {
    ($($t:ty => $ty:ident, |$v:ident| $to:expr, |$w:ident| $from:expr;)*) => {$(
        impl ApiType for $t {
            const TY: TyRef = TyRef::$ty;
            const SLOTS: usize = 2;
        }
        impl ApiValue for $t {
            fn read<A: NativeAbi>(
                _cx: &mut A::Cx<'_>,
                slots: &[A::Slot],
                base: usize,
            ) -> Result<Self, A::Trap> {
                let lo = A::get_word(slots[0]).ok_or_else(|| bad::<A>(base))?;
                let hi = A::get_word(slots[1]).ok_or_else(|| bad::<A>(base + 1))?;
                let $w = (u64::from(hi) << 32) | u64::from(lo);
                Ok($from)
            }
            fn write<A: NativeAbi>(
                self,
                _cx: &mut A::Cx<'_>,
                out: &mut [A::Slot],
            ) -> Result<(), A::Trap> {
                let $v = self;
                let bits: u64 = $to;
                out[0] = A::put_word(bits as u32);
                out[1] = A::put_word((bits >> 32) as u32);
                Ok(())
            }
        }
    )*};
}

wide! {
    u64 => U64, |v| v, |w| w;
    i64 => I64, |v| v as u64, |w| w as i64;
    f64 => F64, |v| v.to_bits(), |w| f64::from_bits(w);
}

impl ApiType for () {
    const TY: TyRef = TyRef::Unit;
    const SLOTS: usize = 0;
}

impl ApiValue for () {
    fn read<A: NativeAbi>(_: &mut A::Cx<'_>, _: &[A::Slot], _: usize) -> Result<Self, A::Trap> {
        Ok(())
    }
    fn write<A: NativeAbi>(self, _: &mut A::Cx<'_>, _: &mut [A::Slot]) -> Result<(), A::Trap> {
        Ok(())
    }
}

impl ApiType for String {
    const TY: TyRef = TyRef::String;
    const SLOTS: usize = 1;
}

impl ApiValue for String {
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        _base: usize,
    ) -> Result<Self, A::Trap> {
        A::get_str(cx, slots[0]).map(String::from)
    }
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        out[0] = A::put_str(cx, &self)?;
        Ok(())
    }
}

/// Owned or `'static` text; crosses the boundary as a string. A native
/// `&'static str` that crossed out through `put_static_str` arrives borrowed;
/// module string literals and dynamic strings arrive owned so they drop
/// cleanly without leaking into static storage.
impl ApiType for alloc::borrow::Cow<'static, str> {
    const TY: TyRef = TyRef::String;
    const SLOTS: usize = 1;
}

impl ApiValue for alloc::borrow::Cow<'static, str> {
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        match A::try_static_str(cx, slots[0]) {
            Some(text) => Ok(alloc::borrow::Cow::Borrowed(text)),
            None => String::read::<A>(cx, slots, base).map(alloc::borrow::Cow::Owned),
        }
    }
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        out[0] = match self {
            alloc::borrow::Cow::Borrowed(text) => A::put_static_str(cx, text)?,
            alloc::borrow::Cow::Owned(text) => A::put_str(cx, &text)?,
        };
        Ok(())
    }
}

impl ApiType for &str {
    const TY: TyRef = TyRef::Str;
    const SLOTS: usize = 1;
}

/// Text that lives as long as the program, such as a `Phrase`'s words: a
/// string literal of the calling code, or a static string that came out
/// of native code before.
impl ApiValue for &'static str {
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        A::get_static_str(cx, slots[0], base)
    }
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        out[0] = A::put_static_str(cx, self)?;
        Ok(())
    }
}

impl<T: ApiType> ApiType for Option<T> {
    const TY: TyRef = TyRef::Option(&T::TY);
    const SLOTS: usize = 1 + T::SLOTS;
}

impl<T: ApiValue> ApiValue for Option<T> {
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        match A::get_u32(slots[0]) {
            Some(0) => Ok(None),
            Some(1) => T::read::<A>(cx, &slots[1..], base + 1).map(Some),
            _ => Err(bad::<A>(base)),
        }
    }
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        match self {
            None => {
                out[0] = A::put_u32(0);
                out[1..].fill(A::Slot::default());
                Ok(())
            }
            Some(v) => {
                out[0] = A::put_u32(1);
                v.write::<A>(cx, &mut out[1..])
            }
        }
    }
}

// A trap ends the native call. Only a successful value crosses the ABI.
// NativeTrap itself has no slot codec, so ordinary Result values keep their tag.
impl<T: ApiType> ApiType for Result<T, NativeTrap> {
    const TY: TyRef = T::TY;
    const SLOTS: usize = T::SLOTS;
}

impl<T: ApiValue> ApiValue for Result<T, NativeTrap> {
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        T::read::<A>(cx, slots, base).map(Ok)
    }

    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        self.map_err(A::trap)?.write::<A>(cx, out)
    }
}

impl<T: ApiType, E: ApiType> ApiType for Result<T, E> {
    const TY: TyRef = TyRef::Result(&T::TY, &E::TY);
    const SLOTS: usize = 1 + if T::SLOTS > E::SLOTS {
        T::SLOTS
    } else {
        E::SLOTS
    };
}

impl<T: ApiValue, E: ApiValue> ApiValue for Result<T, E> {
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        match A::get_u32(slots[0]) {
            Some(0) => T::read::<A>(cx, &slots[1..1 + T::SLOTS], base + 1).map(Ok),
            Some(1) => E::read::<A>(cx, &slots[1..1 + E::SLOTS], base + 1).map(Err),
            _ => Err(bad::<A>(base)),
        }
    }
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        out[1..].fill(A::Slot::default());
        match self {
            Ok(v) => {
                out[0] = A::put_u32(0);
                v.write::<A>(cx, &mut out[1..1 + T::SLOTS])
            }
            Err(e) => {
                out[0] = A::put_u32(1);
                e.write::<A>(cx, &mut out[1..1 + E::SLOTS])
            }
        }
    }
}

/// A vector of the calling code: one slot naming it. An argument copies
/// its elements out; a result becomes a new vector of the calling code.
impl<T: ApiType> ApiType for alloc::vec::Vec<T> {
    const TY: TyRef = TyRef::Vec(&T::TY);
    const SLOTS: usize = 1;
}

impl<T: ApiValue> ApiValue for alloc::vec::Vec<T> {
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        A::get_vec::<T>(cx, slots[0], base)
    }
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        out[0] = A::put_vec::<T>(cx, self)?;
        Ok(())
    }
}

/// Shared owned bytes: crosses the boundary as a `Vec<u8>`.
impl ApiType for crate::core::resource::SharedBytes {
    const TY: TyRef = <alloc::vec::Vec<u8> as ApiType>::TY;
    const SLOTS: usize = 1;
}

impl ApiValue for crate::core::resource::SharedBytes {
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        A::get_vec::<u8>(cx, slots[0], base).map(Self::from)
    }
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        out[0] = A::put_vec::<u8>(cx, self.try_into_vec().unwrap_or_else(|view| view.to_vec()))?;
        Ok(())
    }
}

/// Borrowed or owned elements: `Borrowed` (tag 0) is a slice constant of
/// the calling code, which crosses as its kept static copy (see
/// [`NativeAbi::static_slice`]); `Owned` (tag 1) is a vector of the calling
/// code. A `Borrowed` result crosses back as the constant it came from, or
/// as a new vector when it came from no constant of the calling code.
impl<T: ApiType + Clone> ApiType for alloc::borrow::Cow<'static, [T]> {
    const TY: TyRef = TyRef::Cow(&T::TY);
    const SLOTS: usize = 3;
}

impl<T: ApiValue + Clone + PartialEq + Send + Sync + 'static> ApiValue
    for alloc::borrow::Cow<'static, [T]>
{
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        match A::get_u32(slots[0]) {
            Some(0) => A::static_slice::<T>(cx, &slots[1..3], base + 1).map(Self::Borrowed),
            Some(1) => A::get_vec::<T>(cx, slots[1], base + 1).map(Self::Owned),
            _ => Err(bad::<A>(base)),
        }
    }
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        let items = match self {
            Self::Borrowed(slice) => match A::put_static_slice(cx, slice) {
                Some([reference, len]) => {
                    out[0] = A::put_u32(0);
                    out[1] = reference;
                    out[2] = len;
                    return Ok(());
                }
                None => slice.to_vec(),
            },
            Self::Owned(items) => items,
        };
        out[0] = A::put_u32(1);
        out[1] = A::put_vec::<T>(cx, items)?;
        out[2] = A::Slot::default();
        Ok(())
    }
}

/// A slice literal of the calling code, kept for the life of the program
/// (see [`NativeAbi::static_slice`]).
impl<T: ApiType> ApiType for &'static [T] {
    const TY: TyRef = TyRef::Ref(&TyRef::Slice(&T::TY));
    const SLOTS: usize = 2;
}

impl<T: ApiType, const N: usize> ApiType for [T; N] {
    const TY: TyRef = TyRef::Array(&T::TY, N as u32);
    const SLOTS: usize = N * T::SLOTS;
}

impl<T: ApiValue, const N: usize> ApiValue for [T; N] {
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        let mut error = None;
        let values: [Option<T>; N] = core::array::from_fn(|i| {
            if error.is_some() {
                return None;
            }
            let at = i * T::SLOTS;
            match T::read::<A>(cx, &slots[at..at + T::SLOTS], base + at) {
                Ok(v) => Some(v),
                Err(e) => {
                    error = Some(e);
                    None
                }
            }
        });
        if let Some(e) = error {
            return Err(e);
        }
        Ok(values.map(|v| v.expect("every element decoded")))
    }
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        for (i, v) in self.into_iter().enumerate() {
            let at = i * T::SLOTS;
            v.write::<A>(cx, &mut out[at..at + T::SLOTS])?;
        }
        Ok(())
    }
}

macro_rules! tuple {
    ($(($($n:ident $i:tt),+))*) => {$(
        impl<$($n: ApiType),+> ApiType for ($($n,)+) {
            const TY: TyRef = TyRef::Tuple(&[$($n::TY),+]);
            const SLOTS: usize = 0 $(+ $n::SLOTS)+;
        }
        impl<$($n: ApiValue),+> ApiValue for ($($n,)+) {
            fn read<A: NativeAbi>(
                cx: &mut A::Cx<'_>,
                slots: &[A::Slot],
                base: usize,
            ) -> Result<Self, A::Trap> {
                let mut at = 0;
                Ok(($({
                    let v = $n::read::<A>(cx, &slots[at..at + $n::SLOTS], base + at)?;
                    at += $n::SLOTS;
                    let _ = at;
                    v
                },)+))
            }
            fn write<A: NativeAbi>(
                self,
                cx: &mut A::Cx<'_>,
                out: &mut [A::Slot],
            ) -> Result<(), A::Trap> {
                let mut at = 0;
                $(
                    self.$i.write::<A>(cx, &mut out[at..at + $n::SLOTS])?;
                    at += $n::SLOTS;
                )+
                let _ = at;
                Ok(())
            }
        }
    )*};
}

tuple! {
    (T0 0, T1 1)
    (T0 0, T1 1, T2 2)
    (T0 0, T1 1, T2 2, T3 3)
}

/// `start..end`: the language's own range type (`core::Range<T>`), laid out
/// as its two bounds.
impl<T: ApiType> ApiType for core::ops::Range<T> {
    const TY: TyRef = TyRef::Named(mirui_schema::api::TypePath {
        namespace: "core",
        name: "Range",
        args: &[T::TY],
    });
    const SLOTS: usize = 2 * T::SLOTS;
}

impl<T: ApiValue> ApiValue for core::ops::Range<T> {
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        let (start, end) = <(T, T)>::read::<A>(cx, slots, base)?;
        Ok(start..end)
    }
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        (self.start, self.end).write::<A>(cx, out)
    }
}

impl<T: ApiType, const N: usize> ApiType for crate::core::BoundedVec<T, N> {
    const TY: TyRef = TyRef::BoundedVec(&T::TY, N as u32);
    const SLOTS: usize = 1 + N * T::SLOTS;
}

impl<T: ApiValue, const N: usize> ApiValue for crate::core::BoundedVec<T, N> {
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        let len = A::get_u32(slots[0]).ok_or_else(|| bad::<A>(base))? as usize;
        if len > N {
            return Err(bad::<A>(base));
        }
        let mut out = Self::new();
        for i in 0..len {
            let at = 1 + i * T::SLOTS;
            let value = T::read::<A>(cx, &slots[at..at + T::SLOTS], base + at)?;
            if out.push(value).is_err() {
                return Err(bad::<A>(base));
            }
        }
        Ok(out)
    }
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        out.fill(A::Slot::default());
        out[0] = A::put_u32(self.len() as u32);
        let mut this = self;
        let len = this.len();
        for i in (0..len).rev() {
            let value = this.pop().expect("length checked");
            let at = 1 + i * T::SLOTS;
            value.write::<A>(cx, &mut out[at..at + T::SLOTS])?;
        }
        Ok(())
    }
}

/// A `'static` easing curve: a built-in one crosses as its `EaseId`, a
/// plain scalar that values holding it (a `Tween`, a `Motion`) keep without
/// allocating; any other one as an opaque handle to the descriptor.
impl ApiType for &'static crate::anim::Easing {
    const TY: TyRef = TyRef::Ref(&<crate::anim::Easing as ApiType>::TY);
    const SLOTS: usize = 1;
}

impl ApiValue for &'static crate::anim::Easing {
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        _base: usize,
    ) -> Result<Self, A::Trap> {
        if let Some(id) = A::get_u32(slots[0])
            .and_then(|raw| u8::try_from(raw).ok())
            .and_then(mirui_schema::ease::EaseId::from_u8)
        {
            return Ok(crate::anim::wire_easing(id));
        }
        A::get_handle::<Self>(cx, slots[0])
    }
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        let builtin = mirui_schema::ease::BUILTIN_EASES
            .iter()
            .find(|&&(id, _)| core::ptr::eq(crate::anim::wire_easing(id), self));
        out[0] = match builtin {
            Some(&(id, _)) => A::put_u32(u32::from(id as u8)),
            None => A::put_handle::<Self>(cx, self)?,
        };
        Ok(())
    }
}

impl ApiType for mirui_schema::api::PropMode {
    const TY: TyRef = TyRef::U8;
    const SLOTS: usize = 1;
}

impl ApiValue for mirui_schema::api::PropMode {
    fn read<A: NativeAbi>(
        _cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        A::get_u32(slots[0])
            .and_then(|raw| u8::try_from(raw).ok())
            .and_then(Self::from_u8)
            .ok_or_else(|| bad::<A>(base))
    }
    fn write<A: NativeAbi>(self, _cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        out[0] = A::put_u32(u32::from(self as u8));
        Ok(())
    }
}

/// A wire enum of the schema crate, described through a mirror enum of the
/// same name and variants: typed code names its variants, and a value
/// crosses as the variant index both enums share.
macro_rules! described_wire_enum {
    ($mirror:ident = $wire:ty as $name:literal at $path:literal { $($variant:ident),+ $(,)? }) => {
        #[doc(hidden)]
        #[mirui::native(name = $name, path = $path)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $mirror {
            $($variant),+
        }

        const _: () = {
            type Wire = $wire;
            let mut index = 0u8;
            $(
                assert!($mirror::$variant as u8 == index);
                assert!(Wire::$variant as u8 == index);
                index += 1;
            )+
            assert!(Wire::from_u8(index).is_none());
        };

        impl ApiType for $wire {
            const TY: TyRef = <$mirror as ApiType>::TY;
            const SLOTS: usize = 1;
        }

        impl ApiValue for $wire {
            fn read<A: NativeAbi>(
                _cx: &mut A::Cx<'_>,
                slots: &[A::Slot],
                base: usize,
            ) -> Result<Self, A::Trap> {
                A::get_u32(slots[0])
                    .and_then(|raw| u8::try_from(raw).ok())
                    .and_then(<$wire>::from_u8)
                    .ok_or_else(|| bad::<A>(base))
            }
            fn write<A: NativeAbi>(
                self,
                _cx: &mut A::Cx<'_>,
                out: &mut [A::Slot],
            ) -> Result<(), A::Trap> {
                out[0] = A::put_u32(u32::from(self as u8));
                Ok(())
            }
        }
    };
}

described_wire_enum!(AnimSlotDesc = mirui_schema::anim::AnimSlot as "AnimSlot" at "anim" {
    BgColor, BorderColor, BorderWidth, BorderRadius, TextColor, ButtonNormalColor,
    TranslateX, TranslateY, ScaleX, ScaleY, RotateDeg, Width, Height, MinWidth,
    MaxWidth, MinHeight, MaxHeight, Left, Right, Top, Bottom, RowGap, ColumnGap, FontSize,
    Opacity, OutlineColor, OutlineWidth,
});

described_wire_enum!(PresencePhaseDesc = mirui_schema::anim::PresencePhase as "PresencePhase" at "anim" {
    Enter, Exit,
});

// ---------------------------------------------------------------------------
// Foreign `textflow` value mirrors re-exported by `mirui::text` / `mirui::render::font`
// ---------------------------------------------------------------------------

/// `textflow::shaping::FontId`, re-exported as `mirui::render::font::FontFaceId`
/// and `mirui::text::FontId`.
#[doc(hidden)]
#[mirui::native(name = "FontFaceId", path = "render::font")]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FontFaceIdMirror(u64);

impl From<textflow::shaping::FontId> for FontFaceIdMirror {
    #[inline]
    fn from(value: textflow::shaping::FontId) -> Self {
        Self(value.value())
    }
}

impl From<FontFaceIdMirror> for textflow::shaping::FontId {
    #[inline]
    fn from(value: FontFaceIdMirror) -> Self {
        Self::new(value.0)
    }
}

impl ApiType for textflow::shaping::FontId {
    const TY: TyRef = <FontFaceIdMirror as ApiType>::TY;
    const SLOTS: usize = <FontFaceIdMirror as ApiType>::SLOTS;
}

impl ApiValue for textflow::shaping::FontId {
    #[inline]
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        <FontFaceIdMirror as ApiValue>::read::<A>(cx, slots, base).map(Into::into)
    }
    #[inline]
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        FontFaceIdMirror::from(self).write::<A>(cx, out)
    }
}

#[allow(clippy::new_ret_no_self)]
#[mirui::native]
impl FontFaceIdMirror {
    pub const fn new(value: u64) -> textflow::shaping::FontId {
        textflow::shaping::FontId::new(value)
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

/// `textflow::shaping::GlyphId`, re-exported as `mirui::render::font::GlyphId`
/// and `mirui::text::GlyphId`.
#[doc(hidden)]
#[mirui::native(name = "GlyphId", path = "render::font")]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct GlyphIdMirror(u16);

impl From<textflow::shaping::GlyphId> for GlyphIdMirror {
    #[inline]
    fn from(value: textflow::shaping::GlyphId) -> Self {
        Self(value.value())
    }
}

impl From<GlyphIdMirror> for textflow::shaping::GlyphId {
    #[inline]
    fn from(value: GlyphIdMirror) -> Self {
        Self::new(value.0)
    }
}

impl ApiType for textflow::shaping::GlyphId {
    const TY: TyRef = <GlyphIdMirror as ApiType>::TY;
    const SLOTS: usize = <GlyphIdMirror as ApiType>::SLOTS;
}

impl ApiValue for textflow::shaping::GlyphId {
    #[inline]
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        <GlyphIdMirror as ApiValue>::read::<A>(cx, slots, base).map(Into::into)
    }
    #[inline]
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        GlyphIdMirror::from(self).write::<A>(cx, out)
    }
}

#[allow(clippy::new_ret_no_self)]
#[mirui::native]
impl GlyphIdMirror {
    pub const fn new(value: u16) -> textflow::shaping::GlyphId {
        textflow::shaping::GlyphId::new(value)
    }

    pub const fn value(self) -> u16 {
        self.0
    }
}

/// `textflow::shaping::FlowPoint`, re-exported as `mirui::text::FlowPoint`.
#[doc(hidden)]
#[mirui::native(name = "FlowPoint", path = "text")]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FlowPointMirror {
    pub x: i32,
    pub y: i32,
}

impl From<textflow::shaping::FlowPoint> for FlowPointMirror {
    #[inline]
    fn from(value: textflow::shaping::FlowPoint) -> Self {
        let textflow::shaping::FlowPoint { x, y } = value;
        Self { x, y }
    }
}

impl From<FlowPointMirror> for textflow::shaping::FlowPoint {
    #[inline]
    fn from(value: FlowPointMirror) -> Self {
        let FlowPointMirror { x, y } = value;
        Self { x, y }
    }
}

impl ApiType for textflow::shaping::FlowPoint {
    const TY: TyRef = <FlowPointMirror as ApiType>::TY;
    const SLOTS: usize = <FlowPointMirror as ApiType>::SLOTS;
}

impl ApiValue for textflow::shaping::FlowPoint {
    #[inline]
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        <FlowPointMirror as ApiValue>::read::<A>(cx, slots, base).map(Into::into)
    }
    #[inline]
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        FlowPointMirror::from(self).write::<A>(cx, out)
    }
}

/// `textflow::shaping::TextRange`, re-exported as `mirui::text::TextRange`.
#[doc(hidden)]
#[mirui::native(name = "TextRange", path = "text")]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TextRangeMirror {
    pub start: u32,
    pub end: u32,
}

impl From<textflow::shaping::TextRange> for TextRangeMirror {
    #[inline]
    fn from(value: textflow::shaping::TextRange) -> Self {
        let textflow::shaping::TextRange { start, end } = value;
        Self { start, end }
    }
}

impl From<TextRangeMirror> for textflow::shaping::TextRange {
    #[inline]
    fn from(value: TextRangeMirror) -> Self {
        let TextRangeMirror { start, end } = value;
        Self { start, end }
    }
}

impl ApiType for textflow::shaping::TextRange {
    const TY: TyRef = <TextRangeMirror as ApiType>::TY;
    const SLOTS: usize = <TextRangeMirror as ApiType>::SLOTS;
}

impl ApiValue for textflow::shaping::TextRange {
    #[inline]
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        <TextRangeMirror as ApiValue>::read::<A>(cx, slots, base).map(Into::into)
    }
    #[inline]
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        TextRangeMirror::from(self).write::<A>(cx, out)
    }
}

impl TextRangeMirror {
    const fn into_foreign(self) -> textflow::shaping::TextRange {
        textflow::shaping::TextRange {
            start: self.start,
            end: self.end,
        }
    }
}

#[allow(clippy::new_ret_no_self)]
#[mirui::native]
impl TextRangeMirror {
    pub const fn new(start: u32, end: u32) -> textflow::shaping::TextRange {
        textflow::shaping::TextRange::new(start, end)
    }

    pub const fn len(self) -> u32 {
        self.into_foreign().len()
    }

    pub const fn is_empty(self) -> bool {
        self.into_foreign().is_empty()
    }
}

/// `textflow::shaping::FontFeature`, re-exported as
/// `mirui::ui::widgets::text::FontFeature` and `mirui::text::FontFeature`.
#[doc(hidden)]
#[mirui::native(name = "FontFeature", path = "ui::widgets::text")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FontFeatureMirror {
    pub tag: [u8; 4],
    pub value: u32,
    pub range: textflow::shaping::TextRange,
}

impl From<textflow::shaping::FontFeature> for FontFeatureMirror {
    #[inline]
    fn from(v: textflow::shaping::FontFeature) -> Self {
        let textflow::shaping::FontFeature { tag, value, range } = v;
        Self { tag, value, range }
    }
}

impl From<FontFeatureMirror> for textflow::shaping::FontFeature {
    #[inline]
    fn from(v: FontFeatureMirror) -> Self {
        let FontFeatureMirror { tag, value, range } = v;
        Self { tag, value, range }
    }
}

impl ApiType for textflow::shaping::FontFeature {
    const TY: TyRef = <FontFeatureMirror as ApiType>::TY;
    const SLOTS: usize = <FontFeatureMirror as ApiType>::SLOTS;
}

impl ApiValue for textflow::shaping::FontFeature {
    #[inline]
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        <FontFeatureMirror as ApiValue>::read::<A>(cx, slots, base).map(Into::into)
    }
    #[inline]
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        FontFeatureMirror::from(self).write::<A>(cx, out)
    }
}

impl FontFeatureMirror {
    const fn into_foreign(self) -> textflow::shaping::FontFeature {
        textflow::shaping::FontFeature {
            tag: self.tag,
            value: self.value,
            range: self.range,
        }
    }
}

#[allow(clippy::new_ret_no_self)]
#[mirui::native]
impl FontFeatureMirror {
    pub const fn new(tag: [u8; 4], value: u32) -> textflow::shaping::FontFeature {
        textflow::shaping::FontFeature::new(tag, value)
    }

    pub const fn with_range(
        self,
        range: textflow::shaping::TextRange,
    ) -> textflow::shaping::FontFeature {
        self.into_foreign().with_range(range)
    }
}

/// `textflow::shaping::PositionedGlyph`, re-exported as `mirui::text::PositionedGlyph`.
#[doc(hidden)]
#[mirui::native(name = "PositionedGlyph", path = "text")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PositionedGlyphMirror {
    glyph_id: textflow::shaping::GlyphId,
    pub cluster: textflow::shaping::TextRange,
    pub origin: textflow::shaping::FlowPoint,
    pub advance: textflow::shaping::FlowPoint,
    pub offset: textflow::shaping::FlowPoint,
    pub bidi_level: u8,
}

impl From<textflow::shaping::PositionedGlyph> for PositionedGlyphMirror {
    #[inline]
    fn from(value: textflow::shaping::PositionedGlyph) -> Self {
        Self {
            glyph_id: value.glyph_id(),
            cluster: value.cluster,
            origin: value.origin,
            advance: value.advance,
            offset: value.offset,
            bidi_level: value.bidi_level,
        }
    }
}

impl From<PositionedGlyphMirror> for textflow::shaping::PositionedGlyph {
    #[inline]
    fn from(value: PositionedGlyphMirror) -> Self {
        let mut glyph = Self::new(value.glyph_id, value.origin)
            .with_cluster(value.cluster)
            .with_advance(value.advance)
            .with_offset(value.offset);
        glyph.bidi_level = value.bidi_level;
        glyph
    }
}

impl ApiType for textflow::shaping::PositionedGlyph {
    const TY: TyRef = <PositionedGlyphMirror as ApiType>::TY;
    const SLOTS: usize = <PositionedGlyphMirror as ApiType>::SLOTS;
}

impl ApiValue for textflow::shaping::PositionedGlyph {
    #[inline]
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        <PositionedGlyphMirror as ApiValue>::read::<A>(cx, slots, base).map(Into::into)
    }
    #[inline]
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        PositionedGlyphMirror::from(self).write::<A>(cx, out)
    }
}

impl PositionedGlyphMirror {
    const fn into_foreign(self) -> textflow::shaping::PositionedGlyph {
        let mut glyph = textflow::shaping::PositionedGlyph::new(self.glyph_id, self.origin)
            .with_cluster(self.cluster)
            .with_advance(self.advance)
            .with_offset(self.offset);
        glyph.bidi_level = self.bidi_level;
        glyph
    }
}

#[allow(clippy::new_ret_no_self)]
#[mirui::native]
impl PositionedGlyphMirror {
    pub const fn new(
        glyph_id: textflow::shaping::GlyphId,
        origin: textflow::shaping::FlowPoint,
    ) -> textflow::shaping::PositionedGlyph {
        textflow::shaping::PositionedGlyph::new(glyph_id, origin)
    }

    pub const fn glyph_id(self) -> textflow::shaping::GlyphId {
        self.glyph_id
    }

    pub const fn with_cluster(
        self,
        cluster: textflow::shaping::TextRange,
    ) -> textflow::shaping::PositionedGlyph {
        self.into_foreign().with_cluster(cluster)
    }

    pub const fn with_advance(
        self,
        advance: textflow::shaping::FlowPoint,
    ) -> textflow::shaping::PositionedGlyph {
        self.into_foreign().with_advance(advance)
    }

    pub const fn with_offset(
        self,
        offset: textflow::shaping::FlowPoint,
    ) -> textflow::shaping::PositionedGlyph {
        self.into_foreign().with_offset(offset)
    }
}

/// `textflow::placement::GlyphFrame`, re-exported as `mirui::text::GlyphFrame`.
#[doc(hidden)]
#[mirui::native(name = "GlyphFrame", path = "text")]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GlyphFrameMirror {
    pub local_origin: textflow::shaping::FlowPoint,
    pub unit_tangent: textflow::shaping::FlowPoint,
}

impl From<textflow::placement::GlyphFrame> for GlyphFrameMirror {
    #[inline]
    fn from(value: textflow::placement::GlyphFrame) -> Self {
        let textflow::placement::GlyphFrame {
            local_origin,
            unit_tangent,
        } = value;
        Self {
            local_origin,
            unit_tangent,
        }
    }
}

impl From<GlyphFrameMirror> for textflow::placement::GlyphFrame {
    #[inline]
    fn from(value: GlyphFrameMirror) -> Self {
        let GlyphFrameMirror {
            local_origin,
            unit_tangent,
        } = value;
        Self {
            local_origin,
            unit_tangent,
        }
    }
}

impl ApiType for textflow::placement::GlyphFrame {
    const TY: TyRef = <GlyphFrameMirror as ApiType>::TY;
    const SLOTS: usize = <GlyphFrameMirror as ApiType>::SLOTS;
}

impl ApiValue for textflow::placement::GlyphFrame {
    #[inline]
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        <GlyphFrameMirror as ApiValue>::read::<A>(cx, slots, base).map(Into::into)
    }
    #[inline]
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        GlyphFrameMirror::from(self).write::<A>(cx, out)
    }
}

/// Widget-builder step for `font_stack:` in `ui!` composes.
#[doc(hidden)]
#[mirui::native(path = "__macro_support::widget")]
pub fn font_stack(
    world: &mut crate::ecs::World,
    entity: Entity,
    stack: impl Into<crate::render::font::FontStack>,
) {
    if let Some(style) = world.get_mut::<crate::ui::Style>(entity) {
        style.set_font_stack(stack);
    }
}
