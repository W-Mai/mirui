//! The methods of [`PaintCtx`] that module code calls.
//!
//! A paint call lends its context to module code as a handle valid for that
//! call alone, so a receiver is reached through [`NativeAbi::with_paint`]
//! rather than decoded: the context borrows the frame and cannot be stored.
//! The methods are described by hand for that reason; each matches the
//! native method of the same name.

use crate::api::{
    __check_slots, ApiType, ApiValue, Caps, FnDesc, ImplDesc, NativeAbi, NativeFragment, ParamDesc,
    Receiver, Thunk, TyRef,
};
use crate::types::{Fixed, Point, Rect, Transform};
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
    __check_slots::<A>(1, args.len())?;
    __check_slots::<A>(T::SLOTS, out.len())?;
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
        __check_slots::<A>(1, args.len())?;
        __check_slots::<A>(1, out.len())?;
        A::with_paint(cx, args[0], |ctx| ctx.request_frame())?;
        out[0] = args[0];
        Ok(())
    }

    fn set_background_handled<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        __check_slots::<A>(2, args.len())?;
        __check_slots::<A>(1, out.len())?;
        let handled = bool::read::<A>(cx, &args[1..2], 1)?;
        A::with_paint(cx, args[0], |ctx| ctx.set_background_handled(handled))?;
        out[0] = args[0];
        Ok(())
    }
}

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
        ],
    };

    fn thunks<A: NativeAbi>() -> &'static [Thunk<A>] {
        const {
            &[
                Self::rect::<A> as Thunk<A>,
                Self::clip::<A>,
                Self::transform::<A>,
                Self::quad::<A>,
                Self::state::<A>,
                Self::output_scale::<A>,
                Self::background_handled::<A>,
                Self::request_frame::<A>,
                Self::set_background_handled::<A>,
            ]
        }
    }
}
