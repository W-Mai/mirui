//! Borrowed access to successfully prepared entity outputs.

use core::cell::{Cell, Ref, RefCell, RefMut};

use hashbrown::HashMap;
use rustc_hash::FxBuildHasher;

use crate::ecs::Entity;

mod dependency;
pub(crate) use dependency::OutputDescriptor;
pub use dependency::{OutputDependency, OutputSource};
pub(crate) mod graph;
pub(crate) mod relations;
pub(crate) mod workspace;

pub(crate) mod private {
    use super::{Output, Outputs};
    use crate::ecs::Entity;

    pub trait OutputKind {
        type Driver: Copy;
        fn install(world: &mut crate::ecs::World);
        fn reconcile(world: &crate::ecs::World);

        fn begin_batch_records(outputs: &Outputs<Self>)
        where
            Self: Output + Sized,
        {
            outputs.begin_batch_records_inner();
        }

        fn invalidate_record(outputs: &Outputs<Self>, entity: Entity) -> bool
        where
            Self: Output + Sized,
        {
            outputs.invalidate_inner(entity)
        }

        fn has_requests(outputs: &Outputs<Self>) -> bool
        where
            Self: Output + Sized,
        {
            outputs.has_requests_inner()
        }

        fn is_requested(outputs: &Outputs<Self>, entity: Entity) -> bool
        where
            Self: Output + Sized,
        {
            outputs.is_requested_inner(entity)
        }
    }
    pub trait HistoryKind {}
}

/// A supported output kind with storage owned by its resource.
///
/// Reading only projects an already prepared record into its storage. It does not produce data, register demand, or access other resources.
pub trait Output: private::OutputKind + 'static {
    type Storage: 'static;
    type Record: Copy + 'static;
    type Read<'a>
    where
        Self: 'a;

    fn read<'a>(storage: Ref<'a, Self::Storage>, record: Self::Record) -> Option<Self::Read<'a>>;
}

/// An output kind whose producer can retain records and their referenced storage across a production batch.
///
/// The storage adapter keeps the frozen record's payload alive and excludes it from writable slots until a later batch releases that record.
pub trait HistoryOutput: Output + private::HistoryKind {}

/// Successfully published data and its input and publication versions.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PublishedOutput<R: Copy> {
    pub(crate) record: R,
    pub(crate) input_version: u64,
    pub(crate) version: u64,
}

/// Copyable metadata used by storage adapters to manage payload ownership.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OutputState<R: Copy> {
    pub(crate) input_version: u64,
    pub(crate) current: Option<PublishedOutput<R>>,
    pub(crate) previous: Option<PublishedOutput<R>>,
    pub(crate) current_available: bool,
    pub(crate) retained: bool,
    pub(crate) published_in_batch: bool,
    requests: usize,
    history_requests: usize,
}

impl<R: Copy> Default for OutputState<R> {
    fn default() -> Self {
        Self {
            input_version: 0,
            current: None,
            previous: None,
            current_available: false,
            retained: false,
            published_in_batch: false,
            requests: 0,
            history_requests: 0,
        }
    }
}

