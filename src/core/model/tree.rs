use super::{
    BindingOwner, Model, ModelAccess, ModelMetadata, ModelPath, ModelRef, ModelRoot, OwnedStorage,
    OwnerState,
};
use alloc::rc::{Rc, Weak};
use core::cell::RefCell;

/// Declared child identities and their retained transaction state.
#[doc(hidden)]
pub trait ModelChildren<M: Model>: Sized {
    fn register<R: Model, P: ModelPath<R, Target = M>>(
        root: &Weak<ModelRoot<R>>,
        owner: BindingOwner,
        path: P,
        value: &mut Option<&mut M>,
    ) -> Self;
    fn begin(&self, value: &M);
    fn is_writable(&self) -> bool;
    fn accepts(&self, value: &M) -> bool;
    fn can_rebind(&self, value: &M, owner: BindingOwner) -> bool;
    fn can_activate(&self, value: &M, owner: BindingOwner) -> bool;
    fn activate(&self, value: &mut M, owner: BindingOwner);
    fn extract(&self, value: &mut M);
    fn finish(&self, value: &mut M, reset: bool);
    fn capture_after(&self, value: &M);
    fn publish(&self);
    fn deliver(&self);
    fn discard(&self);
    fn retire(&self);
}

impl<M: Model> ModelChildren<M> for () {
    fn register<R: Model, P: ModelPath<R, Target = M>>(
        _: &Weak<ModelRoot<R>>,
        _: BindingOwner,
        _: P,
        _: &mut Option<&mut M>,
    ) {
    }
    fn begin(&self, _: &M) {}
    fn is_writable(&self) -> bool {
        true
    }
    fn accepts(&self, _: &M) -> bool {
        true
    }
    fn can_rebind(&self, _: &M, _: BindingOwner) -> bool {
        true
    }
    fn can_activate(&self, _: &M, _: BindingOwner) -> bool {
        true
    }
    fn activate(&self, _: &mut M, _: BindingOwner) {}
    fn extract(&self, _: &mut M) {}
    fn finish(&self, _: &mut M, _: bool) {}
    fn capture_after(&self, _: &M) {}
    fn publish(&self) {}
    fn deliver(&self) {}
    fn discard(&self) {}
    fn retire(&self) {}
}

pub(super) struct ModelTransaction<M: Model> {
    observed: Option<M::Snapshot>,
    derived: Option<M::DerivedSnapshot>,
    observed_changes: M::ObservationChanges,
    derived_changes: M::DerivedChanges,
    pending: M::PendingWatches,
    events: Option<M::Events>,
}

impl<M: Model> ModelTransaction<M> {
    fn new(value: Option<&M>) -> Self {
        Self {
            observed: value.map(M::snapshot),
            derived: None,
            observed_changes: M::unchanged_observed(),
            derived_changes: M::unchanged_derived(),
            pending: M::pending_watches(),
            events: None,
        }
    }
}

/// Registered identity and observations for one owned model field.
#[doc(hidden)]
pub struct ChildNode<M: Model> {
    metadata: ModelMetadata<M>,
    access: Rc<dyn ModelAccess<M>>,
}

impl<M: Model> ChildNode<M> {
    pub fn new<R: Model, P: ModelPath<R, Target = M>>(
        root: &Weak<ModelRoot<R>>,
        owner: BindingOwner,
        path: P,
        mut storage: Option<&mut OwnedStorage<M>>,
    ) -> Self {
        let node = Self {
            metadata: ModelMetadata::register::<R, P>(
                root,
                owner,
                path.clone(),
                storage.as_deref_mut().map(|storage| &mut storage.value),
            ),
            access: Rc::new(super::projection::Projection::<R, P> {
                root: root.clone(),
                path,
            }),
        };
        if let Some(storage) = storage {
            storage.identity = Some(node.reference());
            storage.pending = M::pending_watches();
        }
        node
    }

    pub fn metadata(&self) -> &ModelMetadata<M> {
        &self.metadata
    }

    pub fn handle(&self) -> M::Handle {
        M::handle(self.reference())
    }

    pub fn can_activate(&self, storage: &OwnedStorage<M>, owner: BindingOwner) -> bool {
        self.metadata.can_activate(&storage.value, owner)
    }

