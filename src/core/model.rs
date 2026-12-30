//! Registered model instances, typed projections, and retained transaction storage.

use alloc::boxed::Box;
use alloc::rc::Rc;
use core::cell::{Cell, RefCell};

use crate::ecs::world::WorldId;

pub(crate) mod collection;
mod dynamic;
mod identity;
pub mod inspect;
mod list;
mod map;
mod owned;
mod persistence;
mod projection;
mod set;
mod tree;

pub use collection::{CollectionError, CollectionLoadError, ModelItemEffect, ModelItemId};
pub use inspect::{InspectError, InspectFieldInfo, InspectFieldKind, InspectModel, InspectVal};
pub use list::ModelList;
#[doc(hidden)]
pub use list::{ModelListEntries, ModelListHandle, ModelListOwned};
pub use map::ModelMap;
#[doc(hidden)]
pub use map::{ModelMapHandle, ModelMapOwned};
pub use set::ModelSet;
#[doc(hidden)]
pub use set::{ModelSetHandle, ModelSetOwned};

#[doc(hidden)]
pub use dynamic::{
    DYN_MAX_DEPTH, DynChildInit, DynModel, DynNode, DynOwned, DynRoot, DynStep, ErasedModelHost,
};
#[doc(hidden)]
pub use identity::ModelRef;
#[doc(hidden)]
pub use owned::{OwnedModel, OwnedStorage};
#[cfg(feature = "persistence")]
#[doc(hidden)]
pub use persistence::Candidate;
#[doc(hidden)]
pub use persistence::{ModelRegistration, PersistModel, PersistenceState};
#[cfg(feature = "persistence")]
pub(crate) use persistence::{PersistenceEndpoint, PersistenceTarget};
#[doc(hidden)]
pub use projection::{ModelChildField, ModelPath, ModelPathThen};
#[doc(hidden)]
pub use tree::{ChildNode, ModelChildren};

/// Derived observations declared by a model's inherent implementation.
#[doc(hidden)]
pub trait ModelMethods: Sized {
    type DerivedSnapshot;
    type DerivedChanges: Copy + AsRef<[bool]>;
    type DerivedSources: AsRef<[crate::core::reactive::ModelSource]>;
    type Events;
    type Routes;
    type ItemRoutes;

    #[doc(hidden)]
    fn derived_snapshot(&self) -> Self::DerivedSnapshot;

    #[doc(hidden)]
    fn compare_derived(&self, before: &Self::DerivedSnapshot) -> Self::DerivedChanges;

    #[doc(hidden)]
    fn unchanged_derived() -> Self::DerivedChanges;

    #[doc(hidden)]
    fn derived_sources() -> Self::DerivedSources;

    #[doc(hidden)]
    fn publish_derived(sources: &Self::DerivedSources, changes: Self::DerivedChanges);

    #[doc(hidden)]
    fn take_events(&mut self) -> Self::Events;

    #[doc(hidden)]
    fn routes() -> Self::Routes;

    #[doc(hidden)]
    fn retire_routes(routes: &Self::Routes);

    #[doc(hidden)]
    fn item_routes() -> Self::ItemRoutes;

    #[doc(hidden)]
    fn retire_item_routes(routes: &Self::ItemRoutes);

    #[doc(hidden)]
    fn deliver_events(
        routes: &Self::Routes,
        events: Self::Events,
        item: Option<(ModelItemId, &Self::ItemRoutes)>,
    );
}

/// A model declares that it produces one effect type.
pub trait Produces<E>: Model {
    #[doc(hidden)]
    fn route(metadata: &ModelMetadata<Self>) -> &EffectRoute<E>;
}

/// A declared local effect that can be aggregated by a containing collection.
#[doc(hidden)]
pub trait ItemEffectSource<E>: Produces<E> {
    fn item_route(routes: &Self::ItemRoutes) -> &EffectRoute<ModelItemEffect<E>>;
}

/// Registration failure for an effect consumer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectRegistrationError {
    AlreadyRegistered,
}

