use alloc::vec::Vec;
use core::any::TypeId;
use core::cell::{Cell, RefCell};
use core::mem::{self, size_of};
use core::ptr::NonNull;

use crate::ecs::Entity;
use crate::ecs::payload::{PayloadArena, PayloadError, PayloadLayout, drop_stored};
use crate::ui::retained::InputLease;

use super::contract::{AppNotification, EntityNotification, Event};

/// Logical capacity for each half of notification storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotificationCapacity {
    pub records: usize,
    pub payload_bytes: usize,
    pub payload_alignment: usize,
}

impl Default for NotificationCapacity {
    fn default() -> Self {
        Self {
            records: 0,
            payload_bytes: 0,
            payload_alignment: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationError {
    RecordCapacity { available: usize },
    PayloadCapacity { required: usize, available: usize },
    PayloadAlignment { required: usize, available: usize },
    SizeOverflow,
    InvalidLayout,
    AllocationFailed,
    Busy,
    FlushLimit { limit: usize },
}

impl From<PayloadError> for NotificationError {
    fn from(error: PayloadError) -> Self {
        match error {
            PayloadError::SizeOverflow => Self::SizeOverflow,
            PayloadError::InvalidLayout => Self::InvalidLayout,
            PayloadError::AllocationFailed => Self::AllocationFailed,
            PayloadError::Capacity {
                required,
                available,
            } => Self::PayloadCapacity {
                required,
                available,
            },
            PayloadError::Alignment {
                required,
                available,
            } => Self::PayloadAlignment {
                required,
                available,
            },
        }
    }
}

/// Distinguishes storage failures from an error returned by a notification listener.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationFlushError<E> {
    Storage(NotificationError),
    Listener(E),
}

impl<E> From<NotificationError> for NotificationFlushError<E> {
    fn from(error: NotificationError) -> Self {
        Self::Storage(error)
    }
}

#[derive(Clone, Copy)]
enum NotificationTarget {
    App,
    Entity(Entity),
    Retained(InputLease),
}

impl NotificationTarget {
    fn entity(self) -> Option<Entity> {
        match self {
            Self::App => None,
            Self::Entity(entity) => Some(entity),
            Self::Retained(lease) => Some(lease.target()),
        }
    }
}

#[derive(Clone, Copy)]
struct NotificationRecord {
    kind: TypeId,
    target: NotificationTarget,
    offset: usize,
    drop_payload: unsafe fn(*mut u8),
}

#[derive(Default)]
struct NotificationBuffer {
    records: Vec<NotificationRecord>,
    payload: PayloadArena,
    cursor: usize,
    entity_records: usize,
    entity_payload_used: usize,
}

impl NotificationBuffer {
    fn reserve(&mut self, capacity: NotificationCapacity) -> Result<(), NotificationError> {
        self.payload
            .reserve(capacity.payload_bytes, capacity.payload_alignment)?;
        self.records
            .try_reserve_exact(capacity.records.saturating_sub(self.records.len()))
            .map_err(|_| NotificationError::AllocationFailed)?;
        Ok(())
    }

    #[inline(never)]
    fn check_push(
        &self,
        target: NotificationTarget,
        layout: PayloadLayout,
        capacity: NotificationCapacity,
    ) -> Result<usize, NotificationError> {
        if self.records.len() >= capacity.records {
            return Err(NotificationError::RecordCapacity {
                available: capacity.records,
            });
        }
        let (required, alignment) = self.payload.required_layout(layout)?;
        if alignment > capacity.payload_alignment {
            return Err(NotificationError::PayloadAlignment {
                required: alignment,
                available: capacity.payload_alignment,
            });
        }
        if required > capacity.payload_bytes {
            return Err(NotificationError::PayloadCapacity {
                required,
                available: capacity.payload_bytes,
            });
        }
        if target.entity().is_some() {
            let (used, _) = layout.required(self.entity_payload_used)?;
            Ok(used.max(self.entity_payload_used))
        } else {
            Ok(self.entity_payload_used)
        }
    }

    #[inline(never)]
    fn commit_record(
        &mut self,
        kind: TypeId,
        target: NotificationTarget,
        offset: usize,
        drop_payload: unsafe fn(*mut u8),
        entity_payload_used: usize,
    ) {
        self.records.push(NotificationRecord {
            kind,
            target,
            offset,
            drop_payload,
        });
        self.entity_records += usize::from(target.entity().is_some());
        self.entity_payload_used = entity_payload_used;
    }

    fn push<E: Event>(
        &mut self,
        target: NotificationTarget,
        value: E,
        capacity: NotificationCapacity,
    ) -> Result<(), (NotificationError, E)> {
        let entity_payload_used = match self.check_push(target, PayloadLayout::of::<E>(), capacity)
        {
            Ok(used) => used,
            Err(error) => return Err((error, value)),
        };
        let offset = match self.payload.try_store(value) {
            Ok(offset) => offset,
            Err((error, value)) => return Err((error.into(), value)),
        };
        self.commit_record(
            TypeId::of::<E>(),
            target,
            offset,
            drop_stored::<E>,
            entity_payload_used,
        );
        Ok(())
    }

    fn is_empty(&self) -> bool {
        self.cursor == self.records.len()
    }

    fn next(&mut self) -> Option<Notification<'_>> {
        let record = *self.records.get(self.cursor)?;
        self.cursor += 1;
        Some(Notification {
            record,
            payload: self.payload.ptr(record.offset),
            storage: core::marker::PhantomData,
        })
    }

    fn clear(&mut self) {
        while let Some(notification) = self.next() {
            drop(notification);
        }
        self.records.clear();
        self.payload.clear();
        self.cursor = 0;
        self.entity_records = 0;
        self.entity_payload_used = 0;
    }
}

impl Drop for NotificationBuffer {
    fn drop(&mut self) {
        self.clear();
    }
}

/// A stable, readonly payload window during one notification invocation.
pub struct Notification<'storage> {
    record: NotificationRecord,
    payload: *mut u8,
    storage: core::marker::PhantomData<&'storage mut PayloadArena>,
}

