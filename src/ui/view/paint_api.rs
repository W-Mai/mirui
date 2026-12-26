//! The methods of [`PaintCtx`] that module code calls.
//!
//! A paint call lends its context to module code as a handle valid for that
//! call alone, so a receiver is reached through [`NativeAbi::with_paint`]
//! rather than decoded: the context borrows the frame and cannot be stored.
//! The methods are described by hand for that reason; each matches the
//! native method of the same name. `poll_draw` is not described
//! ([`UNDESCRIBED`]): it serves a command whose resource may still be
//! loading, and no command typed code builds has one.

/// The methods of [`PaintCtx`] left out of the description, with what typed
/// code does instead; the compiler names it in its error.
pub const UNDESCRIBED: &[(&str, &str)] = &[(
    "poll_draw",
    "every command typed code builds is ready when drawn; draw it with `draw`",
)];

use crate::api::{
    __check_slots, ApiType, ApiValue, Caps, FnDesc, ImplDesc, NativeAbi, NativeFragment, ParamDesc,
    Receiver, Thunk, TyRef,
};
use crate::render::command::{DrawCommand, with_command};
use crate::render::path::Path;
use crate::render::raster::FillRule;
use crate::types::{Fixed, Point, Rect, Transform};
use crate::ui::Style;
use crate::ui::theme::WidgetState;

use super::PaintCtx;

const fn method(
    name: &'static str,
    receiver: Receiver,
    params: &'static [ParamDesc],
    ret: TyRef,
) -> FnDesc {
    FnDesc {
        name,
        receiver,
        params,
        ret,
        caps: Caps::PURE,
        is_const: false,
        erased: &[],
    }
}

/// A `&self` method returning a value: one argument slot, the handle.
fn getter<A: NativeAbi, T: ApiValue>(
    cx: &mut A::Cx<'_>,
    args: &[A::Slot],
    out: &mut [A::Slot],
    get: impl FnOnce(&PaintCtx<'_>) -> T,
) -> Result<(), A::Trap> {
    __check_slots!(A, args => 1, out => T::SLOTS);
    let value = A::with_paint(cx, args[0], |ctx| get(ctx))?;
    value.write::<A>(cx, out)
}

#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __native_impl_PaintCtx(());

#[allow(non_snake_case)]
impl __native_impl_PaintCtx {
    fn rect<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        getter::<A, Rect>(cx, args, out, |ctx| ctx.rect())
    }

    fn padding_rect<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        getter::<A, Rect>(cx, args, out, |ctx| ctx.padding_rect())
    }

    fn content_rect<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        getter::<A, Rect>(cx, args, out, |ctx| ctx.content_rect())
    }

    fn inner_radius<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        getter::<A, Fixed>(cx, args, out, |ctx| ctx.inner_radius())
    }

    fn quad_for<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        let rect_slots = <Rect as ApiType>::SLOTS;
        __check_slots!(A, args => 1 + rect_slots, out => <Option<[Point; 4]> as ApiType>::SLOTS);
        let rect = Rect::read::<A>(cx, &args[1..1 + rect_slots], 1)?;
        let value = A::with_paint(cx, args[0], |ctx| ctx.quad_for(rect))?;
        value.write::<A>(cx, out)
    }

    fn clip<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        getter::<A, Rect>(cx, args, out, |ctx| ctx.clip())
    }

    fn transform<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        getter::<A, Transform>(cx, args, out, |ctx| ctx.transform())
    }

    fn quad<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        getter::<A, Option<[Point; 4]>>(cx, args, out, |ctx| ctx.quad())
    }

    fn state<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        getter::<A, WidgetState>(cx, args, out, |ctx| ctx.state())
    }

    fn output_scale<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        getter::<A, Fixed>(cx, args, out, |ctx| ctx.output_scale())
    }

    fn background_handled<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        getter::<A, bool>(cx, args, out, |ctx| ctx.background_handled())
    }

    fn request_frame<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        __check_slots!(A, args => 1, out => 1);
        A::with_paint(cx, args[0], |ctx| ctx.request_frame())?;
        out[0] = args[0];
        Ok(())
    }

    fn set_background_handled<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        __check_slots!(A, args => 2, out => 1);
        let handled = bool::read::<A>(cx, &args[1..2], 1)?;
        A::with_paint(cx, args[0], |ctx| ctx.set_background_handled(handled))?;
        out[0] = args[0];
        Ok(())
    }

    /// The painted widget's `Style`, read where it lives, not copied.
    fn style<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        __check_slots!(A, args => 1, out => 1);
        out[0] = A::paint_style(cx, args[0])?;
        Ok(())
    }

    fn draw<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        __check_slots!(A, args => 1 + COMMAND_SLOTS, out => 1);
        with_command::<A, _>(cx, &args[1..], 1, |cx, command| {
            A::with_paint(cx, args[0], |ctx| ctx.draw(command))
        })?;
        out[0] = args[0];
        Ok(())
    }

    fn draw_clipped<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        let rect = <Rect as ApiType>::SLOTS;
        __check_slots!(A, args => 1 + COMMAND_SLOTS + rect, out => 1);
        let at = 1 + COMMAND_SLOTS;
        let clip = Rect::read::<A>(cx, &args[at..at + rect], at)?;
        with_command::<A, _>(cx, &args[1..at], 1, |cx, command| {
            A::with_paint(cx, args[0], |ctx| ctx.draw_clipped(command, clip))
        })?;
        out[0] = args[0];
        Ok(())
    }

    /// The body runs with the clip scope's context lent under the same
    /// handle.
    fn with_clip_path<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        let transform = <Transform as ApiType>::SLOTS;
        let fill_rule = <FillRule as ApiType>::SLOTS;
        __check_slots!(A, args => 2 + transform + fill_rule + CALLABLE_SLOTS, out => 1);
        let path = A::share_handle::<Path>(cx, args[1])?;
        let mut at = 2;
        let tf = Transform::read::<A>(cx, &args[at..at + transform], at)?;
        at += transform;
        let rule = FillRule::read::<A>(cx, &args[at..at + fill_rule], at)?;
        at += fill_rule;
        let callable = &args[at..at + CALLABLE_SLOTS];
        A::with_paint_body(cx, args[0], callable, |ctx, body| {
            ctx.with_clip_path(&path, tf, rule, |inner| body(inner));
        })?;
        out[0] = args[0];
        Ok(())
    }
}

