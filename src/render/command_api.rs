//! [`DrawCommand`] as typed code builds it.
//!
//! A command borrows its path, paint and dash pattern, so it is described by
//! hand: an enum of the same variants, fields and field names, whose
//! borrowed fields are references into the calling code's memory, read for
//! the length of the draw ([`with_command`]). `GlyphRun`, `PosedGlyphRun`
//! and `Blit` are not described ([`UNDESCRIBED`]): their glyphs, fonts and
//! textures have no form in typed code yet. A variant's slot tag is its
//! index in the description, not in the native enum.
//!
//! Reading a command allocates nothing, except for what has no fixed size:
//! a dash pattern of a constant crosses as the runtime's kept copy of it,
//! any other as a copy on the stack, on the heap only past
//! [`DASH_INLINE`] entries; a gradient's stops cross as a gradient's stops
//! do anywhere ([`Paint`]'s `ApiValue`).

use alloc::rc::Rc;
use alloc::vec::Vec;

use crate::api::{
    ApiType, ApiValue, Derives, FieldDesc, ImplDesc, NativeAbi, NativeFragment, NativeTrap, Shape,
    Thunk, TyRef, TypeDesc, TypeKind, TypePath, VariantDesc,
};
use crate::render::path::Path;
use crate::render::raster::FillRule;
use crate::types::{Color, Fixed, Opa, Point, Rect, Transform};

use super::{DrawCommand, LineCap, LineJoin, Paint};

/// The native variants typed code cannot build, and why: the compiler
/// names them when code uses one.
pub const UNDESCRIBED: &[(&str, &str)] = &[
    (
        "GlyphRun",
        "shaped glyphs and fonts have no form in typed code; draw text with a `Text` widget",
    ),
    (
        "PosedGlyphRun",
        "posed glyphs and fonts have no form in typed code; draw text along a path with a `Text` widget and `TextPath`",
    ),
    (
        "Blit",
        "textures have no form in typed code; show an image with an `Image` widget",
    ),
];

/// Dash entries read onto the stack; a longer pattern that is not a
/// constant is copied to the heap for the draw.
pub const DASH_INLINE: usize = 16;

const PATH: TyRef = TyRef::Ref(&<Path as ApiType>::TY);
const PAINT: TyRef = TyRef::Ref(&<Paint as ApiType>::TY);
const DASH: TyRef = TyRef::Ref(&TyRef::Slice(&<Fixed as ApiType>::TY));
/// Slots of a reference to a sized value, and of a slice's reference and
/// length.
const REF_SLOTS: usize = 1;
const SLICE_SLOTS: usize = 2;

const fn field(name: &'static str, ty: TyRef) -> FieldDesc {
    FieldDesc::new(name, ty)
}

const fn variant(name: &'static str, index: i64, fields: &'static [FieldDesc]) -> VariantDesc {
    VariantDesc {
        name,
        discriminant: index,
        shape: if fields.is_empty() {
            Shape::Unit
        } else {
            Shape::Named
        },
        fields,
    }
}

const RECT: TyRef = <Rect as ApiType>::TY;
const TRANSFORM: TyRef = <Transform as ApiType>::TY;
const QUAD: TyRef = <Option<[Point; 4]> as ApiType>::TY;
const COLOR: TyRef = <Color as ApiType>::TY;
const FIXED: TyRef = <Fixed as ApiType>::TY;
const OPA: TyRef = <Opa as ApiType>::TY;
const POINT: TyRef = <Point as ApiType>::TY;
const FILL_RULE: TyRef = <FillRule as ApiType>::TY;
const LINE_CAP: TyRef = <LineCap as ApiType>::TY;
const LINE_JOIN: TyRef = <LineJoin as ApiType>::TY;

const VARIANTS: &[VariantDesc] = &[
    variant(
        "Fill",
        0,
        &[
            field("area", RECT),
            field("transform", TRANSFORM),
            field("quad", QUAD),
            field("color", COLOR),
            field("radius", FIXED),
            field("opa", OPA),
        ],
    ),
    variant(
        "Border",
        1,
        &[
            field("area", RECT),
            field("transform", TRANSFORM),
            field("quad", QUAD),
            field("color", COLOR),
            field("width", FIXED),
            field("radius", FIXED),
            field("opa", OPA),
        ],
    ),
    variant(
        "Line",
        2,
        &[
            field("p1", POINT),
            field("p2", POINT),
            field("transform", TRANSFORM),
            field("color", COLOR),
            field("width", FIXED),
            field("opa", OPA),
        ],
    ),
    variant(
        "Arc",
        3,
        &[
            field("center", POINT),
            field("transform", TRANSFORM),
            field("radius", FIXED),
            field("start_angle", FIXED),
            field("end_angle", FIXED),
            field("color", COLOR),
            field("width", FIXED),
            field("opa", OPA),
        ],
    ),
    variant(
        "FillPath",
        4,
        &[
            field("path", PATH),
            field("transform", TRANSFORM),
            field("paint", PAINT),
            field("opa", OPA),
            field("fill_rule", FILL_RULE),
        ],
    ),
    variant(
        "StrokePath",
        5,
        &[
            field("path", PATH),
            field("transform", TRANSFORM),
            field("paint", PAINT),
            field("width", FIXED),
            field("opa", OPA),
            field("line_cap", LINE_CAP),
            field("line_join", LINE_JOIN),
            field("miter_limit", FIXED),
            field("dash", DASH),
        ],
    ),
    variant(
        "PushClip",
        6,
        &[
            field("path", PATH),
            field("transform", TRANSFORM),
            field("fill_rule", FILL_RULE),
        ],
    ),
    variant("PopClip", 7, &[]),
    variant(
        "ApplyBlur",
        8,
        &[field("alpha", FIXED), field("region", RECT)],
    ),
];