impl<R: Copy> OutputState<R> {
    fn independent_current(self) -> Option<PublishedOutput<R>> {
        if self.requests != 0
            || self.history_requests != 0
            || self.retained
            || self.previous.is_some()
            || !self.current_available
        {
            return None;
        }
        self.current
            .filter(|current| current.input_version == self.input_version)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OutputStoreError {
    Allocation,
    Capacity { capacity: usize },
    Missing(Entity),
    StaleInput,
    PublicationExhausted,
}

/// Prepared output records and their uniquely owned payload storage.
///
/// Reads borrow the storage for the lifetime of the returned view. Missing or invalidated current data returns `None`; reads do not request production or allocate memory.
/// Component-declared output dependencies invalidate their consumers according to the registered View's visual or layout policy.
pub struct Outputs<T: Output> {
    driver: T::Driver,
    storage: RefCell<T::Storage>,
    records: RefCell<HashMap<Entity, OutputState<T::Record>, FxBuildHasher>>,
    next_publication: Cell<u64>,
    batch_depth: Cell<usize>,
    batch_id: Cell<u64>,
}

impl<T: Output> Outputs<T> {
    pub(crate) fn driver(&self) -> T::Driver {
        self.driver
    }

    pub(crate) fn is_requested(&self, entity: Entity) -> bool {
        T::is_requested(self, entity)
    }

    pub(crate) fn is_requested_inner(&self, entity: Entity) -> bool {
        self.state(entity)
            .is_some_and(|state| state.requests != 0 || state.history_requests != 0)
    }

    pub(crate) fn has_requests(&self) -> bool {
        T::has_requests(self)
    }

    pub(crate) fn has_requests_inner(&self) -> bool {
        self.records
            .borrow()
            .values()
            .any(|state| state.requests != 0 || state.history_requests != 0)
    }

    fn set_demand(
        &self,
        entity: Entity,
        requests: usize,
        history_requests: usize,
    ) -> Result<(), OutputStoreError> {
        if self.state(entity).is_none() {
            if requests == 0 && history_requests == 0 {
                return Ok(());
            }
            self.reserve(1)?;
        }
        let mut records = self.records.borrow_mut();
        let state = Self::entry(&mut records, entity)?;
        let requested = state.requests != 0 || state.history_requests != 0;
        state.requests = requests;
        state.history_requests = history_requests;
        Self::retain_state(state, history_requests != 0);
        if requested != (requests != 0 || history_requests != 0) {
            state.current_available = false;
        }
        Ok(())
    }

    pub(crate) fn with_driver(storage: T::Storage, driver: T::Driver) -> Self {
        Self {
            driver,
            storage: RefCell::new(storage),
            records: RefCell::new(HashMap::default()),
            next_publication: Cell::new(1),
            batch_depth: Cell::new(0),
            batch_id: Cell::new(0),
        }
    }

    /// Borrow the current successfully prepared result for the complete entity identity.
    pub fn get(&self, entity: Entity) -> Option<T::Read<'_>> {
        let state = self.state(entity)?;
        let current = state.current?;
        if !state.current_available || current.input_version != state.input_version {
            return None;
        }
        T::read(self.storage.try_borrow().ok()?, current.record)
    }

    /// Grow only the metadata capacity; production and reads never grow it implicitly.
    pub(crate) fn reserve(&self, additional: usize) -> Result<(), OutputStoreError> {
        self.records
            .borrow_mut()
            .try_reserve(additional)
            .map_err(|_| OutputStoreError::Allocation)
    }

    pub(crate) fn storage(&self) -> Ref<'_, T::Storage> {
        self.storage.borrow()
    }

