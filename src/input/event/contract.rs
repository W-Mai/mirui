//! Typed event identity, source capabilities, options, and callback results.

use core::marker::PhantomData;

use crate::ecs::{Component, Entity, World};

use super::BubbleControl;

mod sealed {
    pub trait Route {}
    pub trait Source {}
    pub trait EntitySourceFor<W> {}
    pub trait Result<R> {}
}

/// A payload's routing, installation source, and selector options.
pub trait Event: Sized + 'static {
    type Route: EventRoute;
    type Source: EventSource<Self::Route>;
    type Options: EventOptions;

    const EVENT: EventKey<Self> = EventKey::new();

    /// How a gesture payload matches its options against the recognizer's
    /// tap count; `None` for every other event. Only gesture payloads
    /// install on [`EntityBubble`], so a VM handler installs there only
    /// when this is set.
    #[doc(hidden)]
    const __GESTURE: Option<fn(Self::Options, u8) -> bool> = None;

    /// Whether installing a listener for this event automatically marks the
    /// target entity as a [`HitTarget`](crate::ui::HitTarget).
    #[doc(hidden)]
    const __HIT_TARGET: bool = false;
}

/// The callback decision required by an event route.
///
/// Route implementations are supplied by the library. Notifications require
/// `()`; consumable routes require a [`BubbleControl`] decision. Direct requests retain their declared return type.
pub trait EventRoute: sealed::Route + 'static {
    type Decision;
    #[doc(hidden)]
    type Scope<'world>;
    #[doc(hidden)]
    fn discard(_world: &mut World, _decision: Self::Decision) {}
}

/// A consumable event routed from a target through its ancestors.
pub struct EntityBubble;
/// A direct, non-consumable notification from a widget.
pub struct EntityNotification;
/// A direct layout notification emitted by the framework.
pub struct LayoutNotification;
/// A non-consumable input fact delivered only to its original node.
pub struct InputNotification;
#[doc(hidden)]
pub struct Initialization;
/// A synchronous, single-provider request that constructs a widget subtree.
pub struct WidgetConstruction;
/// A direct, single-provider request with a typed return value.
pub struct EntityRequest<D: 'static>(PhantomData<fn() -> D>);
/// A direct capability request that could not be completed.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestError {
    Unsupported,
    Ambiguous,
    Unavailable,
    Busy,
    Rejected,
    Command(crate::ecs::CommandError),
}
/// Input handled by the focus/scroll route before reaching App listeners.
pub struct InputFallback;
/// A non-consumable App lifecycle notification.
pub struct AppNotification;

macro_rules! routes {
    ($($route:ty => $decision:ty),+ $(,)?) => {
        $(
            impl sealed::Route for $route {}
            impl EventRoute for $route {
                type Decision = $decision;
                type Scope<'world> = ();
            }
        )+
    };
}

routes!(
    EntityBubble => BubbleControl,
    EntityNotification => (),
    LayoutNotification => (),
    InputNotification => (),
    Initialization => (),
    InputFallback => BubbleControl,
    AppNotification => (),
);

impl sealed::Route for WidgetConstruction {}
impl EventRoute for WidgetConstruction {
    type Decision = Option<Entity>;
    type Scope<'world> = crate::ui::UiScope<'world>;
    fn discard(world: &mut World, decision: Self::Decision) {
        if let Some(entity) = decision {
            crate::ui::despawn_subtree(world, entity);
        }
    }
}

/// A route accepted by an entity event installer.
#[doc(hidden)]
pub trait EntityRoute: EventRoute {}
impl EntityRoute for EntityBubble {}
impl EntityRoute for EntityNotification {}
impl EntityRoute for LayoutNotification {}
impl EntityRoute for InputNotification {}
impl EntityRoute for Initialization {}
impl EntityRoute for WidgetConstruction {}
impl<D: 'static> sealed::Route for EntityRequest<D> {}
impl<D: 'static> EventRoute for EntityRequest<D> {
    type Decision = D;
    type Scope<'world> = ();
}
impl<D: 'static> EntityRoute for EntityRequest<D> {}
impl EntityRoute for InputFallback {}

/// A route accepted by an App event installer.
#[doc(hidden)]
pub trait AppRoute: EventRoute {}
impl AppRoute for InputFallback {}
impl AppRoute for AppNotification {}