const fn slots<T: ApiType>() -> usize {
    T::SLOTS
}

/// Payload slots of each variant, in [`VARIANTS`] order.
const PAYLOAD: [usize; 9] = [
    slots::<Rect>()
        + slots::<Transform>()
        + slots::<Option<[Point; 4]>>()
        + slots::<Color>()
        + slots::<Fixed>()
        + slots::<Opa>(),
    slots::<Rect>()
        + slots::<Transform>()
        + slots::<Option<[Point; 4]>>()
        + slots::<Color>()
        + 2 * slots::<Fixed>()
        + slots::<Opa>(),
    2 * slots::<Point>()
        + slots::<Transform>()
        + slots::<Color>()
        + slots::<Fixed>()
        + slots::<Opa>(),
    slots::<Point>()
        + slots::<Transform>()
        + 4 * slots::<Fixed>()
        + slots::<Color>()
        + slots::<Opa>(),
    REF_SLOTS + slots::<Transform>() + REF_SLOTS + slots::<Opa>() + slots::<FillRule>(),
    REF_SLOTS
        + slots::<Transform>()
        + REF_SLOTS
        + 2 * slots::<Fixed>()
        + slots::<Opa>()
        + slots::<LineCap>()
        + slots::<LineJoin>()
        + SLICE_SLOTS,
    REF_SLOTS + slots::<Transform>() + slots::<FillRule>(),
    0,
    slots::<Fixed>() + slots::<Rect>(),
];

impl ApiType for DrawCommand<'_> {
    const TY: TyRef = TyRef::Named(TypePath::new("mirui", "DrawCommand"));
    const SLOTS: usize = 1 + crate::api::__private::max_slots(&PAYLOAD);
}

#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __native_type_DrawCommand(());

impl NativeFragment for __native_type_DrawCommand {
    type Desc = TypeDesc;
    const DESC: TypeDesc = TypeDesc {
        name: "DrawCommand",
        generics: &[],
        kind: TypeKind::Enum { variants: VARIANTS },
        // The native command is `Clone + Copy`; typed code copies it.
        derives: Derives::COPY,
    };
}

impl<A: NativeAbi> crate::api::__private::NativeThunks<A> for __native_type_DrawCommand {
    const THUNKS: &'static [Thunk<A>] = &[];
}

#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __native_derived_DrawCommand(());

impl NativeFragment for __native_derived_DrawCommand {
    type Desc = &'static [ImplDesc];
    const DESC: &'static [ImplDesc] = &[];
}

impl<A: NativeAbi> crate::api::__private::NativeThunks<A> for __native_derived_DrawCommand {
    const THUNKS: &'static [Thunk<A>] = &[];
}

/// The largest value a reference field of a command refers to.
const REFERRED_MAX: usize = 32;
const _: () = assert!(<Paint as ApiType>::SLOTS <= REFERRED_MAX);

/// Reads a command's fields in order.
struct Fields<'s, A: NativeAbi> {
    slots: &'s [A::Slot],
    at: usize,
    base: usize,
}

