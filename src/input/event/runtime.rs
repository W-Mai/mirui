//! App-owned event installation, structural preparation, and dispatch.

use alloc::rc::Rc;
use core::any::{TypeId, type_name};
use core::cell::Cell;
use core::mem::{align_of, size_of};

use crate::ecs::world::WorldId;
use crate::ecs::{CommandError, Entity, World};
use crate::types::Fixed;
use crate::ui::view::ViewRegistry;

use super::binding::EntityInstallRoute;
use super::callback::{AppContext, CallbackContext, EventCallback};
use super::capacity::{EventCapacity, EventCapacityError, EventLimits};
use super::contract::{
    AppEventSource, AppNotification, AppRoute, EntityBubble, EntityEventSource, EntityNotification,
    Event, EventKey, EventRoute,
};
use super::drag_drop::{
    ActiveDrag, DragEnter, DragLeave, DragOver, DropEmitter, DropEventKind, Dropped,
};
use super::emission::{
    enqueue_app_notice, flush_notifications_with, has_business_storage,
    prepare_runtime_notifications,
};
use super::focus::{FocusChanged, FocusObserver};
use super::hover::{HoverChanged, HoverObservers};
use super::input::{InputEvent, Key, Magnify, Rotary, SpatialInputPayload, Wheel};
use super::layout::{SizeChanged, SizeObservers};
use super::listeners::{
    BorrowedEvent, EventListeners, InputBranch, ListenerCapacity, ListenerDecision, ListenerError,
    ListenerSelector, ListenerTarget, SpatialInvoker,
};
use super::notification::{NotificationError, NotificationFlushError};
use super::press::{PressCancelReason, PressCancelled, PressObserver, Pressed, Released};
use super::scroll::{ScrollChanged, ScrollEnded, ScrollStarted, notification::ScrollObservers};

#[derive(Clone, Copy, PartialEq, Eq)]
struct PreparedRuntimeState {
    world_revision: u64,
    view_plan_ptr: usize,
    view_registration: u64,
    view_attach_ready: bool,
    listener_revision: u64,
}

struct EventRuntime {
    owner: WorldId,
    listeners: EventListeners,
    limits: EventLimits,
    sizes: SizeObservers,
    focus: FocusObserver,
    hover: HoverObservers,
    press: PressObserver,
    scroll: ScrollObservers,
    drop_events: DropEmitter,
    view_raw_pointer_mask: Cell<u8>,
    prepared_state: Cell<Option<PreparedRuntimeState>>,
}

impl EventRuntime {
    fn check_owner(&self, world: &World) -> Result<(), ListenerError> {
        if self.owner != world.id() {
            return Err(ListenerError::ForeignOwner);
        }
        Ok(())
    }

    fn current_prepared_state(&self, world: &World) -> PreparedRuntimeState {
        let (view_plan_ptr, view_registration, view_attach_ready) = world
            .resource::<ViewRegistry>()
            .map_or((0, 0, false), ViewRegistry::input_attach_version);
        PreparedRuntimeState {
            world_revision: world.membership_revision(),
            view_plan_ptr,
            view_registration,
            view_attach_ready,
            listener_revision: self.listeners.revision(),
        }
    }

    fn prepare_cached(&self, world: &World) -> Result<(), ListenerError> {
        self.check_owner(world)?;
        self.listeners.check_idle()?;
        let current = self.current_prepared_state(world);
        if self.prepared_state.get() == Some(current) {
            return Ok(());
        }
        self.prepare(world, 0)
    }

    fn prepare(&self, world: &World, additional: usize) -> Result<(), ListenerError> {
        self.check_owner(world)?;
        let listeners = self
            .listeners
            .listener_count(world)?
            .checked_add(additional)
            .ok_or(ListenerError::SizeOverflow)?;
        let live = world.live_entity_count();
        let mut view_raw_pointer_mask = 0_u8;
        let typed_inputs = match world.resource::<ViewRegistry>() {
            Some(registry) => {
                registry
                    .input_bindings()
                    .try_fold(0_usize, |count, (filter, inputs)| {
                        let inputs = inputs.try_borrow().map_err(|_| ListenerError::Busy)?;
                        let super::view_input::InputState::Ready(inputs) = &*inputs else {
                            return Ok(count);
                        };
                        let matches = filter.map_or(live, |kind| world.component_count(kind));
                        if matches > 0 {
                            view_raw_pointer_mask |= inputs.raw_pointer_mask;
                        }
                        inputs
                            .max_dispatch
                            .checked_mul(matches)
                            .and_then(|additional| count.checked_add(additional))
                            .ok_or(ListenerError::SizeOverflow)
                    })?
            }
            None => 0,
        };
        self.view_raw_pointer_mask.set(view_raw_pointer_mask);
        let snapshot_steps = listeners
            .checked_add(typed_inputs)
            .ok_or(ListenerError::SizeOverflow)?;
        self.listeners.reserve(ListenerCapacity {
            listeners,
            snapshot_steps,
        })?;
        if additional == 0 {
            self.prepared_state
                .set(Some(self.current_prepared_state(world)));
        } else {
            self.prepared_state.set(None);
        }
        Ok(())
    }