impl Notification<'_> {
    pub(crate) fn borrowed_event(&self) -> super::listeners::BorrowedEvent<'_> {
        // SAFETY: this window retains the unread record and its stable payload.
        unsafe { super::listeners::BorrowedEvent::stored(self.record.kind, self.payload) }
    }

    pub fn entity(&self) -> Option<Entity> {
        self.record.target.entity()
    }

    pub(crate) fn input_lease(&self) -> Option<InputLease> {
        match self.record.target {
            NotificationTarget::Retained(lease) => Some(lease),
            _ => None,
        }
    }

    pub fn payload<E: Event>(&self) -> Option<&E> {
        if self.record.kind != TypeId::of::<E>() {
            return None;
        }
        let pointer = if size_of::<E>() == 0 {
            NonNull::<E>::dangling().as_ptr()
        } else {
            self.payload.cast::<E>()
        };
        // SAFETY: the record's TypeId matches the stored E. Its buffer cannot
        // move or be cleared while this window is borrowed.
        Some(unsafe { &*pointer })
    }
}

impl Drop for Notification<'_> {
    fn drop(&mut self) {
        // SAFETY: next transferred ownership of exactly this unread record.
        unsafe { (self.record.drop_payload)(self.payload) };
    }
}

#[derive(Default)]
struct QueueState {
    read: NotificationBuffer,
    write: NotificationBuffer,
    capacity: NotificationCapacity,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum QueuePhase {
    #[default]
    Idle,
    Flushing,
    Discarding,
}

/// Storage for bounded event notification batches, not an event router.
#[derive(Default)]
pub struct NotificationQueue {
    state: RefCell<QueueState>,
    phase: Cell<QueuePhase>,
    // The active read buffer lives outside QueueState during a flush.
    app_notice_pending: Cell<bool>,
}

impl NotificationQueue {
    pub(crate) fn check_idle(&self) -> Result<(), NotificationError> {
        if self.phase.get() != QueuePhase::Idle {
            return Err(NotificationError::Busy);
        }
        Ok(())
    }

    pub(crate) fn validate_capacity(
        &self,
        requested: NotificationCapacity,
    ) -> Result<(), NotificationError> {
        self.check_idle()?;
        core::alloc::Layout::from_size_align(requested.payload_bytes, requested.payload_alignment)
            .map_err(|_| NotificationError::InvalidLayout)?;
        core::alloc::Layout::array::<NotificationRecord>(requested.records)
            .map_err(|_| NotificationError::InvalidLayout)?;
        Ok(())
    }

    /// Reserve both buffers. Logical limits change only after both succeed.
    pub fn reserve(&self, requested: NotificationCapacity) -> Result<(), NotificationError> {
        self.validate_capacity(requested)?;
        let mut state = self.state.borrow_mut();
        let capacity = NotificationCapacity {
            records: requested.records.max(state.capacity.records),
            payload_bytes: requested.payload_bytes.max(state.capacity.payload_bytes),
            payload_alignment: requested
                .payload_alignment
                .max(state.capacity.payload_alignment),
        };
        core::alloc::Layout::array::<NotificationRecord>(capacity.records)
            .map_err(|_| NotificationError::InvalidLayout)?;
        state.read.reserve(capacity)?;
        state.write.reserve(capacity)?;
        state.capacity = capacity;
        Ok(())
    }

    pub fn push_entity<E: Event<Route = EntityNotification>>(
        &self,
        entity: Entity,
        value: E,
    ) -> Result<(), (NotificationError, E)> {
        self.push(NotificationTarget::Entity(entity), value)
    }

    pub fn push_app<E: Event<Route = AppNotification>>(
        &self,
        value: E,
    ) -> Result<(), (NotificationError, E)> {
        self.push(NotificationTarget::App, value)
    }

