//! Deferred widget notifications submitted after parameter borrows end.

use alloc::rc::Rc;
use core::any::{TypeId, type_name};
use core::cell::Cell;

use crate::ecs::commands::{CommandCommitError, CommandError, DeferredCommands};
use crate::ecs::world::WorldId;
use crate::ecs::{Entity, World};

use super::contract::{AppNotification, AppSource, EntityEventSource, EntityNotification, Event};
use super::listeners::{EventListeners, ListenerError};
use super::notification::{
    NotificationCapacity, NotificationError, NotificationFlushError, NotificationQueue,
};

struct PendingNotifications {
    owner: WorldId,
    queue: NotificationQueue,
    // Runtime limits can shrink without replacing retained storage.
    business: Cell<Option<NotificationCapacity>>,
    app_slot: Cell<bool>,
    app_payload: Cell<(usize, usize)>,
}

impl PendingNotifications {
    fn new(
        world: &World,
        business: Option<NotificationCapacity>,
        app_slot: bool,
    ) -> Result<Self, NotificationError> {
        let pending = Self {
            owner: world.id(),
            queue: NotificationQueue::default(),
            business: Cell::new(None),
            app_slot: Cell::new(false),
            app_payload: Cell::new((0, 1)),
        };
        pending.prepare(business, app_slot)?;
        Ok(pending)
    }

    fn prepare(
        &self,
        business: Option<NotificationCapacity>,
        app_slot: bool,
    ) -> Result<(), NotificationError> {
        self.prepare_with_payload(business, app_slot, self.app_payload.get())
    }

    fn prepare_with_payload(
        &self,
        business: Option<NotificationCapacity>,
        app_slot: bool,
        app_payload: (usize, usize),
    ) -> Result<(), NotificationError> {
        self.queue.check_idle()?;
        let app_slot = self.app_slot.get() || app_slot;
        let capacity = business.unwrap_or_default();
        if !capacity.payload_alignment.is_power_of_two() {
            return Err(NotificationError::InvalidLayout);
        }
        let records = capacity
            .records
            .checked_add(usize::from(app_slot))
            .ok_or(NotificationError::SizeOverflow)?;
        let alignment = capacity.payload_alignment.max(app_payload.1);
        // One App payload can split the business payload sequence at two alignment boundaries.
        let padding = if app_payload.0 > 0 && capacity.payload_bytes > 0 {
            alignment
                .checked_sub(1)
                .and_then(|n| n.checked_mul(2))
                .ok_or(NotificationError::SizeOverflow)?
        } else {
            0
        };
        let payload_bytes = capacity
            .payload_bytes
            .checked_add(app_payload.0)
            .and_then(|bytes| bytes.checked_add(padding))
            .ok_or(NotificationError::SizeOverflow)?;
        self.queue.reserve(NotificationCapacity {
            records,
            payload_bytes,
            payload_alignment: alignment,
        })?;
        self.business.set(business);
        self.app_slot.set(app_slot);
        self.app_payload.set(app_payload);
        Ok(())
    }

    fn flush(
        &self,
        listeners: &EventListeners,
        world: &mut World,
        limit: usize,
    ) -> Result<usize, NotificationFlushError<ListenerError>> {
        self.flush_with(listeners, world, limit, |_| Ok(()))
    }

    fn flush_with(
        &self,
        listeners: &EventListeners,
        world: &mut World,
        limit: usize,
        before_dispatch: impl FnMut(&mut World) -> Result<(), ListenerError>,
    ) -> Result<usize, NotificationFlushError<ListenerError>> {
        if self.owner != world.id() {
            return Err(NotificationFlushError::Listener(
                ListenerError::ForeignOwner,
            ));
        }
        listeners.flush_notifications_with(world, &self.queue, limit, before_dispatch)
    }
}

#[inline(never)]
fn prepare_app_payload_layout(
    world: &World,
    layout: crate::ecs::payload::PayloadLayout,
) -> Result<(), NotificationError> {
    let pending = world
        .resource::<Rc<PendingNotifications>>()
        .ok_or(NotificationError::InvalidLayout)?;
    let (bytes, alignment) = pending.app_payload.get();
    let (required, required_alignment) = layout.required(0)?;
    pending.prepare_with_payload(
        pending.business.get(),
        true,
        (bytes.max(required), alignment.max(required_alignment)),
    )
}