    fn flush(
        &self,
        world: &mut World,
        limit: usize,
        before_dispatch: fn(&mut World),
    ) -> Result<usize, RuntimeRunError> {
        self.check_owner(world)?;
        before_dispatch(world);
        self.focus.observe(world);
        self.hover.observe(world, &self.listeners)?;
        self.press.observe(world);
        self.scroll.observe(world, &self.listeners)?;
        let mut prepared_initial = true;
        match flush_notifications_with(world, &self.listeners, limit, |world| {
            if core::mem::take(&mut prepared_initial) {
                self.prepare_cached(world)
            } else {
                before_dispatch(world);
                self.prepare_cached(world)
            }
        }) {
            Some(result) => result.map_err(RuntimeRunError::Notification),
            None => {
                self.prepare_cached(world)?;
                Ok(0)
            }
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn prepare_notifications_layout(
        &self,
        world: &mut World,
        is_business: bool,
        size: usize,
        align: usize,
        event_name: &'static str,
        uses_commands: bool,
        app_slot: bool,
    ) -> Result<(), RuntimeInstallError> {
        let limits = self.limits;
        if is_business && let Some(capacity) = limits.notifications {
            let error = if capacity.records == 0 {
                Some(NotificationError::RecordCapacity { available: 0 })
            } else if size > 0 && align > capacity.payload_alignment {
                Some(NotificationError::PayloadAlignment {
                    required: align,
                    available: capacity.payload_alignment,
                })
            } else if size > capacity.payload_bytes {
                Some(NotificationError::PayloadCapacity {
                    required: size,
                    available: capacity.payload_bytes,
                })
            } else {
                None
            };
            if let Some(error) = error {
                return Err(RuntimeInstallError::NotificationPayload {
                    event: event_name,
                    error,
                });
            }
        }
        let business = if is_business || uses_commands || has_business_storage(world) {
            limits.notifications
        } else {
            None
        };
        prepare_runtime_notifications(world, business, app_slot)
            .map_err(EventCapacityError::Storage)
            .map_err(RuntimeInstallError::Capacity)
    }

    fn prepare_notifications<E: Event>(
        &self,
        world: &mut World,
        uses_commands: bool,
        app_slot: bool,
    ) -> Result<(), RuntimeInstallError> {
        self.prepare_notifications_layout(
            world,
            TypeId::of::<E::Route>() == TypeId::of::<EntityNotification>(),
            size_of::<E>(),
            align_of::<E>(),
            type_name::<E>(),
            uses_commands,
            app_slot,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeInstallError {
    DuplicateRequest {
        event: &'static str,
    },
    Capacity(EventCapacityError),
    Listener(ListenerError),
    MissingCommandCapacity,
    NotificationPayload {
        event: &'static str,
        error: NotificationError,
    },
}

impl From<ListenerError> for RuntimeInstallError {
    fn from(error: ListenerError) -> Self {
        Self::Listener(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub enum RuntimeRunError {
    Listener(ListenerError),
    Command(CommandError),
    Notification(NotificationFlushError<ListenerError>),
    SizeOverflow,
}

impl From<ListenerError> for RuntimeRunError {
    fn from(error: ListenerError) -> Self {
        Self::Listener(error)
    }
}

impl From<CommandError> for RuntimeRunError {
    fn from(error: CommandError) -> Self {
        Self::Command(error)
    }
}

pub(crate) fn initialize(world: &mut World) {
    if world.resource::<Rc<EventRuntime>>().is_some() {
        return;
    }
    install_limits(
        world,
        EventCapacity::default()
            .resolve()
            .expect("valid UI event preset"),
    );
}

fn install_limits(world: &mut World, limits: EventLimits) {
    let listeners = EventListeners::new(world);
    if world.resource::<super::RawPointerCapture>().is_none() {
        world.insert_resource(super::RawPointerCapture::default());
    }
    world.insert_resource(Rc::new(EventRuntime {
        owner: world.id(),
        listeners,
        sizes: SizeObservers::default(),
        focus: FocusObserver::default(),
        hover: HoverObservers::default(),
        press: PressObserver::default(),
        scroll: ScrollObservers::default(),
        drop_events: DropEmitter::default(),
        view_raw_pointer_mask: Cell::new(0),
        prepared_state: Cell::new(None),
        limits,
    }));
    world.set_callback_observer(observe_interaction);
}

fn observe_interaction(world: &mut World) {
    crate::ui::text_input::observe(world);
    if let Some(runtime) = runtime(world) {
        runtime.focus.observe(world);
        if let Err(error) = runtime.hover.observe(world, &runtime.listeners) {
            crate::warn!("hover observation skipped: {:?}", error);
        }
        runtime.press.observe(world);
        if let Err(error) = runtime.scroll.observe(world, &runtime.listeners) {
            crate::warn!("scroll observation skipped: {:?}", error);
        }
    }
}

pub(crate) fn cancel_scroll(world: &World, entity: Entity) {
    if let Some(runtime) = runtime(world) {
        runtime.scroll.cancel(entity);
    }
}

pub(super) fn emit_drop_event(
    world: &mut World,
    target: Entity,
    active: ActiveDrag,
    kind: DropEventKind,
) {
    if let Some(runtime) = runtime(world) {
        runtime.drop_events.emit(world, target, active, kind);
    }
}

pub(crate) fn active_press_pointer(world: &World) -> Option<(super::input::PointerKind, u8)> {
    runtime(world).and_then(|runtime| runtime.press.active_pointer())
}

pub(crate) fn observe_focus(world: &mut World) {
    if let Some(runtime) = runtime(world) {
        runtime.focus.observe(world);
    }
}

pub(crate) fn observe_press(world: &mut World) {
    if let Some(runtime) = runtime(world) {
        runtime.press.observe(world);
    }
}

pub(crate) fn cancel_press(world: &mut World, reason: PressCancelReason) {
    if let Some(runtime) = runtime(world) {
        runtime.press.cancel(world, reason);
    }
}

pub(crate) fn observe_press_input(
    world: &mut World,
    event: &InputEvent,
    can_start: bool,
    after: Option<super::gesture::recognizer::SinglePress>,
    scroll_claimed: bool,
) {
    if let Some(runtime) = runtime(world) {
        if let Err(error) = runtime.press.input(
            world,
            &runtime.listeners,
            event,
            can_start,
            after,
            scroll_claimed,
        ) {
            crate::warn!("press observation skipped: {:?}", error);
        }
    }
}

pub(crate) fn observe_pointer(world: &mut World, event: &InputEvent, width: u16, height: u16) {
    if let Some(runtime) = runtime(world) {
        runtime.hover.input(event, width, height);
        if let Err(error) = runtime.hover.observe(world, &runtime.listeners) {
            crate::warn!("hover observation skipped: {:?}", error);
        }
    }
}

pub(crate) fn cancel_hover(world: &mut World) {
    if let Some(runtime) = runtime(world) {
        runtime.hover.cancel();
        if let Err(error) = runtime.hover.observe(world, &runtime.listeners) {
            crate::warn!("hover observation skipped: {:?}", error);
        }
    }
}

fn runtime(world: &World) -> Option<Rc<EventRuntime>> {
    world.resource::<Rc<EventRuntime>>().cloned()
}

type ProviderRun<E> =
    dyn Fn(&mut World, &E, Entity) -> Result<Option<Option<Entity>>, CommandError>;
pub(crate) struct ConstructionProvider<E: Event>(Rc<ProviderRun<E>>);
impl<E: Event> crate::ecs::Component for ConstructionProvider<E> {}
impl<E: Event> Clone for ConstructionProvider<E> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<E: Event> ConstructionProvider<E> {
    pub(crate) fn same_instance(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn invoke(&self, world: &mut World, event: &E, target: Entity) -> Option<Entity> {
        match (self.0)(world, event, target) {
            Ok(result) => result.flatten().filter(|&entity| {
                let valid = world.is_alive(target)
                    && world.is_alive(entity)
                    && world
                        .get::<crate::ui::Parent>(entity)
                        .is_some_and(|parent| parent.0 == target);
                if !valid {
                    crate::ui::despawn_subtree(world, entity);
                }
                valid
            }),
            Err(error) => {
                crate::warn!(target: "mirui::event::construction", "creation skipped: {:?}", error);
                None
            }
        }
    }
}

pub(crate) fn install_provider<E, C>(
    world: &mut World,
    entity: Entity,
    callback: EventCallback<E, C>,
) -> Result<(), RuntimeInstallError>
where
    E: Event<Route = super::contract::WidgetConstruction>,
    E::Source: EntityEventSource,
    C: CallbackContext<E, Target = Entity>,
{
    if !world.is_alive(entity) || !E::Source::present(world, entity) {
        return Err(ListenerError::MissingSource { entity }.into());
    }
    initialize(world);
    let runtime = runtime(world).expect("initialized event runtime");
    runtime.check_owner(world)?;
    let capacity = callback
        .command_capacity(runtime.limits.commands)
        .ok_or(RuntimeInstallError::MissingCommandCapacity)?;
    let callback = callback
        .prepare(world, capacity)
        .map_err(ListenerError::from)?;
    world.insert(
        entity,
        ConstructionProvider(Rc::new(move |world, event, target| {
            callback.invoke(world, event, target)
        })),
    );
    Ok(())
}

pub(crate) fn prepare_shared_callback<E, C>(
    world: &mut World,
    callback: EventCallback<E, C>,
) -> Result<super::callback::PreparedEvent<E, C>, RuntimeInstallError>
where
    E: Event,
    C: CallbackContext<E>,
{
    initialize(world);
    let runtime = runtime(world).expect("initialized event runtime");
    runtime.check_owner(world)?;
    let capacity = callback
        .command_capacity(runtime.limits.commands)
        .ok_or(RuntimeInstallError::MissingCommandCapacity)?;
    let app_slot = runtime.listeners.has_app_notifications(world)?;
    runtime.prepare_notifications::<E>(world, callback.uses_commands(), app_slot)?;
    let callback = callback
        .prepare(world, capacity)
        .map_err(ListenerError::from)?;
    Ok(callback)
}

pub(crate) fn delivery_limits(world: &World) -> EventLimits {
    runtime(world).expect("initialized event runtime").limits
}

#[inline(never)]
fn input_notice_borrowed(
    world: &mut World,
    origin: Entity,
    event: BorrowedEvent<'_>,
) -> Result<(), ListenerError> {
    let runtime = runtime(world).expect("initialized event runtime");
    runtime.prepare(world, 0)?;
    runtime
        .listeners
        .snapshot_input_notice_borrowed(world, event, origin)?
        .run(world)?;
    Ok(())
}

pub(crate) fn input_notice<E>(
    world: &mut World,
    origin: Entity,
    event: &E,
) -> Result<(), ListenerError>
where
    E: Event<Route = super::contract::InputNotification>,
{
    input_notice_borrowed(world, origin, BorrowedEvent::new(event))
}

pub(crate) fn keyboard_from<E>(
    world: &mut World,
    origin: Entity,
    event: &E,
) -> Result<super::BubbleControl, ListenerError>
where
    E: super::input::InputPayload + Event<Source = super::contract::InputSource>,
{
    keyboard(world, Some(origin), event)
}

#[inline(never)]
fn keyboard_borrowed(
    world: &mut World,
    origin: Option<Entity>,
    event: BorrowedEvent<'_>,
) -> Result<super::BubbleControl, ListenerError> {
    let runtime = runtime(world).expect("initialized event runtime");
    runtime.prepare(world, 0)?;
    runtime
        .listeners
        .snapshot_keyboard_from_borrowed(world, event, origin)?
        .run(world)
}

pub(crate) fn keyboard<E>(
    world: &mut World,
    origin: Option<Entity>,
    event: &E,
) -> Result<super::BubbleControl, ListenerError>
where
    E: super::input::InputPayload + Event<Source = super::contract::InputSource>,
{
    keyboard_borrowed(world, origin, BorrowedEvent::new(event))
}

pub(crate) fn initialize_configured(
    world: &mut World,
    limits: EventLimits,
) -> Result<(), EventCapacityError> {
    if let Some(runtime) = runtime(world) {
        if runtime.owner != world.id() {
            return Err(EventCapacityError::ForeignOwner);
        }
        return if runtime.limits == limits {
            Ok(())
        } else {
            Err(EventCapacityError::FrozenConfiguration)
        };
    }
    prepare_runtime_notifications(world, limits.notifications, false)
        .map_err(EventCapacityError::Storage)?;
    install_limits(world, limits);
    Ok(())
}

#[cfg(test)]
pub(crate) fn configure(
    world: &mut World,
    capacity: EventCapacity,
) -> Result<(), EventCapacityError> {
    initialize_configured(world, capacity.resolve()?)
}

pub(crate) fn install_app<E>(
    world: &mut World,
    key: EventKey<E>,
    callback: EventCallback<E, AppContext>,
) -> Result<super::listeners::ListenerId, RuntimeInstallError>
where
    E: Event<Options = ()>,
    E::Route: AppRoute,
    E::Source: AppEventSource,
    <E::Route as EventRoute>::Decision: ListenerDecision,
{
    initialize(world);
    let runtime = runtime(world).expect("App event runtime is initialized");
    runtime.check_owner(world)?;
    let limits = runtime.limits;
    let commands = callback
        .command_capacity(limits.commands)
        .ok_or(RuntimeInstallError::MissingCommandCapacity)?;
    runtime.prepare(world, 1)?;
    let app_slot = runtime.listeners.has_app_notifications(world)?
        || TypeId::of::<E::Route>() == TypeId::of::<AppNotification>();
    runtime.prepare_notifications::<E>(world, callback.uses_commands(), app_slot)?;
    if TypeId::of::<E::Route>() == TypeId::of::<AppNotification>() {
        super::emission::prepare_app_payload::<E>(world)
            .map_err(EventCapacityError::Storage)
            .map_err(RuntimeInstallError::Capacity)?;
    }
    let id = runtime.listeners.install_app(
        world,
        ListenerSelector::new(key, |(), _| true),
        callback,
        commands,
    )?;
    Ok(id)
}

pub(crate) fn remove_listener(world: &World, id: super::listeners::ListenerId) -> bool {
    let Some(runtime) = runtime(world) else {
        return false;
    };
    if runtime.check_owner(world).is_err() {
        return false;
    }
    runtime.listeners.remove(id).unwrap_or(false)
}

pub(crate) fn prepare(world: &World) -> Result<(), ListenerError> {
    match runtime(world) {
        Some(runtime) => runtime.prepare(world, 0),
        None => Ok(()),
    }
}

pub(crate) fn install_entity<E, C>(
    world: &mut World,
    entity: Entity,
    key: EventKey<E>,
    callback: EventCallback<E, C>,
) -> Result<(), RuntimeInstallError>
where
    E: Event,
    C: CallbackContext<E, Target = Entity>,
    E::Route: EntityInstallRoute<E>,
    E::Source: EntityEventSource,
{
    E::Route::install(world, entity, key, callback)
}

pub(crate) fn install_listener<E, C>(
    world: &mut World,
    entity: Entity,
    selector: ListenerSelector<E>,
    callback: EventCallback<E, C>,
) -> Result<(), RuntimeInstallError>
where
    E: Event,
    C: CallbackContext<E, Target = Entity>,
    E::Route: super::contract::EntityRoute,
    E::Source: EntityEventSource,
    <E::Route as EventRoute>::Decision: ListenerDecision,
{
    initialize(world);
    let runtime = runtime(world).expect("App event runtime is initialized");
    runtime.check_owner(world)?;
    let limits = runtime.limits;
    let commands = callback
        .command_capacity(limits.commands)
        .ok_or(RuntimeInstallError::MissingCommandCapacity)?;
    runtime.prepare(world, 1)?;
    let app_slot = runtime.listeners.has_app_notifications(world)?;
    runtime.prepare_notifications::<E>(world, callback.uses_commands(), app_slot)?;
    let observes_size = TypeId::of::<E>() == TypeId::of::<SizeChanged>();
    if observes_size {
        runtime.sizes.reserve(&runtime.listeners, world)?;
    }
    let observes_hover = TypeId::of::<E>() == TypeId::of::<HoverChanged>();
    if observes_hover {
        runtime.hover.reserve(world, &runtime.listeners, entity)?;
    }
    // Direct comparisons fold per event even under size optimization. A slice
    // search here retains unrelated observation and notification code.
    let observes_press = TypeId::of::<E>() == TypeId::of::<Pressed>()
        || TypeId::of::<E>() == TypeId::of::<Released>()
        || TypeId::of::<E>() == TypeId::of::<PressCancelled>();
    if observes_press {
        runtime.press.reserve(world, &runtime.listeners, entity)?;
    }
    let observes_scroll = TypeId::of::<E>() == TypeId::of::<ScrollStarted>()
        || TypeId::of::<E>() == TypeId::of::<ScrollChanged>()
        || TypeId::of::<E>() == TypeId::of::<ScrollEnded>();
    if observes_scroll {
        runtime.scroll.reserve(world, &runtime.listeners, entity)?;
    }
    let listener = runtime
        .listeners
        .install_entity(world, entity, selector, callback, commands)?;
    if TypeId::of::<E>() == TypeId::of::<FocusChanged>() {
        runtime.focus.enable(world);
    }
    if observes_hover {
        runtime.hover.insert(world, entity);
    }
    if observes_press {
        runtime.press.insert(entity);
    }
    if observes_scroll {
        runtime.scroll.insert(world, entity);
    }
    if observes_size {
        runtime.sizes.insert(listener, entity);
        world.insert(entity, crate::ui::dirty::Dirty);
    }
    if TypeId::of::<E>() == TypeId::of::<DragEnter>()
        || TypeId::of::<E>() == TypeId::of::<DragOver>()
        || TypeId::of::<E>() == TypeId::of::<DragLeave>()
        || TypeId::of::<E>() == TypeId::of::<Dropped>()
    {
        runtime.drop_events.enable();
        super::drag_drop::install(world);
    }
    if (TypeId::of::<E>() == TypeId::of::<super::gesture::LongPress>()
        || TypeId::of::<E>() == TypeId::of::<super::gesture::Pinch>()
        || TypeId::of::<E>() == TypeId::of::<super::gesture::Rotate>())
        && let Some(gs) = world.resource_mut::<super::gesture::GestureSystem>()
    {
        gs.enable_extended();
    }
    if TypeId::of::<E::Route>() == TypeId::of::<EntityBubble>() || E::__HIT_TARGET {
        world.insert(entity, crate::ui::HitTarget);
    }
    Ok(())
}

pub(crate) fn size_observer_count(world: &World) -> usize {
    runtime(world).map_or(0, |runtime| runtime.sizes.len())
}

pub(crate) struct SizeChangeBatch {
    runtime: Rc<EventRuntime>,
    length: usize,
    pub(crate) changed: bool,
}

impl SizeChangeBatch {
    pub(crate) fn dispatch(self, world: &mut World, before_dispatch: fn(&mut World)) {
        for index in 0..self.length {
            if !self.runtime.sizes.has_pending(index) {
                continue;
            }
            before_dispatch(world);
            let Some((listener, entity, event)) = self.runtime.sizes.take(index) else {
                continue;
            };
            if !world.is_alive(entity) {
                continue;
            }
            let result = self
                .runtime
                .listeners
                .snapshot_listener(world, &event, listener)
                .and_then(|snapshot| snapshot.run(world));
            if let Err(error) = result {
                crate::warn!(target: "mirui::layout", "size callback skipped: {:?}", error);
            }
        }
        if self.changed {
            let limit = self.runtime.limits.flush_limit.unwrap_or(0);
            before_dispatch(world);
            if let Err(error) = self.runtime.flush(world, limit, before_dispatch) {
                crate::warn!(target: "mirui::layout", "size callback notifications skipped: {:?}", error);
            }
        }
    }
}

impl Drop for SizeChangeBatch {
    fn drop(&mut self) {
        self.runtime.sizes.finish();
    }
}

pub(crate) fn capture_sizes(
    world: &World,
    laid_out: &[Entity],
    invoke: bool,
) -> Result<Option<SizeChangeBatch>, ListenerError> {
    let Some(runtime) = runtime(world).filter(|runtime| runtime.sizes.len() != 0) else {
        return Ok(None);
    };
    runtime.check_owner(world)?;
    let (length, changed) = runtime
        .sizes
        .capture(&runtime.listeners, world, laid_out, invoke)?;
    if invoke && !changed {
        runtime.sizes.finish();
        return Ok(None);
    }
    Ok(Some(SizeChangeBatch {
        runtime,
        length,
        changed,
    }))
}

#[inline(never)]
pub(crate) fn has_entity_listener_kind(
    world: &World,
    entity: Entity,
    kind: TypeId,
) -> Result<bool, ListenerError> {
    match runtime(world) {
        Some(runtime) => runtime
            .listeners
            .has_entity_listener_kind(world, entity, kind),
        None => Ok(false),
    }
}

#[inline(never)]
pub(crate) fn has_entity_any_listener(
    world: &World,
    entity: Entity,
    matches_kind: fn(TypeId) -> bool,
) -> Result<bool, ListenerError> {
    match runtime(world) {
        Some(runtime) => runtime
            .listeners
            .has_entity_any_listener(world, entity, matches_kind),
        None => Ok(false),
    }
}

#[cfg(test)]
pub(crate) fn has_entity_listener<E: Event>(
    world: &World,
    entity: Entity,
) -> Result<bool, ListenerError> {
    has_entity_listener_kind(world, entity, TypeId::of::<E>())
}

#[inline(never)]
fn dispatch_gesture_borrowed(
    world: &mut World,
    runtime: &EventRuntime,
    origin: Entity,
    branch: &InputBranch,
    event: BorrowedEvent<'_>,
) -> Result<super::BubbleControl, ListenerError> {
    runtime
        .listeners
        .snapshot_gesture_in_branch_borrowed(world, event, origin, branch)?
        .run(world)
}

/// Dispatch a recognizer gesture through the shared prepared event runtime.
pub(crate) fn dispatch_gesture(
    world: &mut World,
    event: &super::gesture::GestureEvent,
) -> Result<super::BubbleControl, ListenerError> {
    use super::gesture::{
        DragCancel, DragEnd, DragMove, DragStart, GesturePayload, LongPress, Pinch, Rotate, Tap,
    };
    let branch = InputBranch::scan(world, event.target())?;
    if branch.is_hidden() || !crate::ui::retained::enabled(world, event.target()) {
        return Ok(super::BubbleControl::Allow);
    }
    let _owner_scope = crate::core::reactive::OwnerGuard::enter(world);
    initialize(world);
    let runtime = runtime(world).expect("App event runtime is initialized");
    runtime.prepare(world, 0)?;
    let origin = event.target();
    macro_rules! project {
        ($($kind:ident),+ $(,)?) => {
            match event {
                $(super::gesture::GestureEvent::$kind { .. } => {
                    let payload = $kind::project(event).expect("gesture variant matches payload");
                    dispatch_gesture_borrowed(
                        world,
                        &runtime,
                        origin,
                        &branch,
                        BorrowedEvent::new(&payload),
                    )
                }),+
            }
        };
    }
    project!(
        Tap, LongPress, DragStart, DragMove, DragEnd, DragCancel, Pinch, Rotate
    )
}

pub(crate) fn has_raw_pointer_listener<E: Event>(world: &World) -> bool {
    let Some(slot) = super::input::raw_pointer_slot(TypeId::of::<E>()) else {
        return false;
    };
    let Some(runtime) = runtime(world) else {
        return false;
    };
    (runtime.view_raw_pointer_mask.get() & (1 << slot) != 0)
        || runtime.listeners.has_raw_pointer_listener(slot)
}

#[inline(never)]
fn dispatch_spatial_in_runtime(
    world: &mut World,
    listeners: &EventListeners,
    event: BorrowedEvent<'_>,
    origin: Option<Entity>,
    include_app: bool,
    surface_point: (Fixed, Fixed),
    invoke: &SpatialInvoker<'_>,
) -> Result<Option<ListenerTarget>, ListenerError> {
    listeners
        .snapshot_spatial_from_borrowed(world, event, origin, include_app)?
        .run_spatial_with(world, surface_point, invoke)
}

#[inline(never)]
fn dispatch_spatial_with(
    world: &mut World,
    event: BorrowedEvent<'_>,
    origin: Option<Entity>,
    include_app: bool,
    surface_point: (Fixed, Fixed),
    invoke: &SpatialInvoker<'_>,
) -> Result<Option<ListenerTarget>, ListenerError> {
    let Some(runtime) = runtime(world) else {
        return Ok(None);
    };
    runtime.check_owner(world)?;
    dispatch_spatial_in_runtime(
        world,
        &runtime.listeners,
        event,
        origin,
        include_app,
        surface_point,
        invoke,
    )
}

pub(crate) fn dispatch_spatial<E: SpatialInputPayload>(
    world: &mut World,
    origin: Option<Entity>,
    base: E,
) -> Result<Option<ListenerTarget>, ListenerError> {
    dispatch_spatial_with(
        world,
        BorrowedEvent::new(&base),
        origin,
        true,
        base.surface_point(),
        &|world, callback, target, lx, ly| {
            let payload = base.with_local(lx, ly);
            callback.invoke(world, &BorrowedEvent::new(&payload), target)
        },
    )
}

#[inline(never)]
pub(crate) fn dispatch_input(
    world: &mut World,
    root: Option<Entity>,
    event: &InputEvent,
    now_ms: u32,
    width: u16,
    height: u16,
) -> Result<bool, ListenerError> {
    let Some(runtime) = runtime(world) else {
        return Ok(false);
    };
    runtime.check_owner(world)?;
    match event {
        InputEvent::Key {
            physical,
            code,
            pressed,
            modifiers,
            repeat,
        } => {
            runtime
                .listeners
                .snapshot_keyboard(
                    world,
                    &Key {
                        physical: *physical,
                        code: *code,
                        pressed: *pressed,
                        modifiers: *modifiers,
                        repeat: *repeat,
                    },
                )?
                .run(world)?;
        }
        InputEvent::TextCommitted(text) => {
            runtime
                .listeners
                .snapshot_keyboard(world, text)?
                .run(world)?;
        }
        InputEvent::Wheel { dx, dy, x, y } => {
            let input = Wheel {
                dx: *dx,
                dy: *dy,
                x: *x,
                y: *y,
                local_x: *x,
                local_y: *y,
            };
            if let Some(root) = root {
                let hit = super::hit_test::hit_test(world, root, *x, *y, width, height);
                if dispatch_spatial_in_runtime(
                    world,
                    &runtime.listeners,
                    BorrowedEvent::new(&input),
                    hit,
                    false,
                    input.surface_point(),
                    &|world, callback, target, lx, ly| {
                        let payload = input.with_local(lx, ly);
                        callback.invoke(world, &BorrowedEvent::new(&payload), target)
                    },
                )?
                .is_some()
                {
                    return Ok(true);
                }
                runtime
                    .listeners
                    .dispatch_scroll_at(world, root, &input, width, height, now_ms)?;
            } else {
                runtime
                    .listeners
                    .snapshot(world, &input, ListenerTarget::App)?
                    .run(world)?;
            }
        }
        InputEvent::Magnify { delta, x, y } => {
            let input = Magnify {
                delta: *delta,
                x: *x,
                y: *y,
                local_x: *x,
                local_y: *y,
            };
            let hit =
                root.and_then(|root| super::hit_test::hit_test(world, root, *x, *y, width, height));
            dispatch_spatial_in_runtime(
                world,
                &runtime.listeners,
                BorrowedEvent::new(&input),
                hit,
                true,
                input.surface_point(),
                &|world, callback, target, lx, ly| {
                    let payload = input.with_local(lx, ly);
                    callback.invoke(world, &BorrowedEvent::new(&payload), target)
                },
            )?;
        }
        InputEvent::Rotary { id, delta } => {
            let input = Rotary {
                id: *id,
                delta: *delta,
            };
            if let Some(root) = root {
                runtime
                    .listeners
                    .dispatch_scroll_at(world, root, &input, width, height, now_ms)?;
            } else {
                runtime
                    .listeners
                    .snapshot(world, &input, ListenerTarget::App)?
                    .run(world)?;
            }
        }
        #[cfg(feature = "std")]
        InputEvent::FileHovered { count, x, y } => {
            let input = super::input::FileHovered {
                count: *count,
                x: *x,
                y: *y,
            };
            runtime
                .listeners
                .snapshot(world, &input, ListenerTarget::App)?
                .run(world)?;
        }
        #[cfg(feature = "std")]
        InputEvent::FileHoverCancelled => {
            runtime
                .listeners
                .snapshot(
                    world,
                    &super::input::FileHoverCancelled,
                    ListenerTarget::App,
                )?
                .run(world)?;
        }
        #[cfg(feature = "std")]
        InputEvent::FileDropped(file) => {
            let input = super::input::FileDropped(file.clone());
            runtime
                .listeners
                .snapshot(world, &input, ListenerTarget::App)?
                .run(world)?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) fn flush(
    world: &mut World,
    before_dispatch: fn(&mut World),
) -> Result<usize, RuntimeRunError> {
    match runtime(world) {
        Some(runtime) => {
            let limit = runtime.limits.flush_limit.unwrap_or(0);
            runtime.flush(world, limit, before_dispatch)
        }
        None => {
            before_dispatch(world);
            Ok(0)
        }
    }
}

pub(crate) fn notify_app<E>(
    world: &mut World,
    event: E,
    before_dispatch: fn(&mut World),
) -> Result<usize, RuntimeRunError>
where
    E: Event<
            Route = super::contract::AppNotification,
            Source = super::contract::AppSource,
            Options = (),
        >,
{
    let Some(runtime) = runtime(world) else {
        return Ok(0);
    };
    runtime.check_owner(world)?;
    let limit = runtime.limits.flush_limit.unwrap_or(0);
    if !runtime.listeners.has_app_listener::<E>(world)? {
        return runtime.flush(world, limit, before_dispatch);
    }
    let limit = limit.checked_add(1).ok_or(RuntimeRunError::SizeOverflow)?;
    enqueue_app_notice(world, event)?;
    runtime.flush(world, limit, before_dispatch)
}

pub(crate) fn broadcast_entity_event<E>(
    world: &mut World,
    event: E,
    before_dispatch: fn(&mut World),
) -> Result<usize, RuntimeRunError>
where
    E: Event<
            Route = super::contract::EntityNotification,
            Source = super::contract::EntitySource,
            Options = (),
        >,
{
    let Some(runtime) = runtime(world) else {
        return Ok(0);
    };
    runtime.check_owner(world)?;
    let mut targets: [Option<Entity>; 32] = [None; 32];
    let count = runtime.listeners.collect_entity_listeners(
        world,
        core::any::TypeId::of::<E>(),
        &mut targets,
    )?;
    let mut delivered = 0usize;
    for entity in targets[..count].iter().flatten().copied() {
        if !world.is_alive(entity)
            || crate::ui::branch::is_effectively_hidden(world, entity)
            || crate::anim::is_exiting_in_tree(world, entity)
        {
            continue;
        }
        before_dispatch(world);
        let _ = runtime
            .listeners
            .snapshot(world, &event, ListenerTarget::Entity(entity))?
            .run(world)?;
        delivered += 1;
    }
    let limit = runtime.limits.flush_limit.unwrap_or(0);
    let flushed = runtime.flush(world, limit, before_dispatch)?;
    Ok(delivered.saturating_add(flushed))
}

#[cfg(test)]
#[path = "../../../tests/unit/input/event/runtime/tests.rs"]
mod tests;
