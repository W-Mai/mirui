//! Route and option descriptions derived from an event's `Event` impl.

use mirui_schema::api::{EventSourceDesc, ParamDesc, RouteKind, TyRef};

use super::__check_slots;
use super::abi::{ApiType, ApiValue, NativeAbi, NativeTrap};
use crate::ecs::Entity;
use crate::input::event::contract::{
    AppNotification, AppSource, EntityBubble, EntityNotification, EntityRequest, EntitySource,
    Event, EventKey, EventOptions, EventSource, Initialization, InputFallback, InputNotification,
    InputSource, LayoutNotification, LayoutSource, ScrollSource, WidgetConstruction, WidgetSource,
};
use crate::input::event::gesture::TapOptions;

/// The description of an event route: its kind and what a handler returns.
pub trait ApiRoute {
    const KIND: RouteKind;
    const RESULT: TyRef;
}

macro_rules! routes {
    ($($route:ty => $kind:ident, $result:expr;)*) => {$(
        impl ApiRoute for $route {
            const KIND: RouteKind = RouteKind::$kind;
            const RESULT: TyRef = $result;
        }
    )*};
}

routes! {
    EntityNotification => Notification, TyRef::Unit;
    EntityBubble => Bubble, TyRef::Bool;
    LayoutNotification => Layout, TyRef::Unit;
    InputNotification => Input, TyRef::Unit;
    AppNotification => App, TyRef::Unit;
    WidgetConstruction => WidgetConstruction, <crate::ecs::Entity as ApiType>::TY;
    InputFallback => InputFallback, TyRef::Bool;
    Initialization => Initialization, TyRef::Unit;
}

impl<D: ApiType + 'static> ApiRoute for EntityRequest<D> {
    const KIND: RouteKind = RouteKind::Request;
    const RESULT: TyRef = D::TY;
}

/// The description of an event source: the hosts a handler is written on.
pub trait ApiEventSource {
    const SOURCE: EventSourceDesc;
}

/// The widget or widget component a `WidgetSource` names.
pub trait ApiEventHost {
    const NAME: &'static str;
}

impl ApiEventSource for EntitySource {
    const SOURCE: EventSourceDesc = EventSourceDesc::Entity;
}
impl ApiEventSource for LayoutSource {
    const SOURCE: EventSourceDesc = EventSourceDesc::Layout;
}
impl ApiEventSource for ScrollSource {
    const SOURCE: EventSourceDesc = EventSourceDesc::Scroll;
}
impl ApiEventSource for InputSource {
    const SOURCE: EventSourceDesc = EventSourceDesc::Input;
}
impl ApiEventSource for AppSource {
    const SOURCE: EventSourceDesc = EventSourceDesc::App;
}
impl<W: ApiEventHost + crate::ecs::Component> ApiEventSource for WidgetSource<W> {
    const SOURCE: EventSourceDesc = EventSourceDesc::Widget(W::NAME);
}

/// The installation arguments of an event's options, e.g. `count` in `Tap(2)`.
pub trait ApiEventOptions: EventOptions {
    const PARAMS: &'static [ParamDesc];
    /// The slots the arguments take in a binding call.
    const SLOTS: usize;

    /// Read the arguments from `args` and build the options as a native
    /// `.configure(..)` does, keeping its error.
    #[doc(hidden)]
    fn __configure<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
    ) -> Result<Result<Self, Self::Error>, A::Trap>;
}

impl ApiEventOptions for () {
    const PARAMS: &'static [ParamDesc] = &[];
    const SLOTS: usize = 0;

    fn __configure<A: NativeAbi>(
        _cx: &mut A::Cx<'_>,
        _args: &[A::Slot],
    ) -> Result<Result<Self, Self::Error>, A::Trap> {
        Ok(Ok(()))
    }
}

impl ApiEventOptions for TapOptions {
    const PARAMS: &'static [ParamDesc] = &[ParamDesc {
        name: "count",
        ty: TyRef::U32,
    }];
    const SLOTS: usize = 1;

    fn __configure<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
    ) -> Result<Result<Self, Self::Error>, A::Trap> {
        let count = <u32 as ApiValue>::read::<A>(cx, args, 1)?;
        Ok(Self::from_arguments((count,)))
    }
}

/// The binding callable of a described event (`CallableRef::EventBind`).
///
/// `args` is the entity, followed by the option arguments when the binding
/// wrote them (`on Tap(2)`); without them the event's default options apply,
/// as for a native `on Tap`. Options that fail validation skip the binding
/// with the warning native code logs. The handler installs as a native
/// `on E` would; an event native code cannot install traps `Unsupported`.
#[doc(hidden)]
pub fn bind_event<E, A>(cx: &mut A::Cx<'_>, args: &[A::Slot]) -> Result<(), A::Trap>
where
    E: Event,
    E::Options: ApiEventOptions,
    A: NativeAbi,
{
    let slots = <E::Options as ApiEventOptions>::SLOTS;
    let key = if args.len() == 1 || slots == 0 {
        __check_slots!(A, args => 1);
        EventKey::<E>::new()
    } else {
        __check_slots!(A, args => 1 + slots);
        match <E::Options as ApiEventOptions>::__configure::<A>(cx, &args[1..])? {
            Ok(options) => EventKey::__from_options(options),
            Err(error) => {
                crate::warn!(
                    target: "mirui::event::install",
                    "skipping event binding: {:?}",
                    error,
                );
                return Ok(());
            }
        }
    };
    let entity = <Entity as ApiValue>::read::<A>(cx, &args[..1], 0)?;
    let handler = A::event_handler(cx)?;
    let world = A::world_mut(cx)?;
    if <E::Source as EventSource<E::Route>>::__install_handler::<E>(world, entity, key, handler) {
        Ok(())
    } else {
        Err(A::trap(NativeTrap::Unsupported))
    }
}