pub(crate) fn prepare_app_payload<E: Event>(world: &World) -> Result<(), NotificationError> {
    prepare_app_payload_layout(world, crate::ecs::payload::PayloadLayout::of::<E>())
}

/// Prepare notification storage without exposing the runtime service.
#[doc(hidden)]
pub fn prepare_notifications(
    world: &mut World,
    capacity: NotificationCapacity,
) -> Result<(), NotificationError> {
    if let Some(pending) = world.resource::<Rc<PendingNotifications>>() {
        pending.queue.validate_capacity(capacity)?;
        let capacity = match pending.business.get() {
            Some(current) => NotificationCapacity {
                records: current.records.max(capacity.records),
                payload_bytes: current.payload_bytes.max(capacity.payload_bytes),
                payload_alignment: current.payload_alignment.max(capacity.payload_alignment),
            },
            None => capacity,
        };
        return pending.prepare(Some(capacity), false);
    }
    prepare_runtime_notifications(world, Some(capacity), false)
}

pub(crate) fn prepare_runtime_notifications(
    world: &mut World,
    business: Option<NotificationCapacity>,
    app_slot: bool,
) -> Result<(), NotificationError> {
    if let Some(pending) = world.resource::<Rc<PendingNotifications>>() {
        return pending.prepare(business, app_slot);
    }
    if business.is_none() && !app_slot {
        return Ok(());
    }
    let pending = Rc::new(PendingNotifications::new(world, business, app_slot)?);
    world.insert_resource(pending);
    Ok(())
}

pub(crate) fn has_business_storage(world: &World) -> bool {
    world
        .resource::<Rc<PendingNotifications>>()
        .is_some_and(|pending| pending.business.get().is_some())
}

#[inline(never)]
fn prepare_app_notice(world: &World) -> Result<&PendingNotifications, CommandError> {
    let pending = world
        .resource::<Rc<PendingNotifications>>()
        .ok_or(CommandError::Commit(CommandCommitError::MissingService {
            service: type_name::<PendingNotifications>(),
        }))?;
    if pending.owner != world.id() {
        return Err(CommandError::Commit(CommandCommitError::ForeignOwner {
            service: type_name::<PendingNotifications>(),
        }));
    }
    if !pending.app_slot.get() {
        return Err(CommandError::Commit(CommandCommitError::RecordCapacity {
            available: 0,
        }));
    }
    Ok(pending)
}

pub(crate) fn enqueue_app_notice<E>(world: &mut World, payload: E) -> Result<(), CommandError>
where
    E: Event<Route = AppNotification, Source = AppSource, Options = ()>,
{
    prepare_app_notice(world)?
        .queue
        .push_app_notice(payload)
        .map_err(|(error, _payload)| storage_error(error))
}

/// Flush the installed service, or return no batch when it is absent.
#[doc(hidden)]
pub fn flush_notifications(
    world: &mut World,
    listeners: &EventListeners,
    limit: usize,
) -> Option<Result<usize, NotificationFlushError<ListenerError>>> {
    let pending = world.resource::<Rc<PendingNotifications>>()?.clone();
    Some(pending.flush(listeners, world, limit))
}

pub(crate) fn flush_notifications_with(
    world: &mut World,
    listeners: &EventListeners,
    limit: usize,
    before_dispatch: impl FnMut(&mut World) -> Result<(), ListenerError>,
) -> Option<Result<usize, NotificationFlushError<ListenerError>>> {
    let pending = world.resource::<Rc<PendingNotifications>>()?.clone();
    Some(pending.flush_with(listeners, world, limit, before_dispatch))
}

impl DeferredCommands<'_> {
    /// Record a notification submitted only when its entity has a listener for this event type at command commit time.
    ///
    /// This records a request, not a successful delivery. Recording and
    /// submission errors are returned by the callback executor.
    #[doc(hidden)]
    pub fn emit<E>(&mut self, entity: Entity, payload: E)
    where
        E: Event<Route = EntityNotification>,
        E::Source: EntityEventSource,
    {
        self.apply(entity, payload, submit_if_listened::<E>);
    }

    /// Record a notification without requiring an installed listener at command commit time. Delivery uses the listeners present when the queue is flushed; undelivered events are not retained for future subscribers. Entity, source, and capacity checks still apply.
    #[doc(hidden)]
    pub fn emit_always<E>(&mut self, entity: Entity, payload: E)
    where
        E: Event<Route = EntityNotification>,
        E::Source: EntityEventSource,
    {
        self.apply(entity, payload, submit::<E>);
    }
}