    pub fn activate(&self, storage: &mut OwnedStorage<M>, owner: BindingOwner) -> bool {
        if !self.can_activate(storage, owner) {
            return false;
        }
        self.activate_prepared(storage, owner);
        self.metadata.begin(&storage.value);
        true
    }

    pub fn activate_prepared(&self, storage: &mut OwnedStorage<M>, owner: BindingOwner) {
        self.metadata.activate(&mut storage.value, owner);
        storage.identity = Some(self.reference());
        storage.pending = M::pending_watches();
    }

    fn reference(&self) -> ModelRef<M> {
        ModelRef::new(
            &self.access,
            self.metadata
                .lifetime
                .current()
                .expect("model member is not active"),
        )
    }

    pub fn begin(&self, storage: &OwnedStorage<M>) {
        self.metadata.begin(&storage.value);
    }

    pub fn is_writable(&self) -> bool {
        self.metadata.children.is_writable()
    }

    pub fn accepts(&self, value: &M) -> bool {
        self.metadata.children.accepts(value)
    }

    pub fn can_rebind(&self, value: &M, owner: BindingOwner) -> bool {
        self.metadata.can_rebind(value, owner)
    }

    pub fn extract(&self, storage: &mut OwnedStorage<M>) {
        self.metadata.extract(&mut storage.value);
    }

    pub fn finish(&self, storage: &mut OwnedStorage<M>, reset: bool) {
        let identity = self.reference();
        let moved = storage
            .identity
            .as_ref()
            .is_none_or(|old| !old.same_identity(&identity));
        if moved {
            storage.identity = Some(identity);
        }
        let pending = core::mem::replace(&mut storage.pending, M::pending_watches());
        self.metadata
            .finish(&mut storage.value, pending, reset || moved);
    }

    pub fn capture_after(&self, storage: &OwnedStorage<M>) {
        self.metadata.capture_after(&storage.value);
    }

    pub fn publish(&self) {
        self.metadata.publish();
    }

    pub fn deliver(&self) {
        self.metadata.deliver(None);
    }

    pub(super) fn deliver_item(&self, id: super::ModelItemId, routes: &M::ItemRoutes) {
        self.metadata.deliver(Some((id, routes)));
    }

    pub fn discard(&self) {
        self.metadata.discard();
    }

    pub fn retire(&self) {
        self.metadata.retire();
    }
}

impl<M: Model> ModelMetadata<M> {
    pub(super) fn register<R: Model, P: ModelPath<R, Target = M>>(
        root: &Weak<ModelRoot<R>>,
        owner: BindingOwner,
        path: P,
        mut value: Option<&mut M>,
    ) -> Self {
        let OwnerState::Bound(world) = owner.0 else {
            panic!("model metadata requires a registered owner");
        };
        let sources = M::sources();
        let derived_sources = M::derived_sources();
        let watches = M::watches();
        let lifetime = super::identity::ModelLifetime::new();
        if value.is_some() {
            assert!(lifetime.activate(), "new model identity is exhausted");
        }
        for source in sources.as_ref().iter().chain(derived_sources.as_ref()) {
            source.register_owner(world);
        }
        for watch in watches.as_ref() {
            watch.register_owner(world);
        }
        let transaction = ModelTransaction::new(value.as_deref());
        Self {
            owner: world,
            lifetime,
            sources,
            derived_sources,
            watches,
            routes: M::routes(),
            children: M::Children::register::<R, P>(root, owner, path, &mut value),
            transaction: RefCell::new(transaction),
        }
    }

    #[doc(hidden)]
    pub fn children(&self) -> &M::Children {
        &self.children
    }

    #[doc(hidden)]
    pub fn routes(&self) -> &M::Routes {
        &self.routes
    }

    fn can_activate(&self, value: &M, owner: BindingOwner) -> bool {
        let OwnerState::Bound(world) = owner.0 else {
            return false;
        };
        self.owner == world
            && self.lifetime.can_activate()
            && self
                .sources
                .as_ref()
                .iter()
                .chain(self.derived_sources.as_ref())
                .all(|source| source.can_reactivate(world))
            && self
                .watches
                .as_ref()
                .iter()
                .all(|watch| watch.can_reactivate(world))
            && self.children.can_activate(value, owner)
    }