type EffectHandler<E> = Box<dyn Fn(&E)>;

/// One callback slot for one effect type on one model instance.
#[doc(hidden)]
pub struct EffectRoute<E> {
    handler: RefCell<Option<EffectHandler<E>>>,
    active: Cell<bool>,
}

impl<E> Default for EffectRoute<E> {
    fn default() -> Self {
        Self::new()
    }
}

impl<E> EffectRoute<E> {
    pub const fn new() -> Self {
        Self {
            handler: RefCell::new(None),
            active: Cell::new(false),
        }
    }

    pub fn register(&self, handler: impl Fn(&E) + 'static) -> Result<(), EffectRegistrationError> {
        if self.active.get() || self.handler.borrow().is_some() {
            return Err(EffectRegistrationError::AlreadyRegistered);
        }
        *self.handler.borrow_mut() = Some(Box::new(handler));
        Ok(())
    }

    pub fn retire(&self) {
        self.active.set(false);
        let handler = self.handler.borrow_mut().take();
        drop(handler);
    }

    pub fn deliver(&self, event: &E) {
        assert!(
            !self.active.get(),
            "effect consumer cannot recursively deliver"
        );
        let Some(handler) = self.handler.borrow_mut().take() else {
            return;
        };
        self.active.set(true);
        struct Restore<'a, E> {
            route: &'a EffectRoute<E>,
            handler: Option<EffectHandler<E>>,
        }
        impl<E> Drop for Restore<'_, E> {
            fn drop(&mut self) {
                if self.route.active.replace(false) {
                    *self.route.handler.borrow_mut() = self.handler.take();
                }
            }
        }
        let restore = Restore {
            route: self,
            handler: Some(handler),
        };
        let _read_only = crate::core::reactive::ModelReadOnlyGuard::enter();
        (restore.handler.as_ref().expect("effect handler"))(event);
    }
}

/// A model type that can create its generated instance handle.
pub trait Model: ModelMethods + Sized + 'static {
    type Handle: ModelHandle<Data = Self>;
    type Owned: OwnedModel<Data = Self> + From<Self>;
    type Snapshot;
    type ObservationChanges: Copy + AsRef<[bool]>;
    type Sources: AsRef<[crate::core::reactive::ModelSource]>;
    type Change: Copy;
    type Watches: AsRef<[ModelWatch]>;
    type PendingWatches: Copy + AsRef<[bool]> + AsMut<[bool]>;
    type Children: ModelChildren<Self>;
    #[doc(hidden)]
    type Persistence: PersistenceState;
    /// Whether registering this model installs a host singleton handle resource in `World`.
    const IS_SINGLETON: bool = false;

    #[doc(hidden)]
    fn handle(access: ModelRef<Self>) -> Self::Handle;

    #[doc(hidden)]
    fn snapshot(&self) -> Self::Snapshot;

    #[doc(hidden)]
    fn compare_observed(&self, snapshot: &mut Self::Snapshot) -> Self::ObservationChanges;

    #[doc(hidden)]
    fn unchanged_observed() -> Self::ObservationChanges;

    #[doc(hidden)]
    fn sources() -> Self::Sources;

    #[doc(hidden)]
    fn publish(sources: &Self::Sources, changes: Self::ObservationChanges);

    #[doc(hidden)]
    fn watches() -> Self::Watches;

    #[doc(hidden)]
    fn pending_watches() -> Self::PendingWatches;

    #[doc(hidden)]
    fn record_change(pending: &mut Self::PendingWatches, change: Self::Change);
}

/// Maps a declaration type to the value stored by a bound callback or component.
pub trait BindType {
    type Shared: SharedValue;
}

/// World resource holding the active handle of a host-singleton [`Model`].
///
/// Installed automatically when registering a model with `M::IS_SINGLETON == true`
/// (e.g. `#[model(export, singleton)]`).
#[doc(hidden)]
pub struct HostSingletonModel<M: Model> {
    handle: M::Handle,
}