/// A source that can produce events on `R`.
///
/// Only library-defined source/route pairs implement this capability.
pub trait EventSource<R: EventRoute>: sealed::Source + 'static {
    /// Install a VM-supplied handler for `E` on `entity`, as a native
    /// `on E { .. }` would; `false` where native code cannot install one.
    #[doc(hidden)]
    fn __install_handler<E: Event<Route = R, Source = Self>>(
        _world: &mut World,
        _entity: Entity,
        _key: EventKey<E>,
        _handler: crate::api::EventHandler,
    ) -> bool {
        false
    }
}

/// Native `on E` installs a unit-option notification listener (see
/// `EntityInstallRoute` for `EntityNotification`, `LayoutNotification`, and
/// `InputNotification`).
fn install_notification_handler<E>(
    world: &mut World,
    entity: Entity,
    key: EventKey<E>,
    handler: crate::api::EventHandler,
) -> bool
where
    E: Event,
    E::Route: EntityRoute<Decision = ()>,
    (): EventResult<E::Route>,
    E::Source: EntityEventSource,
{
    if core::any::TypeId::of::<E::Options>() != core::any::TypeId::of::<()>() {
        return false;
    }
    let run = handler.run;
    let callback = key.__bind_world_commands::<super::callback::NodeContext, _>(
        handler.name,
        handler.capacity,
        move |world, event, target, commands| {
            run(world, target, event, commands);
        },
    );
    super::runtime::install_listener(
        world,
        entity,
        super::listeners::ListenerSelector::new(key, |_, _| true),
        callback,
    )
    .is_ok()
}

/// Native `on E` installs a unit-option consumable input listener (see
/// `EntityInstallRoute` for `InputFallback`, e.g. `Key` and `TextCommitted`).
/// The handler's `bool` becomes the [`BubbleControl`] decision (`true`
/// prevents fallback propagation; `false` allows it).
fn install_input_fallback_handler<E>(
    world: &mut World,
    entity: Entity,
    key: EventKey<E>,
    handler: crate::api::EventHandler,
) -> bool
where
    E: Event<Route = InputFallback>,
    E::Source: EntityEventSource,
{
    if core::any::TypeId::of::<E::Options>() != core::any::TypeId::of::<()>() {
        return false;
    }
    let run = handler.run;
    let callback = key.__bind_world_commands::<super::callback::NodeContext, _>(
        handler.name,
        handler.capacity,
        move |world, event, target, commands| run(world, target, event, commands),
    );
    super::runtime::install_listener(
        world,
        entity,
        super::listeners::ListenerSelector::new(key, |_, _| true),
        callback,
    )
    .is_ok()
}

/// Native `on E` installs a bubbling event only for a gesture payload
/// (`EntityInstallRoute for EntityBubble`), as a listener matching the
/// key's options; the listener makes `entity` a hit target. The handler's
/// `bool` becomes the decision a native `bool` result gives.
impl EventSource<EntityBubble> for EntitySource {
    fn __install_handler<E: Event<Route = EntityBubble, Source = Self>>(
        world: &mut World,
        entity: Entity,
        key: EventKey<E>,
        handler: crate::api::EventHandler,
    ) -> bool {
        let Some(matches) = E::__GESTURE else {
            return false;
        };
        let run = handler.run;
        let callback = key.__bind_world_commands::<super::callback::NodeContext, _>(
            handler.name,
            handler.capacity,
            move |world, event, target, commands| run(world, target, event, commands),
        );
        super::runtime::install_listener(
            world,
            entity,
            super::listeners::ListenerSelector::__gesture(key, matches),
            callback,
        )
        .is_ok()
    }
}

macro_rules! notification_sources {
    ($($source:ty $(, $param:ident: $bound:path)?;)+) => {$(
        impl$(<$param: $bound>)? EventSource<EntityNotification> for $source {
            fn __install_handler<E: Event<Route = EntityNotification, Source = Self>>(
                world: &mut World,
                entity: Entity,
                key: EventKey<E>,
                handler: crate::api::EventHandler,
            ) -> bool {
                install_notification_handler::<E>(world, entity, key, handler)
            }
        }
    )+};
}

/// Gestures attached to entity nodes.
pub struct EntitySource;
/// Node geometry produced by layout, independent of widget kind or input state.
pub struct LayoutSource;
/// Scroll notifications from nodes with a scroll offset.
pub struct ScrollSource;
/// Focused keyboard input with an App fallback.
pub struct InputSource;
/// App notifications or input with only an App listener.
pub struct AppSource;
/// Events associated with the widget component `W`.
pub struct WidgetSource<W: Component>(PhantomData<fn() -> W>);