    /// The adapter releases this borrow before calling any consumer or producer callback.
    pub(crate) fn storage_mut(&self) -> RefMut<'_, T::Storage> {
        self.storage.borrow_mut()
    }

    pub(crate) fn try_storage_mut(&self) -> Option<RefMut<'_, T::Storage>> {
        self.storage.try_borrow_mut().ok()
    }

    pub(crate) fn try_storage(&self) -> Option<Ref<'_, T::Storage>> {
        self.storage.try_borrow().ok()
    }

    pub(crate) fn independent_current(&self, entity: Entity) -> Option<PublishedOutput<T::Record>> {
        if self.batch_depth.get() != 0 {
            return None;
        }
        self.records
            .try_borrow()
            .ok()?
            .get(&entity)?
            .independent_current()
    }

    /// Detach storage through a callback that performs only local validation and moves. Return discarded payloads to the caller for destruction after these borrows end.
    pub(crate) fn take_independent<R>(
        &self,
        entity: Entity,
        publication: u64,
        detach: impl FnOnce(&mut T::Storage, T::Record) -> Option<R>,
    ) -> Option<R> {
        if self.batch_depth.get() != 0 {
            return None;
        }
        let mut records = self.records.try_borrow_mut().ok()?;
        let current = records.get(&entity)?.independent_current()?;
        if current.version != publication {
            return None;
        }
        let mut storage = self.storage.try_borrow_mut().ok()?;
        let value = detach(&mut storage, current.record)?;
        records.remove(&entity);
        Some(value)
    }

    pub(crate) fn state(&self, entity: Entity) -> Option<OutputState<T::Record>> {
        self.records.borrow().get(&entity).copied()
    }

    /// Register an input version and return the prior metadata for payload reconciliation.
    ///
    /// Changed inputs immediately hide current data without discarding its last successful record. A producer with history keeps that record's payload intact; other producers may reclaim it after detaching the writable payload.
    pub(crate) fn prepare(
        &self,
        entity: Entity,
        input_version: u64,
    ) -> Result<Option<OutputState<T::Record>>, OutputStoreError> {
        let mut records = self.records.borrow_mut();
        let previous = records.get(&entity).copied();
        let state = Self::entry(&mut records, entity)?;
        if state.input_version != input_version {
            state.input_version = input_version;
            state.current_available = false;
            state.published_in_batch = false;
        }
        Ok(previous)
    }

    /// Publish completed data without changing this batch's frozen history.
    ///
    /// Returning the replaced metadata lets the storage adapter release records that are no longer current or retained. Stale production cannot replace a newer input version.
    pub(crate) fn publish(
        &self,
        entity: Entity,
        input_version: u64,
        record: T::Record,
    ) -> Result<OutputState<T::Record>, OutputStoreError> {
        let mut records = self.records.borrow_mut();
        let state = records
            .get_mut(&entity)
            .ok_or(OutputStoreError::Missing(entity))?;
        if state.input_version != input_version {
            return Err(OutputStoreError::StaleInput);
        }
        let version = self.next_publication.get();
        let next = version
            .checked_add(1)
            .ok_or(OutputStoreError::PublicationExhausted)?;
        let previous = *state;
        state.current = Some(PublishedOutput {
            record,
            input_version,
            version,
        });
        state.current_available = true;
        state.published_in_batch = true;
        self.next_publication.set(next);
        Ok(previous)
    }

    /// Revalidate equal records without advancing their publication version.
    pub(crate) fn publish_changed(
        &self,
        entity: Entity,
        record: T::Record,
    ) -> Result<(), OutputStoreError>
    where
        T::Record: PartialEq,
    {
        let state = self
            .state(entity)
            .ok_or(OutputStoreError::Missing(entity))?;
        if state
            .current
            .is_some_and(|current| current.record == record)
            && self.revalidate_current(entity, state.input_version)
        {
            return Ok(());
        }
        let input_version = state
            .input_version
            .checked_add(1)
            .ok_or(OutputStoreError::PublicationExhausted)?;
        self.prepare(entity, input_version)?;
        self.publish(entity, input_version, record)?;
        Ok(())
    }

    /// Hide current data before its writable payload is detached or its production fails.
    pub(crate) fn invalidate(&self, entity: Entity) -> bool {
        T::invalidate_record(self, entity)
    }

    pub(crate) fn invalidate_inner(&self, entity: Entity) -> bool {
        let mut records = self.records.borrow_mut();
        let Some(state) = records.get_mut(&entity) else {
            return false;
        };
        state.current_available = false;
        state.published_in_batch = false;
        true
    }

    /// Clear incompatible or released payload records while preserving the entity's input and history demand.
    pub(crate) fn reset(&self, entity: Entity) -> Option<OutputState<T::Record>> {
        let mut records = self.records.borrow_mut();
        let state = records.get_mut(&entity)?;
        let previous = *state;
        state.current = None;
        state.previous = None;
        state.current_available = false;
        state.published_in_batch = false;
        Some(previous)
    }

    /// Discard payload references after replacing or trimming the owned storage, retaining demand.
    pub(crate) fn reset_all(&self) {
        self.reset_where(|_| true);
    }

    pub(crate) fn reset_where(&self, mut reset: impl FnMut(Entity) -> bool) {
        for (&entity, state) in self.records.borrow_mut().iter_mut() {
            if !reset(entity) {
                continue;
            }
            state.current = None;
            state.previous = None;
            state.current_available = false;
            state.published_in_batch = false;
        }
    }

    pub(crate) fn revalidate_current(&self, entity: Entity, input_version: u64) -> bool {
        let mut records = self.records.borrow_mut();
        let Some(state) = records.get_mut(&entity) else {
            return false;
        };
        if state.input_version != input_version
            || !state
                .current
                .is_some_and(|current| current.input_version == input_version)
        {
            return false;
        }
        state.current_available = true;
        true
    }

    /// Freeze history once for an outer production batch; nested rendering shares that history.
    pub(crate) fn begin_batch(&self) -> OutputBatch<'_, T> {
        T::begin_batch_records(self);
        OutputBatch { outputs: self }
    }

    pub(crate) fn begin_batch_records_inner(&self) {
        let depth = self.batch_depth.get();
        if depth == 0 {
            self.batch_id.set(self.batch_id.get().wrapping_add(1));
            for state in self.records.borrow_mut().values_mut() {
                let previous = if state.retained { state.current } else { None };
                if state.previous.map(|output| output.version)
                    != previous.map(|output| output.version)
                {
                    state.previous = previous;
                }
                state.published_in_batch = false;
            }
        }
        self.batch_depth.set(depth + 1);
    }

    pub(crate) fn batch_id(&self) -> u64 {
        self.batch_id.get()
    }

    /// Remove the entity's records; its adapter releases the returned payload references.
    pub(crate) fn release(&self, entity: Entity) -> Option<OutputState<T::Record>> {
        self.records.borrow_mut().remove(&entity)
    }

    pub(crate) fn retain_entities(&self, mut keep: impl FnMut(Entity) -> bool) {
        self.records.borrow_mut().retain(|entity, state| {
            state.requests != 0 || state.history_requests != 0 || keep(*entity)
        });
    }

    fn retain_state(state: &mut OutputState<T::Record>, retained: bool) {
        if state.retained != retained {
            state.retained = retained;
            state.previous = None;
            if retained && !state.current_available {
                state.current = None;
            }
        }
    }

    fn entry(
        records: &mut HashMap<Entity, OutputState<T::Record>, FxBuildHasher>,
        entity: Entity,
    ) -> Result<&mut OutputState<T::Record>, OutputStoreError> {
        if !records.contains_key(&entity) && records.len() == records.capacity() {
            return Err(OutputStoreError::Capacity {
                capacity: records.capacity(),
            });
        }
        Ok(records.entry(entity).or_default())
    }
}