impl<M: Model> HostSingletonModel<M> {
    pub fn new(handle: M::Handle) -> Self {
        Self { handle }
    }

    pub fn handle(&self) -> &M::Handle {
        &self.handle
    }
}

/// An invalid registered model identity captured by a binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub enum ModelOwnerError {
    RegistrationEnded,
    MixedOwners,
    ForeignOwner,
}

#[derive(Clone, Copy)]
enum OwnerState {
    Unbound,
    Bound(WorldId),
    Invalid(ModelOwnerError),
}

/// Opaque ownership requirements contributed by a captured shared value.
#[derive(Clone, Copy)]
#[doc(hidden)]
pub struct BindingOwner(OwnerState);

impl BindingOwner {
    /// A shared value with no registered model ownership requirement.
    #[doc(hidden)]
    pub const fn unbound() -> Self {
        Self(OwnerState::Unbound)
    }

    /// Capture a model's current registration identity without retaining its cell.
    #[doc(hidden)]
    pub fn registered<H: ModelHandle>(handle: &H) -> Self {
        match try_registered_owner(handle) {
            Some(owner) => Self(OwnerState::Bound(owner)),
            None => Self(OwnerState::Invalid(ModelOwnerError::RegistrationEnded)),
        }
    }

    pub(crate) fn merge(self, other: Self) -> Self {
        match (self.0, other.0) {
            (OwnerState::Invalid(_), _) => self,
            (_, OwnerState::Invalid(_)) | (OwnerState::Unbound, _) => other,
            (OwnerState::Bound(left), OwnerState::Bound(right)) if left != right => {
                Self(OwnerState::Invalid(ModelOwnerError::MixedOwners))
            }
            _ => self,
        }
    }

    pub(crate) fn check(self, owner: WorldId) -> Result<(), ModelOwnerError> {
        match self.0 {
            OwnerState::Invalid(error) => Err(error),
            OwnerState::Bound(required) if required != owner => Err(ModelOwnerError::ForeignOwner),
            OwnerState::Unbound | OwnerState::Bound(_) => Ok(()),
        }
    }

    /// Validate a captured owner during a framework extension's command commit.
    #[doc(hidden)]
    pub fn check_world(self, world: &crate::ecs::World) -> Result<(), ModelOwnerError> {
        self.check(world.id())
    }

    pub(crate) fn is_invalid(self) -> bool {
        matches!(self.0, OwnerState::Invalid(_))
    }
}

/// A cheap, instance-preserving value accepted by generated binding captures.
pub trait SharedValue: Clone {
    #[doc(hidden)]
    fn binding_owner(&self) -> BindingOwner;

    #[doc(hidden)]
    fn callback_ready(&self) -> bool {
        true
    }

    #[doc(hidden)]
    fn assert_registered_owner(&self) {
        match self.binding_owner().0 {
            OwnerState::Unbound => {}
            OwnerState::Bound(owner) => assert_eq!(
                Some(owner),
                crate::core::reactive::current_world_id(),
                "model belongs to a different App",
            ),
            OwnerState::Invalid(ModelOwnerError::RegistrationEnded) => {
                panic!("model registration is no longer alive")
            }
            OwnerState::Invalid(ModelOwnerError::MixedOwners) => {
                panic!("model bindings belong to different Apps")
            }
            OwnerState::Invalid(ModelOwnerError::ForeignOwner) => {
                panic!("model belongs to a different App")
            }
        }
    }

    fn share(&self) -> Self {
        self.clone()
    }
}

impl<T: BindType> BindType for Option<T> {
    type Shared = Option<T::Shared>;
}

impl<T: SharedValue> SharedValue for Option<T> {
    fn callback_ready(&self) -> bool {
        self.as_ref().is_none_or(SharedValue::callback_ready)
    }
    fn binding_owner(&self) -> BindingOwner {
        self.as_ref()
            .map_or(BindingOwner::unbound(), SharedValue::binding_owner)
    }
}

