//! Route and option descriptions derived from an event's `Event` impl.

use mirui_schema::api::{ParamDesc, RouteKind, TyRef};

use super::abi::ApiType;
use crate::input::event::contract::{
    AppNotification, EntityBubble, EntityNotification, EntityRequest, Initialization,
    InputFallback, InputNotification, LayoutNotification, WidgetConstruction,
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

/// The installation arguments of an event's options, e.g. `count` in `Tap(2)`.
pub trait ApiEventOptions {
    const PARAMS: &'static [ParamDesc];
}

impl ApiEventOptions for () {
    const PARAMS: &'static [ParamDesc] = &[];
}

impl ApiEventOptions for TapOptions {
    const PARAMS: &'static [ParamDesc] = &[ParamDesc {
        name: "count",
        ty: TyRef::U32,
    }];
}