impl sealed::Source for EntitySource {}
impl sealed::Source for LayoutSource {}
impl sealed::Source for ScrollSource {}
impl sealed::Source for InputSource {}
impl sealed::Source for AppSource {}
impl<W: Component> sealed::Source for WidgetSource<W> {}

notification_sources! {
    EntitySource;
    ScrollSource;
    WidgetSource<W>, W: Component;
}
impl EventSource<Initialization> for EntitySource {}
impl<D: 'static> EventSource<EntityRequest<D>> for EntitySource {}
impl EventSource<LayoutNotification> for LayoutSource {
    fn __install_handler<E: Event<Route = LayoutNotification, Source = Self>>(
        world: &mut World,
        entity: Entity,
        key: EventKey<E>,
        handler: crate::api::EventHandler,
    ) -> bool {
        install_notification_handler::<E>(world, entity, key, handler)
    }
}
impl EventSource<InputFallback> for InputSource {
    fn __install_handler<E: Event<Route = InputFallback, Source = Self>>(
        world: &mut World,
        entity: Entity,
        key: EventKey<E>,
        handler: crate::api::EventHandler,
    ) -> bool {
        install_input_fallback_handler::<E>(world, entity, key, handler)
    }
}
impl EventSource<InputNotification> for InputSource {
    fn __install_handler<E: Event<Route = InputNotification, Source = Self>>(
        world: &mut World,
        entity: Entity,
        key: EventKey<E>,
        handler: crate::api::EventHandler,
    ) -> bool {
        install_notification_handler::<E>(world, entity, key, handler)
    }
}
impl EventSource<InputFallback> for AppSource {}
impl EventSource<AppNotification> for AppSource {}
impl<W: Component> EventSource<WidgetConstruction> for WidgetSource<W> {
    fn __install_handler<E: Event<Route = WidgetConstruction, Source = Self>>(
        world: &mut World,
        entity: Entity,
        key: EventKey<E>,
        handler: crate::api::EventHandler,
    ) -> bool {
        let Some(construct) = handler.construct else {
            return false;
        };
        let callback = key.__bind_world_decision::<super::callback::NodeContext>(
            handler.name,
            move |world, event, target| construct(world, target, event),
        );
        super::runtime::install_provider(world, entity, callback).is_ok()
    }
}
impl<W: Component, D: 'static> EventSource<EntityRequest<D>> for WidgetSource<W> {}

/// A source checked against an entity's installed components.
#[doc(hidden)]
pub trait EntityEventSource: sealed::Source {
    #[doc(hidden)]
    fn present(world: &World, entity: Entity) -> bool;

    #[doc(hidden)]
    fn component_kind() -> Option<core::any::TypeId> {
        None
    }
}
impl EntityEventSource for EntitySource {
    fn present(_world: &World, _entity: Entity) -> bool {
        true
    }
}
impl EntityEventSource for LayoutSource {
    fn present(world: &World, entity: Entity) -> bool {
        world.has::<crate::ui::Widget>(entity)
    }
}
impl EntityEventSource for ScrollSource {
    fn present(world: &World, entity: Entity) -> bool {
        world.has::<super::scroll::ScrollOffset>(entity)
    }
}
impl EntityEventSource for InputSource {
    fn present(_world: &World, _entity: Entity) -> bool {
        true
    }
}
impl<W: Component> EntityEventSource for WidgetSource<W> {
    fn present(world: &World, entity: Entity) -> bool {
        world.get::<W>(entity).is_some()
    }

    fn component_kind() -> Option<core::any::TypeId> {
        Some(core::any::TypeId::of::<W>())
    }
}

/// A source accepted by a typed widget installer for component `W`.
#[doc(hidden)]
pub trait EntitySourceFor<W: Component>: EntityEventSource + sealed::EntitySourceFor<W> {}
impl<W: Component> sealed::EntitySourceFor<W> for EntitySource {}
impl<W: Component> sealed::EntitySourceFor<W> for LayoutSource {}
impl<W: Component> sealed::EntitySourceFor<W> for ScrollSource {}
impl<W: Component> sealed::EntitySourceFor<W> for InputSource {}
impl<W: Component> sealed::EntitySourceFor<W> for WidgetSource<W> {}
impl<W: Component> EntitySourceFor<W> for EntitySource {}
impl<W: Component> EntitySourceFor<W> for LayoutSource {}
impl<W: Component> EntitySourceFor<W> for ScrollSource {}
impl<W: Component> EntitySourceFor<W> for InputSource {}
impl<W: Component> EntitySourceFor<W> for WidgetSource<W> {}