/// A named revision source owned by one registered model instance.
#[doc(hidden)]
pub struct ModelWatch {
    revision: Cell<u64>,
    source: crate::core::reactive::ModelSource,
}

/// One explicit View subscription to a registered model source.
#[doc(hidden)]
pub struct ModelSubscription {
    _consumer: Option<crate::core::reactive::ViewSubscription>,
}

impl ModelSubscription {
    pub(crate) fn into_consumer(self) -> Option<crate::core::reactive::ViewSubscription> {
        self._consumer
    }

    /// Fill one statically declared View observation slot without subscribing.
    #[doc(hidden)]
    pub const fn inert() -> Self {
        Self { _consumer: None }
    }
}

/// Dirty scope selected by the View that owns a model subscription.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelInvalidation {
    Visual,
    Layout,
}

impl Default for ModelWatch {
    fn default() -> Self {
        Self::new()
    }
}

impl ModelWatch {
    pub const fn new() -> Self {
        Self {
            revision: Cell::new(0),
            source: crate::core::reactive::ModelSource::new(),
        }
    }

    pub fn revision(&self) -> u64 {
        self.source.track();
        self.revision.get()
    }

    pub fn publish(&self) {
        self.revision.set(self.revision.get().wrapping_add(1));
        self.source.notify();
    }

    fn register_owner(&self, owner: WorldId) {
        self.source.register_owner(owner);
    }

    fn retire(&self) {
        self.source.retire();
    }

    fn can_reactivate(&self, owner: WorldId) -> bool {
        self.source.can_reactivate(owner)
    }

    fn reactivate(&self, owner: WorldId) {
        self.revision.set(0);
        self.source.register_owner(owner);
    }

    fn subscribe_view(
        &self,
        owner: WorldId,
        entity: crate::ecs::Entity,
        invalidation: ModelInvalidation,
    ) -> crate::core::reactive::ViewSubscription {
        match invalidation {
            ModelInvalidation::Visual => self.source.subscribe_visual_widget(owner, entity),
            ModelInvalidation::Layout => self.source.subscribe_widget(owner, entity),
        }
    }
}

impl<T: 'static> BindType for crate::core::reactive::Signal<T> {
    type Shared = Self;
}

impl<T: 'static> SharedValue for crate::core::reactive::Signal<T> {
    fn binding_owner(&self) -> BindingOwner {
        BindingOwner::unbound()
    }
}

impl<T: 'static> BindType for crate::core::reactive::Computed<T> {
    type Shared = Self;
}

impl<T: 'static> SharedValue for crate::core::reactive::Computed<T> {
    fn binding_owner(&self) -> BindingOwner {
        BindingOwner::unbound()
    }
}

/// Observation and effect state belonging to one registered model identity.
#[doc(hidden)]
pub struct ModelMetadata<M: Model> {
    owner: WorldId,
    lifetime: identity::ModelLifetime,
    sources: M::Sources,
    derived_sources: M::DerivedSources,
    watches: M::Watches,
    routes: M::Routes,
    children: M::Children,
    transaction: RefCell<tree::ModelTransaction<M>>,
}

type ModelUpdate<'a, M> = dyn FnMut(&mut M) -> Option<<M as Model>::Change> + 'a;

/// Borrowed access to a registered model's data and identity.
/// Each callback runs synchronously once while its references remain borrowed.
#[doc(hidden)]
pub trait ModelAccess<M: Model> {
    fn generation(&self) -> Option<u64>;

    fn binding_owner(&self) -> BindingOwner;

    #[cfg(feature = "persistence")]
    fn erased_identity(self: Rc<Self>) -> Rc<dyn core::any::Any>;

    #[cfg(feature = "persistence")]
    fn persistence_registration_error(&self) -> Option<crate::core::persistence::PersistenceError> {
        None
    }

    fn read(&self, read: &mut dyn FnMut(&M, &ModelMetadata<M>));