impl<A: NativeAbi> Fields<'_, A> {
    fn bad(&self) -> A::Trap {
        A::trap(NativeTrap::BadSlot(self.base + self.at))
    }

    fn take(&mut self, n: usize) -> Result<(&[A::Slot], usize), A::Trap> {
        let at = self.at;
        let slots = self.slots.get(at..at + n).ok_or_else(|| self.bad())?;
        self.at += n;
        Ok((slots, self.base + at))
    }

    fn value<T: ApiValue>(&mut self, cx: &mut A::Cx<'_>) -> Result<T, A::Trap> {
        let (slots, base) = self.take(T::SLOTS)?;
        T::read::<A>(cx, slots, base)
    }

    /// A `&Path`: the reference to the slot holding the path's handle.
    fn path(&mut self, cx: &mut A::Cx<'_>) -> Result<Rc<Path>, A::Trap> {
        let (slots, _) = self.take(REF_SLOTS)?;
        let handle = A::ref_read(cx, slots[0], 0)?;
        A::share_handle::<Path>(cx, handle)
    }

    /// A `&Paint`: the reference to the paint's slots.
    fn paint(&mut self, cx: &mut A::Cx<'_>) -> Result<Paint, A::Trap> {
        let (slots, base) = self.take(REF_SLOTS)?;
        let n = <Paint as ApiType>::SLOTS;
        let mut value = [A::Slot::default(); REFERRED_MAX];
        for (k, slot) in (0u32..).zip(&mut value[..n]) {
            *slot = A::ref_read(cx, slots[0], k)?;
        }
        Paint::read::<A>(cx, &value[..n], base)
    }

    /// A `&[Fixed]`: a constant's kept copy, or the entries copied into
    /// `inline`, or onto `heap` past [`DASH_INLINE`] of them.
    fn dash<'d>(
        &mut self,
        cx: &mut A::Cx<'_>,
        inline: &'d mut [Fixed; DASH_INLINE],
        heap: &'d mut Vec<Fixed>,
    ) -> Result<&'d [Fixed], A::Trap> {
        let (slots, base) = self.take(SLICE_SLOTS)?;
        if let Ok(kept) = A::static_slice::<Fixed>(cx, slots, base) {
            return Ok(kept);
        }
        let len = A::get_u32(slots[1]).ok_or_else(|| A::trap(NativeTrap::BadSlot(base + 1)))?;
        let len = len as usize;
        if len > DASH_INLINE {
            *heap = crate::api::__private::read_slice::<A, Fixed>(cx, slots, base)?;
            let heap: &'d Vec<Fixed> = heap;
            return Ok(heap);
        }
        for (k, entry) in (0u32..).zip(&mut inline[..len]) {
            let slot = A::ref_read(cx, slots[0], k)?;
            *entry = Fixed::read::<A>(cx, &[slot], base)?;
        }
        let inline: &'d [Fixed; DASH_INLINE] = inline;
        Ok(&inline[..len])
    }
}

/// Read the command in `slots` (its tag, then the variant's fields) and
/// run `f` on it; the paths, paints and dash patterns its references name
/// are read for the call.
pub(crate) fn with_command<A: NativeAbi, R>(
    cx: &mut A::Cx<'_>,
    slots: &[A::Slot],
    base: usize,
    f: impl FnOnce(&mut A::Cx<'_>, &DrawCommand<'_>) -> Result<R, A::Trap>,
) -> Result<R, A::Trap> {
    let mut r = Fields::<A> { slots, at: 1, base };
    let tag = slots.first().and_then(|&tag| A::get_u32(tag));
    let command = match tag {
        Some(0) => DrawCommand::Fill {
            area: r.value(cx)?,
            transform: r.value(cx)?,
            quad: r.value(cx)?,
            color: r.value(cx)?,
            radius: r.value(cx)?,
            opa: r.value(cx)?,
        },
        Some(1) => DrawCommand::Border {
            area: r.value(cx)?,
            transform: r.value(cx)?,
            quad: r.value(cx)?,
            color: r.value(cx)?,
            width: r.value(cx)?,
            radius: r.value(cx)?,
            opa: r.value(cx)?,
        },
        Some(2) => DrawCommand::Line {
            p1: r.value(cx)?,
            p2: r.value(cx)?,
            transform: r.value(cx)?,
            color: r.value(cx)?,
            width: r.value(cx)?,
            opa: r.value(cx)?,
        },
        Some(3) => DrawCommand::Arc {
            center: r.value(cx)?,
            transform: r.value(cx)?,
            radius: r.value(cx)?,
            start_angle: r.value(cx)?,
            end_angle: r.value(cx)?,
            color: r.value(cx)?,
            width: r.value(cx)?,
            opa: r.value(cx)?,
        },
        Some(4) => {
            let path = r.path(cx)?;
            let transform = r.value(cx)?;
            let paint = r.paint(cx)?;
            let command = DrawCommand::FillPath {
                path: &path,
                transform,
                paint: &paint,
                opa: r.value(cx)?,
                fill_rule: r.value(cx)?,
            };
            return f(cx, &command);
        }
        Some(5) => {
            let path = r.path(cx)?;
            let transform = r.value(cx)?;
            let paint = r.paint(cx)?;
            let width = r.value(cx)?;
            let opa = r.value(cx)?;
            let line_cap = r.value(cx)?;
            let line_join = r.value(cx)?;
            let miter_limit = r.value(cx)?;
            let mut inline = [Fixed::ZERO; DASH_INLINE];
            let mut heap = Vec::new();
            let dash = r.dash(cx, &mut inline, &mut heap)?;
            let command = DrawCommand::StrokePath {
                path: &path,
                transform,
                paint: &paint,
                width,
                opa,
                line_cap,
                line_join,
                miter_limit,
                dash,
            };
            return f(cx, &command);
        }
        Some(6) => {
            let path = r.path(cx)?;
            let command = DrawCommand::PushClip {
                path: &path,
                transform: r.value(cx)?,
                fill_rule: r.value(cx)?,
            };
            return f(cx, &command);
        }
        Some(7) => DrawCommand::PopClip,
        Some(8) => DrawCommand::ApplyBlur {
            alpha: r.value(cx)?,
            region: r.value(cx)?,
        },
        _ => return Err(A::trap(NativeTrap::BadSlot(base))),
    };
    f(cx, &command)
}