    #[inline(never)]
    fn check_business(
        state: &QueueState,
        layout: PayloadLayout,
        capacity: NotificationCapacity,
    ) -> Result<(), NotificationError> {
        if state.write.entity_records >= capacity.records {
            return Err(NotificationError::RecordCapacity {
                available: capacity.records,
            });
        }
        let (required, alignment) = layout.required(state.write.entity_payload_used)?;
        if alignment > capacity.payload_alignment {
            return Err(NotificationError::PayloadAlignment {
                required: alignment,
                available: capacity.payload_alignment,
            });
        }
        if required > capacity.payload_bytes {
            return Err(NotificationError::PayloadCapacity {
                required,
                available: capacity.payload_bytes,
            });
        }
        Ok(())
    }

    pub(crate) fn push_business<E: Event<Route = EntityNotification>>(
        &self,
        entity: Entity,
        lease: Option<InputLease>,
        value: E,
        capacity: NotificationCapacity,
    ) -> Result<(), (NotificationError, E)> {
        if self.phase.get() == QueuePhase::Discarding {
            return Err((NotificationError::Busy, value));
        }
        let mut state = self.state.borrow_mut();
        if let Err(error) = Self::check_business(&state, PayloadLayout::of::<E>(), capacity) {
            return Err((error, value));
        }
        let capacity = state.capacity;
        let target = lease.map_or(
            NotificationTarget::Entity(entity),
            NotificationTarget::Retained,
        );
        state.write.push(target, value, capacity)
    }

    pub(crate) fn push_app_notice<E>(&self, value: E) -> Result<(), (NotificationError, E)>
    where
        E: Event<Route = AppNotification, Source = super::contract::AppSource, Options = ()>,
    {
        if self.phase.get() == QueuePhase::Discarding {
            return Err((NotificationError::Busy, value));
        }
        if self.app_notice_pending.get() {
            return Err((NotificationError::RecordCapacity { available: 1 }, value));
        }
        self.push(NotificationTarget::App, value)?;
        self.app_notice_pending.set(true);
        Ok(())
    }

    fn push<E: Event>(
        &self,
        target: NotificationTarget,
        value: E,
    ) -> Result<(), (NotificationError, E)> {
        if self.phase.get() == QueuePhase::Discarding {
            return Err((NotificationError::Busy, value));
        }
        let mut state = self.state.borrow_mut();
        let capacity = state.capacity;
        state.write.push(target, value, capacity)
    }

    pub fn clear(&self) -> Result<(), NotificationError> {
        if self.phase.get() != QueuePhase::Idle {
            return Err(NotificationError::Busy);
        }
        self.phase.set(QueuePhase::Discarding);
        let _phase = PhaseReset(&self.phase);
        let mut state = self.state.borrow_mut();
        state.read.clear();
        state.write.clear();
        self.app_notice_pending.set(false);
        Ok(())
    }

    /// Drain in FIFO order; callback writes wait behind all older records.
    /// An interrupted flush drops both the remaining batch and callback writes.
    pub fn flush<E>(
        &self,
        limit: usize,
        mut run: impl FnMut(&Notification<'_>) -> Result<(), E>,
    ) -> Result<usize, NotificationFlushError<E>> {
        self.flush_with(limit, &mut run, |_| Ok(()), |run, notice| run(notice))
    }

    pub(crate) fn flush_with<C, E>(
        &self,
        limit: usize,
        context: &mut C,
        prepare: impl FnOnce(&mut C) -> Result<(), E>,
        mut run: impl FnMut(&mut C, &Notification<'_>) -> Result<(), E>,
    ) -> Result<usize, NotificationFlushError<E>> {
        if self.phase.get() != QueuePhase::Idle {
            return Err(NotificationError::Busy.into());
        }
        self.phase.set(QueuePhase::Flushing);
        let read = mem::take(&mut self.state.borrow_mut().read);
        let mut guard = FlushGuard { queue: self, read };
        prepare(context).map_err(NotificationFlushError::Listener)?;
        let mut dispatched = 0;
        loop {
            if guard.read.is_empty() {
                guard.read.clear();
                let mut state = self.state.borrow_mut();
                if state.write.is_empty() {
                    return Ok(dispatched);
                }
                mem::swap(&mut guard.read, &mut state.write);
            }
            if dispatched == limit {
                return Err(NotificationError::FlushLimit { limit }.into());
            }
            let notification = guard.read.next().expect("non-empty notification batch");
            run(context, &notification).map_err(NotificationFlushError::Listener)?;
            dispatched += 1;
        }
    }
}

struct FlushGuard<'queue> {
    queue: &'queue NotificationQueue,
    read: NotificationBuffer,
}

impl Drop for FlushGuard<'_> {
    fn drop(&mut self) {
        self.queue.phase.set(QueuePhase::Discarding);
        let _phase = PhaseReset(&self.queue.phase);
        self.read.clear();
        let mut state = self.queue.state.borrow_mut();
        state.write.clear();
        mem::swap(&mut state.read, &mut self.read);
        self.queue.app_notice_pending.set(false);
    }
}

struct PhaseReset<'queue>(&'queue Cell<QueuePhase>);

impl Drop for PhaseReset<'_> {
    fn drop(&mut self) {
        self.0.set(QueuePhase::Idle);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/input/event/notification/tests.rs"]
mod tests;