    fn update(&self, update: &mut ModelUpdate<'_, M>);

    fn metadata(&self, read: &mut dyn FnMut(&ModelMetadata<M>));

    /// Whether a read (or, with `write`, an update) would pass every
    /// runtime assertion of [`read`](Self::read) / [`update`](Self::update).
    fn ready(&self, write: bool) -> bool;
}

/// The registered owner of one statically declared model tree.
#[doc(hidden)]
pub struct ModelRoot<M: Model> {
    value: RefCell<M>,
    metadata: ModelMetadata<M>,
    poisoned: Cell<bool>,
    updating: Cell<bool>,
    persistence: M::Persistence,
}

impl<M: Model> ModelRoot<M> {
    fn new(owner: WorldId, mut value: M) -> Rc<Self> {
        Rc::new_cyclic(|root| {
            let metadata = ModelMetadata::register::<M, projection::RootPath>(
                root,
                BindingOwner(OwnerState::Bound(owner)),
                projection::RootPath,
                Some(&mut value),
            );
            Self {
                value: RefCell::new(value),
                metadata,
                poisoned: Cell::new(false),
                updating: Cell::new(false),
                persistence: M::Persistence::default(),
            }
        })
    }

    fn ready_path<P: ModelPath<M>>(&self, path: &P, write: bool) -> bool {
        let owner = self.metadata.owner;
        if self.generation().is_none() || self.poisoned.get() {
            return false;
        }
        if !write {
            return crate::core::reactive::current_model_read_owner().is_none_or(|a| a == owner)
                && self.value.try_borrow().is_ok();
        }
        crate::core::reactive::model_writes_allowed()
            && crate::core::reactive::current_world_id().is_none_or(|a| a == owner)
            && !self.updating.get()
            && path.metadata(&self.metadata, |metadata| metadata.children.is_writable())
            && self.value.try_borrow_mut().is_ok()
    }

    /// [`ready_path`](Self::ready_path) for a write, without the check
    /// that no list on the path is being iterated.
    fn can_update(&self) -> bool {
        self.generation().is_some()
            && !self.poisoned.get()
            && crate::core::reactive::model_writes_allowed()
            && crate::core::reactive::current_world_id().is_none_or(|a| a == self.metadata.owner)
            && !self.updating.get()
            && self.value.try_borrow_mut().is_ok()
    }

    fn assert_active(&self) {
        assert!(
            self.generation().is_some(),
            "model registration is no longer alive"
        );
    }
}

pub(crate) struct RegisteredModel<M: Model> {
    root: Rc<ModelRoot<M>>,
}

impl<M: Model> Drop for RegisteredModel<M> {
    fn drop(&mut self) {
        self.root.metadata.retire();
    }
}

struct UpdateGuard<'a, M: Model> {
    poisoned: &'a Cell<bool>,
    updating: &'a Cell<bool>,
    metadata: &'a ModelMetadata<M>,
    committed: bool,
}

impl<M: Model> Drop for UpdateGuard<'_, M> {
    fn drop(&mut self) {
        if !self.committed {
            self.poisoned.set(true);
        }
        self.metadata.discard();
        self.updating.set(false);
    }
}

impl<M: Model> ModelAccess<M> for ModelRoot<M> {
    #[cfg(feature = "persistence")]
    fn erased_identity(self: Rc<Self>) -> Rc<dyn core::any::Any> {
        self
    }

    #[cfg(feature = "persistence")]
    fn persistence_registration_error(&self) -> Option<crate::core::persistence::PersistenceError> {
        self.persistence.registration_error()
    }

    fn generation(&self) -> Option<u64> {
        self.metadata.lifetime.current()
    }

    fn binding_owner(&self) -> BindingOwner {
        if self.generation().is_some() {
            BindingOwner(OwnerState::Bound(self.metadata.owner))
        } else {
            BindingOwner(OwnerState::Invalid(ModelOwnerError::RegistrationEnded))
        }
    }