/// A source accepted by an App event installer.
#[doc(hidden)]
pub trait AppEventSource: sealed::Source {}
impl AppEventSource for InputSource {}
impl AppEventSource for AppSource {}

/// Installation-time options with a typed argument list and explicit errors.
pub trait EventOptions: Copy + 'static {
    type Arguments;
    type Error: core::fmt::Debug;

    const DEFAULT: Self;

    fn from_arguments(arguments: Self::Arguments) -> Result<Self, Self::Error>;
}

impl EventOptions for () {
    type Arguments = ();
    type Error = core::convert::Infallible;

    const DEFAULT: Self = ();

    fn from_arguments((): ()) -> Result<Self, Self::Error> {
        Ok(())
    }
}

/// An event selector containing only its options, not a payload or callback.
pub struct EventKey<E: Event> {
    options: E::Options,
    payload: PhantomData<fn() -> E>,
}

impl<E: Event> Copy for EventKey<E> {}

impl<E: Event> Clone for EventKey<E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E: Event> Default for EventKey<E> {
    fn default() -> Self {
        Self::new()
    }
}

impl<E: Event> EventKey<E> {
    pub const fn new() -> Self {
        Self {
            options: E::Options::DEFAULT,
            payload: PhantomData,
        }
    }

    /// A key with already validated options.
    #[doc(hidden)]
    pub const fn __from_options(options: E::Options) -> Self {
        Self {
            options,
            payload: PhantomData,
        }
    }

    pub const fn options(&self) -> E::Options {
        self.options
    }

    /// Validate selector arguments without narrowing casts or hidden storage.
    pub fn configure(
        self,
        arguments: <E::Options as EventOptions>::Arguments,
    ) -> Result<Self, <E::Options as EventOptions>::Error> {
        Ok(Self {
            options: E::Options::from_arguments(arguments)?,
            payload: PhantomData,
        })
    }
}

/// A callback result permitted by route `R`.
///
/// Notifications accept only `()`. Consumable events accept `()`, `bool`,
/// or [`BubbleControl`]; `()` and `true` stop propagation. `EntityRequest<D>` accepts exactly `D`.
pub trait EventResult<R: EventRoute>: sealed::Result<R> {
    fn into_decision(self) -> R::Decision;
}

impl<D: 'static> sealed::Result<EntityRequest<D>> for D {}
impl<D: 'static> EventResult<EntityRequest<D>> for D {
    fn into_decision(self) -> D {
        self
    }
}

macro_rules! consumable_results {
    ($($route:ty),+ $(,)?) => {
        $(
            impl sealed::Result<$route> for () {}
            impl EventResult<$route> for () {
                fn into_decision(self) -> BubbleControl {
                    BubbleControl::Prevent
                }
            }

            impl sealed::Result<$route> for bool {}
            impl EventResult<$route> for bool {
                fn into_decision(self) -> BubbleControl {
                    if self { BubbleControl::Prevent } else { BubbleControl::Allow }
                }
            }

            impl sealed::Result<$route> for BubbleControl {}
            impl EventResult<$route> for BubbleControl {
                fn into_decision(self) -> BubbleControl {
                    self
                }
            }
        )+
    };
}

consumable_results!(EntityBubble, InputFallback);

impl sealed::Result<WidgetConstruction> for Entity {}
impl EventResult<WidgetConstruction> for Entity {
    fn into_decision(self) -> Option<Entity> {
        Some(self)
    }
}

macro_rules! notification_results {
    ($($route:ty),+ $(,)?) => {
        $(
            impl sealed::Result<$route> for () {}
            impl EventResult<$route> for () {
                fn into_decision(self) {}
            }
        )+
    };
}

notification_results!(
    InputNotification,
    EntityNotification,
    LayoutNotification,
    AppNotification,
    Initialization
);