    fn can_rebind(&self, value: &M, owner: BindingOwner) -> bool {
        let OwnerState::Bound(world) = owner.0 else {
            return false;
        };
        self.owner == world
            && self.lifetime.can_advance()
            && self
                .sources
                .as_ref()
                .iter()
                .chain(self.derived_sources.as_ref())
                .all(|source| source.can_rebind(world))
            && self
                .watches
                .as_ref()
                .iter()
                .all(|watch| watch.source.can_rebind(world))
            && self.children.can_rebind(value, owner)
    }

    fn activate(&self, value: &mut M, owner: BindingOwner) {
        let OwnerState::Bound(world) = owner.0 else {
            panic!("model activation requires a registered owner");
        };
        assert_eq!(world, self.owner, "model belongs to a different App");
        assert!(
            self.lifetime.can_activate(),
            "model activation was not prepared"
        );
        assert!(self.lifetime.activate(), "model identity is exhausted");
        for source in self
            .sources
            .as_ref()
            .iter()
            .chain(self.derived_sources.as_ref())
        {
            source.register_owner(world);
        }
        for watch in self.watches.as_ref() {
            watch.reactivate(world);
        }
        self.children.activate(value, owner);
    }

    pub(super) fn begin(&self, value: &M) {
        {
            let mut transaction = self.transaction.borrow_mut();
            transaction.observed.get_or_insert_with(|| value.snapshot());
            transaction.derived = Some(value.derived_snapshot());
        }
        self.children.begin(value);
    }

    pub(super) fn extract(&self, value: &mut M) {
        let events = value.take_events();
        self.transaction.borrow_mut().events = Some(events);
        self.children.extract(value);
    }

    pub(super) fn finish(&self, value: &mut M, mut pending: M::PendingWatches, reset: bool) {
        if reset {
            pending.as_mut().fill(true);
        }
        self.transaction.borrow_mut().pending = pending;
        self.children.finish(value, reset);
    }

    pub(super) fn capture_after(&self, value: &M) {
        {
            let mut transaction = self.transaction.borrow_mut();
            transaction.observed_changes = value.compare_observed(
                transaction
                    .observed
                    .as_mut()
                    .expect("model observation is not active"),
            );
            transaction.derived_changes = value.compare_derived(
                transaction
                    .derived
                    .as_ref()
                    .expect("model transaction has no derived snapshot"),
            );
        }
        self.children.capture_after(value);
    }

    pub(super) fn publish(&self) {
        let (observed, derived, pending) = {
            let mut transaction = self.transaction.borrow_mut();
            (
                transaction.observed_changes,
                transaction.derived_changes,
                core::mem::replace(&mut transaction.pending, M::pending_watches()),
            )
        };
        M::publish(&self.sources, observed);
        M::publish_derived(&self.derived_sources, derived);
        for (watch, changed) in self.watches.as_ref().iter().zip(pending.as_ref()) {
            if *changed {
                watch.publish();
            }
        }
        self.children.publish();
    }

    pub(super) fn deliver(&self, item: Option<(super::ModelItemId, &M::ItemRoutes)>) {
        let events = self.transaction.borrow_mut().events.take();
        if let Some(events) = events {
            M::deliver_events(&self.routes, events, item);
        }
        self.children.deliver();
    }

    fn discard_current(&self) {
        let events = {
            let mut transaction = self.transaction.borrow_mut();
            transaction.observed_changes = M::unchanged_observed();
            transaction.derived_changes = M::unchanged_derived();
            transaction.pending = M::pending_watches();
            transaction.events.take()
        };
        drop(events);
    }

    pub(super) fn discard(&self) {
        self.discard_current();
        self.children.discard();
    }

    pub(super) fn retire(&self) {
        self.lifetime.retire();
        for source in self
            .sources
            .as_ref()
            .iter()
            .chain(self.derived_sources.as_ref())
        {
            source.retire();
        }
        for watch in self.watches.as_ref() {
            watch.retire();
        }
        self.children.retire();
        M::retire_routes(&self.routes);
        let retired = core::mem::replace(
            &mut *self.transaction.borrow_mut(),
            ModelTransaction::new(None),
        );
        drop(retired);
    }
}

#[cfg(all(test, feature = "std"))]
#[path = "../../../tests/unit/core/model/tree/tests.rs"]
mod tests;