    fn read(&self, read: &mut dyn FnMut(&M, &ModelMetadata<M>)) {
        self.assert_active();
        if let Some(active) = crate::core::reactive::current_model_read_owner() {
            assert_eq!(
                active, self.metadata.owner,
                "model belongs to a different App"
            );
        }
        assert!(
            !self.poisoned.get(),
            "model was poisoned by a failed update"
        );
        let value = self
            .value
            .try_borrow()
            .expect("model is already mutably borrowed");
        read(&value, &self.metadata);
    }

    fn update(&self, update: &mut ModelUpdate<'_, M>) {
        self.update_path(&projection::RootPath, update);
    }

    fn metadata(&self, read: &mut dyn FnMut(&ModelMetadata<M>)) {
        self.assert_active();
        read(&self.metadata);
    }

    fn ready(&self, write: bool) -> bool {
        self.ready_path(&projection::RootPath, write)
    }
}

impl<M: Model> ModelRoot<M> {
    fn begin_transaction(&self, value: &M) -> UpdateGuard<'_, M> {
        assert!(!self.updating.replace(true), "model is already updating");
        let guard = UpdateGuard {
            poisoned: &self.poisoned,
            updating: &self.updating,
            metadata: &self.metadata,
            committed: false,
        };
        self.metadata.begin(value);
        guard
    }

    fn update_path<P: ModelPath<M>>(&self, path: &P, update: &mut ModelUpdate<'_, P::Target>) {
        assert!(
            crate::core::reactive::model_writes_allowed(),
            "model updates are not allowed in a read-only callback"
        );
        self.assert_active();
        if let Some(active) = crate::core::reactive::current_world_id() {
            assert_eq!(
                active, self.metadata.owner,
                "model belongs to a different App"
            );
        }
        assert!(
            !self.poisoned.get(),
            "model was poisoned by a failed update"
        );
        assert!(
            path.metadata(&self.metadata, |metadata| metadata.children.is_writable()),
            "model list is being iterated"
        );
        let mut value = self
            .value
            .try_borrow_mut()
            .expect("model is already borrowed");
        let mut guard = self.begin_transaction(&value);
        let mut watches = M::pending_watches();
        let accepted = path.update(&mut value, &mut watches, update);
        self.persistence.changed();
        self.metadata.extract(&mut value);
        self.metadata.finish(&mut value, watches, false);
        self.metadata.capture_after(&value);
        if !accepted {
            drop(value);
            guard.committed = true;
            return;
        }
        drop(value);
        self.metadata.publish();
        guard.committed = true;
        self.metadata.deliver(None);
    }
}

/// A handle to one registered model instance.
pub trait ModelHandle: Clone {
    type Data: Model<Handle = Self>;