macro_rules! widget_events {
    (
        $widget:ty;
        $($(#[$variant_attribute:meta])* $kind:ident as $native:literal
            $({ $($(#[$field_attribute:meta])* $field:ident: $ty:ty),+ $(,)? })?
        ),+ $(,)?
    ) => {
        $(
            $crate::input::event::contract::widget_events!(
                @payload
                $(#[$variant_attribute])*
                $kind $native $({ $($(#[$field_attribute])* $field: $ty),+ })?
            );

            impl $crate::input::event::contract::Event for $kind {
                type Route = $crate::input::event::contract::EntityNotification;
                type Source = $crate::input::event::contract::WidgetSource<$widget>;
                type Options = ();
            }
        )+

        impl $crate::api::ApiEventHost for $widget {
            const NAME: &'static str = stringify!($widget);
        }

        impl $widget {
            $(
                #[allow(non_upper_case_globals)]
                pub const $kind: $crate::input::event::contract::EventKey<$kind> =
                    <$kind as $crate::input::event::contract::Event>::EVENT;
            )+
        }
    };
    (@payload $(#[$attribute:meta])* $kind:ident $native:literal { $($(#[$field_attribute:meta])* $field:ident: $ty:ty),+ }) => {
        $(#[$attribute])*
        #[mirui::native(event, name = $native)]
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $kind {
            $($(#[$field_attribute])* pub $field: $ty),+
        }
    };
    (@payload $(#[$attribute:meta])* $kind:ident $native:literal) => {
        $(#[$attribute])*
        #[mirui::native(event, name = $native)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $kind;
    };
}

pub(crate) use widget_events;

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    struct Notice;
    impl Event for Notice {
        type Route = AppNotification;
        type Source = AppSource;
        type Options = ();
    }

    #[derive(Clone, Copy)]
    struct Options(u8);

    impl EventOptions for Options {
        type Arguments = u32;
        type Error = ();
        const DEFAULT: Self = Self(1);

        fn from_arguments(count: u32) -> Result<Self, Self::Error> {
            match u8::try_from(count) {
                Ok(count) if count != 0 => Ok(Self(count)),
                _ => Err(()),
            }
        }
    }

    struct Configured;
    impl Event for Configured {
        type Route = EntityBubble;
        type Source = EntitySource;
        type Options = Options;
    }

    #[test]
    fn selectors_only_store_validated_options_without_owning_the_payload() {
        fn requires_copy<T: Copy>(_: T) {}
        requires_copy(Notice::EVENT);
        requires_copy(Configured::EVENT);
        assert_eq!(size_of::<EventKey<Notice>>(), 0);
        assert_eq!(size_of::<EventKey<Configured>>(), size_of::<Options>());
        assert_eq!(Configured::EVENT.options().0, 1);
        assert_eq!(Configured::EVENT.configure(255).unwrap().options().0, 255);
        for invalid in [0, 256, u32::MAX] {
            assert!(Configured::EVENT.configure(invalid).is_err());
        }
    }

    #[test]
    fn result_policy_follows_the_route() {
        assert_eq!(
            <() as EventResult<EntityBubble>>::into_decision(()),
            BubbleControl::Prevent
        );
        assert_eq!(
            <bool as EventResult<InputFallback>>::into_decision(false),
            BubbleControl::Allow
        );
        assert_eq!(
            <bool as EventResult<EntityBubble>>::into_decision(true),
            BubbleControl::Prevent
        );
        assert_eq!(
            <BubbleControl as EventResult<InputFallback>>::into_decision(BubbleControl::Allow),
            BubbleControl::Allow
        );
        <() as EventResult<EntityNotification>>::into_decision(());
        <() as EventResult<AppNotification>>::into_decision(());
    }

    #[test]
    fn install_handler_supports_input_notification_events() {
        use alloc::rc::Rc;
        use core::cell::Cell;

        struct InputPing(u32);
        impl Event for InputPing {
            type Route = InputNotification;
            type Source = InputSource;
            type Options = ();
        }

        let mut world = World::new();
        let entity = world.spawn_empty();
        let seen = Rc::new(Cell::new(0u32));
        let seen_cb = Rc::clone(&seen);
        let handler = crate::api::EventHandler {
            name: "test::InputPing",
            capacity: None,
            run: Rc::new(move |_world, target, event, _commands| {
                assert_eq!(target, entity);
                let ping = event.downcast_ref::<InputPing>().expect("InputPing");
                seen_cb.set(ping.0);
                true
            }),
            construct: None,
        };
        assert!(
            <InputSource as EventSource<InputNotification>>::__install_handler(
                &mut world,
                entity,
                InputPing::EVENT,
                handler,
            )
        );
        super::super::runtime::input_notice(&mut world, entity, &InputPing(42)).unwrap();
        assert_eq!(seen.get(), 42);
    }
}