impl<T: Output<Driver = ()>> Outputs<T> {
    pub(crate) fn new(storage: T::Storage) -> Self {
        Self::with_driver(storage, ())
    }
}

impl<T: HistoryOutput> Outputs<T> {
    /// Borrow the previous successful result frozen for the active production batch.
    pub fn previous(&self, entity: Entity) -> Option<T::Read<'_>> {
        let state = self.state(entity)?;
        if !state.retained {
            return None;
        }
        T::read(self.storage.try_borrow().ok()?, state.previous?.record)
    }

    /// Change history demand and return the metadata whose payload pins may need reconciliation.
    #[cfg(test)]
    pub(crate) fn set_retained(
        &self,
        entity: Entity,
        retained: bool,
    ) -> Result<OutputState<T::Record>, OutputStoreError> {
        let mut records = self.records.borrow_mut();
        let state = Self::entry(&mut records, entity)?;
        let previous = *state;
        Self::retain_state(state, retained);
        Ok(previous)
    }
}

#[must_use = "keep the batch guard alive until every output consumer has finished"]
pub(crate) struct OutputBatch<'a, T: Output> {
    outputs: &'a Outputs<T>,
}

impl<T: Output> Drop for OutputBatch<'_, T> {
    fn drop(&mut self) {
        self.outputs
            .batch_depth
            .set(self.outputs.batch_depth.get() - 1);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ui/outputs.rs"]
mod tests;