    /// Register one consumer for an effect type on this instance.
    ///
    /// Events are borrowed for the duration of the callback. Registration belongs to the Model, not to the composition that installs it. A second consumer for the same type is rejected.
    fn on_effect<E>(&self, handler: impl Fn(&E) + 'static) -> Result<(), EffectRegistrationError>
    where
        Self::Data: Produces<E>,
    {
        let owner = registered_owner(self);
        if let Some(active) = crate::core::reactive::current_world_id() {
            assert_eq!(active, owner, "model belongs to a different App");
        }
        read_metadata(self, owner, |metadata| {
            <Self::Data as Produces<E>>::route(metadata).register(handler)
        })
    }

    #[doc(hidden)]
    fn access(&self) -> &ModelRef<Self::Data>;

    /// Whether a read (or, with `write`, an update) through this handle
    /// would succeed instead of panicking.
    #[doc(hidden)]
    fn ready(&self, write: bool) -> bool {
        self.access()
            .upgrade()
            .is_some_and(|access| access.ready(write))
    }

    #[doc(hidden)]
    fn callback_ready(&self) -> bool {
        self.access().callback_ready()
    }

    #[doc(hidden)]
    fn child<F: ModelChildField<Self::Data>>(&self) -> <F::Child as Model>::Handle {
        read_model(self, |_, metadata| F::node(metadata).handle())
    }

    #[doc(hidden)]
    fn subscribe_observed(
        &self,
        index: usize,
        world: &crate::ecs::World,
        entity: crate::ecs::Entity,
        invalidation: ModelInvalidation,
    ) -> ModelSubscription {
        subscribe_view(
            self,
            index,
            world,
            entity,
            SourceKind::Observed,
            invalidation,
        )
    }

    #[doc(hidden)]
    fn subscribe_derived(
        &self,
        index: usize,
        world: &crate::ecs::World,
        entity: crate::ecs::Entity,
        invalidation: ModelInvalidation,
    ) -> ModelSubscription {
        subscribe_view(
            self,
            index,
            world,
            entity,
            SourceKind::Derived,
            invalidation,
        )
    }

    #[doc(hidden)]
    fn subscribe_watch(
        &self,
        index: usize,
        world: &crate::ecs::World,
        entity: crate::ecs::Entity,
        invalidation: ModelInvalidation,
    ) -> ModelSubscription {
        subscribe_view(self, index, world, entity, SourceKind::Watch, invalidation)
    }

    #[doc(hidden)]
    fn read<R>(&self, read: impl FnOnce(&Self::Data) -> R) -> R {
        read_model(self, |value, _| read(value))
    }

    #[doc(hidden)]
    fn read_observed<R>(&self, index: usize, read: impl FnOnce(&Self::Data) -> R) -> R {
        read_model(self, |value, metadata| {
            metadata.sources.as_ref()[index].track();
            read(value)
        })
    }

    #[doc(hidden)]
    fn read_derived<R>(&self, index: usize, read: impl FnOnce(&Self::Data) -> R) -> R {
        read_model(self, |value, metadata| {
            metadata.derived_sources.as_ref()[index].track();
            read(value)
        })
    }

    #[doc(hidden)]
    fn watch_revision(&self, index: usize) -> u64 {
        read_model(self, |_, metadata| {
            metadata.watches.as_ref()[index].revision()
        })
    }

    #[doc(hidden)]
    fn update(
        &self,
        update: impl FnOnce(&mut Self::Data) -> <Self::Data as Model>::Change,
    ) -> <Self::Data as Model>::Change {
        update_model(self, update, |change| Some(*change))
    }

    #[doc(hidden)]
    fn try_update<E>(
        &self,
        update: impl FnOnce(&mut Self::Data) -> Result<<Self::Data as Model>::Change, E>,
    ) -> Result<<Self::Data as Model>::Change, E> {
        update_model(self, update, |result| result.as_ref().ok().copied())
    }
}

fn read_model<H: ModelHandle, R>(
    handle: &H,
    read: impl FnOnce(&H::Data, &ModelMetadata<H::Data>) -> R,
) -> R {
    let access = handle
        .access()
        .upgrade()
        .expect("model registration is no longer alive");
    let mut read = Some(read);
    let mut result = None;
    access.read(&mut |value, metadata| {
        result = Some(read.take().expect("model access called more than once")(
            value, metadata,
        ));
    });
    result.expect("model access did not call its reader")
}

fn update_model<H: ModelHandle, R>(
    handle: &H,
    update: impl FnOnce(&mut H::Data) -> R,
    accepted_change: impl FnOnce(&R) -> Option<<H::Data as Model>::Change>,
) -> R {
    let access = handle
        .access()
        .upgrade()
        .expect("model registration is no longer alive");
    let mut update = Some((update, accepted_change));
    let mut result = None;
    access.update(&mut |value| {
        let (update, accepted_change) = update.take().expect("model access called more than once");
        let updated = update(value);
        let change = accepted_change(&updated);
        result = Some(updated);
        change
    });
    result.expect("model access did not call its updater")
}

fn read_metadata<H: ModelHandle, R>(
    handle: &H,
    owner: WorldId,
    read: impl FnOnce(&ModelMetadata<H::Data>) -> R,
) -> R {
    let access = handle
        .access()
        .upgrade()
        .expect("model registration is no longer alive");
    let actual = match access.binding_owner().0 {
        OwnerState::Bound(owner) => owner,
        _ => panic!("model registration is no longer alive"),
    };
    assert_eq!(actual, owner, "model belongs to a different App");
    let mut read = Some(read);
    let mut result = None;
    access.metadata(&mut |metadata| {
        result = Some(read.take().expect("model access called more than once")(
            metadata,
        ));
    });
    result.expect("model access did not call its metadata reader")
}

/// Read a component field that may hold one registered model facade.
#[doc(hidden)]
pub trait OptionalModelHandle {
    type Data: Model;