/// Slots of a closure argument: its function and its environment.
const CALLABLE_SLOTS: usize = 2;
/// Slots of a [`DrawCommand`] argument, which crosses as its value.
const COMMAND_SLOTS: usize = <DrawCommand<'static> as ApiType>::SLOTS;
const COMMAND: TyRef = TyRef::Ref(&<DrawCommand<'static> as ApiType>::TY);
const STYLE: TyRef = TyRef::Ref(&<Style as ApiType>::TY);
const PAINT_CTX_MUT: TyRef = TyRef::RefMut(&self_ty());

const fn self_ty() -> TyRef {
    <PaintCtx<'static> as ApiType>::TY
}

impl NativeFragment for __native_impl_PaintCtx {
    type Desc = ImplDesc;
    const DESC: ImplDesc = ImplDesc {
        self_ty: self_ty(),
        trait_name: None,
        consts: &[],
        fns: &[
            method("rect", Receiver::Ref, &[], <Rect as ApiType>::TY),
            method("padding_rect", Receiver::Ref, &[], <Rect as ApiType>::TY),
            method("content_rect", Receiver::Ref, &[], <Rect as ApiType>::TY),
            method("inner_radius", Receiver::Ref, &[], <Fixed as ApiType>::TY),
            method(
                "quad_for",
                Receiver::Ref,
                &[ParamDesc {
                    name: "rect",
                    ty: <Rect as ApiType>::TY,
                }],
                <Option<[Point; 4]> as ApiType>::TY,
            ),
            method("clip", Receiver::Ref, &[], <Rect as ApiType>::TY),
            method("transform", Receiver::Ref, &[], <Transform as ApiType>::TY),
            method(
                "quad",
                Receiver::Ref,
                &[],
                <Option<[Point; 4]> as ApiType>::TY,
            ),
            method("state", Receiver::Ref, &[], <WidgetState as ApiType>::TY),
            method("output_scale", Receiver::Ref, &[], <Fixed as ApiType>::TY),
            method(
                "background_handled",
                Receiver::Ref,
                &[],
                <bool as ApiType>::TY,
            ),
            method("request_frame", Receiver::RefMut, &[], <() as ApiType>::TY),
            method(
                "set_background_handled",
                Receiver::RefMut,
                &[ParamDesc {
                    name: "handled",
                    ty: <bool as ApiType>::TY,
                }],
                <() as ApiType>::TY,
            ),
            method("style", Receiver::Ref, &[], STYLE),
            method(
                "draw",
                Receiver::RefMut,
                &[ParamDesc {
                    name: "command",
                    ty: COMMAND,
                }],
                <() as ApiType>::TY,
            ),
            method(
                "draw_clipped",
                Receiver::RefMut,
                &[
                    ParamDesc {
                        name: "command",
                        ty: COMMAND,
                    },
                    ParamDesc {
                        name: "clip",
                        ty: <Rect as ApiType>::TY,
                    },
                ],
                <() as ApiType>::TY,
            ),
            method(
                "with_clip_path",
                Receiver::RefMut,
                &[
                    ParamDesc {
                        name: "path",
                        ty: TyRef::Ref(&<Path as ApiType>::TY),
                    },
                    ParamDesc {
                        name: "transform",
                        ty: <Transform as ApiType>::TY,
                    },
                    ParamDesc {
                        name: "fill_rule",
                        ty: <FillRule as ApiType>::TY,
                    },
                    ParamDesc {
                        name: "body",
                        ty: TyRef::Closure(&[PAINT_CTX_MUT], &TyRef::Unit),
                    },
                ],
                <() as ApiType>::TY,
            ),
        ],
    };
}

impl<A: NativeAbi> crate::api::__private::NativeThunks<A> for __native_impl_PaintCtx {
    const THUNKS: &'static [Thunk<A>] = &[
        Self::rect::<A> as Thunk<A>,
        Self::padding_rect::<A>,
        Self::content_rect::<A>,
        Self::inner_radius::<A>,
        Self::quad_for::<A>,
        Self::clip::<A>,
        Self::transform::<A>,
        Self::quad::<A>,
        Self::state::<A>,
        Self::output_scale::<A>,
        Self::background_handled::<A>,
        Self::request_frame::<A>,
        Self::set_background_handled::<A>,
        Self::style::<A>,
        Self::draw::<A>,
        Self::draw_clipped::<A>,
        Self::with_clip_path::<A>,
    ];
}
