//! Model instances whose fields live outside Rust, in a host such as the
//! bytecode VM: the host keeps the values and their observers, and a native
//! root runs its transactions, so an update is accepted, rejected, nested
//! and published exactly as a declared model's is.

use alloc::rc::Rc;

use super::{
    Model, ModelHandle, ModelItemId, ModelMethods, ModelRef, ModelWatch, OwnedModel, OwnedStorage,
    RegisteredModel,
};
use crate::core::reactive::ModelSource;

/// What a native root asks of the host that keeps a dynamic instance's
/// fields.
#[doc(hidden)]
pub trait ErasedModelHost {
    /// Notify the observers of the fields written since the last publish:
    /// the root accepted the update that wrote them.
    fn publish(&self);
}

/// The value a dynamic instance's root holds: only its host, as the fields
/// live there.
#[doc(hidden)]
pub struct DynRoot {
    host: Rc<dyn ErasedModelHost>,
}

/// The observation sources of a dynamic instance: its host, which publishes
/// the per-field sources it keeps.
#[doc(hidden)]
pub struct DynSources(Option<Rc<dyn ErasedModelHost>>);

impl AsRef<[ModelSource]> for DynSources {
    fn as_ref(&self) -> &[ModelSource] {
        &[]
    }
}

#[doc(hidden)]
pub struct DynHandle(ModelRef<DynRoot>);

impl Clone for DynHandle {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl ModelHandle for DynHandle {
    type Data = DynRoot;

    fn access(&self) -> &ModelRef<DynRoot> {
        &self.0
    }
}

#[doc(hidden)]
pub struct DynOwned(OwnedStorage<DynRoot>);

impl From<DynRoot> for DynOwned {
    fn from(value: DynRoot) -> Self {
        Self(OwnedStorage::new(value))
    }
}

impl OwnedModel for DynOwned {
    type Data = DynRoot;

    fn storage(&self) -> &OwnedStorage<DynRoot> {
        &self.0
    }

    fn storage_mut(&mut self) -> &mut OwnedStorage<DynRoot> {
        &mut self.0
    }

    fn into_data(self) -> DynRoot {
        self.0.into_data()
    }
}

impl ModelMethods for DynRoot {
    type DerivedSnapshot = ();
    type DerivedChanges = [bool; 0];
    type DerivedSources = [ModelSource; 0];
    type Events = ();
    type Routes = ();
    type ItemRoutes = ();

    fn derived_snapshot(&self) -> Self::DerivedSnapshot {}

    fn compare_derived(&self, _: &()) -> Self::DerivedChanges {
        []
    }

    fn unchanged_derived() -> Self::DerivedChanges {
        []
    }

    fn derived_sources() -> Self::DerivedSources {
        []
    }

    fn publish_derived(_: &Self::DerivedSources, _: Self::DerivedChanges) {}

    fn take_events(&mut self) -> Self::Events {}

    fn routes() -> Self::Routes {}

    fn retire_routes(_: &Self::Routes) {}

    fn item_routes() -> Self::ItemRoutes {}

    fn retire_item_routes(_: &Self::ItemRoutes) {}

    fn deliver_events(_: &Self::Routes, _: Self::Events, _: Option<(ModelItemId, &())>) {}
}

/// The persistence state of a dynamic instance's root.
#[cfg(feature = "persistence")]
type DynPersistence = super::persistence::DynCandidate;
#[cfg(not(feature = "persistence"))]
type DynPersistence = ();

impl Model for DynRoot {
    type Persistence = DynPersistence;
    type Handle = DynHandle;
    type Owned = DynOwned;
    type Snapshot = ();
    type ObservationChanges = [bool; 0];
    type Sources = DynSources;
    type Change = ();
    type Watches = [ModelWatch; 0];
    type PendingWatches = [bool; 0];
    type Children = ();

    fn handle(access: ModelRef<Self>) -> Self::Handle {
        DynHandle(access)
    }

    fn snapshot(&self) -> Self::Snapshot {}

    fn compare_observed(&self, _: &mut Self::Snapshot) -> Self::ObservationChanges {
        []
    }

    fn unchanged_observed() -> Self::ObservationChanges {
        []
    }

    fn sources() -> Self::Sources {
        DynSources(None)
    }

    fn instance_sources(value: Option<&Self>) -> Self::Sources {
        DynSources(value.map(|value| Rc::clone(&value.host)))
    }

    fn publish(sources: &Self::Sources, _: Self::ObservationChanges) {
        if let Some(host) = &sources.0 {
            host.publish();
        }
    }

    fn watches() -> Self::Watches {
        []
    }

    fn pending_watches() -> Self::PendingWatches {
        []
    }

    fn record_change(_: &mut Self::PendingWatches, _: Self::Change) {}
}

/// A registered dynamic instance. Dropping it retires the registration.
#[doc(hidden)]
pub struct DynModel {
    registration: RegisteredModel<DynRoot>,
}

impl DynModel {
    /// Register an instance in `world` whose fields `host` keeps.
    pub fn register(world: &mut crate::ecs::World, host: Rc<dyn ErasedModelHost>) -> Self {
        let (registration, _) = super::register(world, DynRoot { host });
        Self { registration }
    }

    /// Whether an update of this instance is running: a write now joins it.
    pub fn is_updating(&self) -> bool {
        self.registration.root.updating.get()
    }

    /// Whether [`update`](Self::update) would run instead of panicking: the
    /// instance is alive and healthy, writes are allowed here, and no update
    /// is running.
    pub fn ready(&self, write: bool) -> bool {
        super::ModelAccess::ready(&*self.registration.root, write)
    }

    /// Make updates of this instance mark `candidate` (none: no candidate),
    /// as an update marks its root's own; returns the previous one.
    #[cfg(feature = "persistence")]
    pub fn set_candidate(
        &self,
        candidate: Option<Rc<super::Candidate>>,
    ) -> Option<Rc<super::Candidate>> {
        self.registration.root.persistence.replace(candidate)
    }

    /// Run one update: `run` writes the host's fields and says whether the
    /// update is accepted. An accepted update publishes through the host; a
    /// rejected one keeps its writes and publishes nothing.
    ///
    /// # Panics
    ///
    /// When [`ready(true)`](Self::ready) is false.
    pub fn update(&self, run: impl FnOnce() -> bool) {
        let mut run = Some(run);
        super::ModelAccess::update(&*self.registration.root, &mut |_| {
            run.take().expect("model access called more than once")().then_some(())
        });
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::{DynModel, ErasedModelHost};
    use alloc::rc::Rc;
    use core::cell::Cell;

    #[derive(Default)]
    struct Host(Cell<u32>);

    impl ErasedModelHost for Host {
        fn publish(&self) {
            self.0.set(self.0.get() + 1);
        }
    }

    #[test]
    fn accepted_updates_publish_once_and_rejected_ones_never() {
        let mut app = crate::app::App::headless(32, 32);
        let host = Rc::new(Host::default());
        let model = DynModel::register(&mut app.world, host.clone());
        assert!(model.ready(true));
        model.update(|| {
            assert!(model.is_updating());
            assert!(!model.ready(true), "an update is running");
            true
        });
        assert_eq!(host.0.get(), 1);
        model.update(|| false);
        assert_eq!(host.0.get(), 1, "a rejected update publishes nothing");
        assert!(!model.is_updating());
        crate::core::model::with_model_read_only(|| assert!(!model.ready(true)));
    }
}