    #[doc(hidden)]
    fn read_optional<R>(&self, read: impl FnOnce(Option<&Self::Data>) -> R) -> R;
}

impl<H: ModelHandle> OptionalModelHandle for Option<H> {
    type Data = H::Data;

    fn read_optional<R>(&self, read: impl FnOnce(Option<&Self::Data>) -> R) -> R {
        match self {
            Some(handle) => handle.read(|value| read(Some(value))),
            None => read(None),
        }
    }
}

/// Run a callback without permitting model writes.
#[doc(hidden)]
pub fn with_model_read_only<R>(run: impl FnOnce() -> R) -> R {
    let _guard = crate::core::reactive::ModelReadOnlyGuard::enter();
    run()
}

#[derive(Clone, Copy)]
enum SourceKind {
    Observed,
    Derived,
    Watch,
}

fn subscribe_source(
    source: &crate::core::reactive::ModelSource,
    owner: WorldId,
    entity: crate::ecs::Entity,
    invalidation: ModelInvalidation,
) -> crate::core::reactive::ViewSubscription {
    match invalidation {
        ModelInvalidation::Visual => source.subscribe_visual_widget(owner, entity),
        ModelInvalidation::Layout => source.subscribe_widget(owner, entity),
    }
}

fn subscribe_view<H: ModelHandle>(
    handle: &H,
    index: usize,
    world: &crate::ecs::World,
    entity: crate::ecs::Entity,
    kind: SourceKind,
    invalidation: ModelInvalidation,
) -> ModelSubscription {
    assert!(
        world.is_alive(entity),
        "visual subscription entity is not alive"
    );
    let consumer = read_metadata(handle, world.id(), |metadata| match kind {
        SourceKind::Observed => subscribe_source(
            &metadata.sources.as_ref()[index],
            world.id(),
            entity,
            invalidation,
        ),
        SourceKind::Derived => subscribe_source(
            &metadata.derived_sources.as_ref()[index],
            world.id(),
            entity,
            invalidation,
        ),
        SourceKind::Watch => {
            metadata.watches.as_ref()[index].subscribe_view(world.id(), entity, invalidation)
        }
    });
    ModelSubscription {
        _consumer: Some(consumer),
    }
}

pub(crate) fn register<M: Model>(
    world: &mut crate::ecs::World,
    value: M,
) -> (RegisteredModel<M>, M::Handle) {
    let _owner = crate::core::reactive::OwnerGuard::enter(world);
    let root = ModelRoot::new(world.id(), value);
    let access: Rc<dyn ModelAccess<M>> = root.clone();
    let handle = M::handle(ModelRef::new(
        &access,
        root.generation().expect("registered model"),
    ));
    (RegisteredModel { root }, handle)
}

pub(crate) fn registered_owner<H: ModelHandle>(handle: &H) -> WorldId {
    try_registered_owner(handle).expect("model registration is no longer alive")
}

pub(crate) fn try_registered_owner<H: ModelHandle>(handle: &H) -> Option<WorldId> {
    let access = handle.access().upgrade()?;
    match access.binding_owner().0 {
        OwnerState::Bound(owner) => Some(owner),
        _ => None,
    }
}

#[cfg(all(test, feature = "std"))]
#[path = "../../tests/unit/core/model/tests.rs"]
mod tests;