impl crate::ecs::CommandCapacity {
    /// Reserve widget notifications, including their deferred submission function.
    pub const fn emit<E>(self, count: usize) -> Self
    where
        E: Event<Route = EntityNotification>,
        E::Source: EntityEventSource,
    {
        self.entity_value::<E>(count)
    }
}

#[inline(never)]
fn submit_check_listener(
    world: &World,
    entity: Entity,
    kind: TypeId,
) -> Result<bool, CommandError> {
    super::runtime::has_entity_listener_kind(world, entity, kind).map_err(|error| match error {
        ListenerError::ForeignOwner => CommandError::Commit(CommandCommitError::ForeignOwner {
            service: "event listeners",
        }),
        _ => CommandError::Commit(CommandCommitError::Busy),
    })
}

#[inline(never)]
fn prepare_submit<'a>(
    world: &'a World,
    entity: Entity,
    source_present: fn(&World, Entity) -> bool,
    source_name: &'static str,
) -> Result<
    (
        &'a PendingNotifications,
        NotificationCapacity,
        Option<crate::ui::retained::InputLease>,
    ),
    CommandError,
> {
    if !world.is_alive(entity) {
        return Err(CommandError::Commit(CommandCommitError::MissingTarget {
            entity,
        }));
    }
    if !source_present(world, entity) {
        return Err(CommandError::Commit(CommandCommitError::MissingSource {
            entity,
            source: source_name,
        }));
    }
    let pending = world
        .resource::<Rc<PendingNotifications>>()
        .ok_or(CommandError::Commit(CommandCommitError::MissingService {
            service: type_name::<PendingNotifications>(),
        }))?;
    if pending.owner != world.id() {
        return Err(CommandError::Commit(CommandCommitError::ForeignOwner {
            service: type_name::<PendingNotifications>(),
        }));
    }
    let capacity =
        pending
            .business
            .get()
            .ok_or(CommandError::Commit(CommandCommitError::MissingService {
                service: type_name::<PendingNotifications>(),
            }))?;
    let lease = crate::ui::retained::InputLease::capture(world, entity);
    Ok((pending, capacity, lease))
}

pub(crate) fn submit_if_listened<E>(
    world: &mut World,
    entity: Entity,
    payload: E,
) -> Result<(), CommandError>
where
    E: Event<Route = EntityNotification>,
    E::Source: EntityEventSource,
{
    if !submit_check_listener(world, entity, TypeId::of::<E>())? {
        return Ok(());
    }
    submit(world, entity, payload)
}

pub(crate) fn submit<E>(world: &mut World, entity: Entity, payload: E) -> Result<(), CommandError>
where
    E: Event<Route = EntityNotification>,
    E::Source: EntityEventSource,
{
    let (pending, capacity, lease) =
        prepare_submit(world, entity, E::Source::present, type_name::<E::Source>())?;
    pending
        .queue
        .push_business(entity, lease, payload, capacity)
        .map_err(|(error, _payload)| storage_error(error))
}

#[cold]
#[inline(never)]
fn storage_error(error: NotificationError) -> CommandError {
    CommandError::Commit(match error {
        NotificationError::RecordCapacity { available } => {
            CommandCommitError::RecordCapacity { available }
        }
        NotificationError::PayloadCapacity {
            required,
            available,
        } => CommandCommitError::PayloadCapacity {
            required,
            available,
        },
        NotificationError::PayloadAlignment {
            required,
            available,
        } => CommandCommitError::PayloadAlignment {
            required,
            available,
        },
        NotificationError::Busy => CommandCommitError::Busy,
        NotificationError::SizeOverflow => return CommandError::SizeOverflow,
        NotificationError::InvalidLayout
        | NotificationError::AllocationFailed
        | NotificationError::FlushLimit { .. } => {
            unreachable!("submission only records into reserved notification storage")
        }
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/input/event/emission/tests.rs"]
mod tests;
