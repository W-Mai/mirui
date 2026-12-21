use super::{
    BindingOwner, Model, ModelHandle, ModelInvalidation, ModelMethods, ModelOwnerError, ModelRef,
    SharedValue,
};
use crate::core::reactive::{Computed, Effect, Signal, flush_signal_dirty, with_world_scope};
use crate::test_support::tracked_allocations;
use crate::ui::dirty::VisualDirty;
use alloc::rc::Rc;
use core::cell::Cell;

struct Counter(u32);

#[test]
fn retiring_an_active_effect_route_cannot_restore_its_old_consumer() {
    for unwind in [false, true] {
        let route = Rc::new(super::EffectRoute::<()>::new());
        let weak = Rc::downgrade(&route);
        let deliveries = Rc::new(Cell::new(0));
        let counter = deliveries.clone();
        route
            .register(move |()| {
                let route = weak.upgrade().unwrap();
                route.retire();
                let counter = counter.clone();
                route
                    .register(move |()| counter.set(counter.get() + 1))
                    .unwrap();
                assert!(!unwind, "effect unwind");
            })
            .unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| route.deliver(&())));
        assert_eq!(result.is_err(), unwind);
        route.deliver(&());
        assert_eq!(deliveries.get(), 1);
        route.retire();
        route.deliver(&());
        assert_eq!(deliveries.get(), 1);
    }
}

struct CounterOwned(super::OwnedStorage<Counter>);

impl From<Counter> for CounterOwned {
    fn from(value: Counter) -> Self {
        Self(super::OwnedStorage::new(value))
    }
}

impl super::OwnedModel for CounterOwned {
    type Data = Counter;

    fn storage(&self) -> &super::OwnedStorage<Counter> {
        &self.0
    }

    fn storage_mut(&mut self) -> &mut super::OwnedStorage<Counter> {
        &mut self.0
    }

    fn into_data(self) -> Counter {
        self.0.into_data()
    }
}

struct CounterHandle(ModelRef<Counter>);

impl ModelMethods for Counter {
    type DerivedSnapshot = ();
    type DerivedChanges = [bool; 0];
    type DerivedSources = [crate::core::reactive::ModelSource; 0];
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

    fn item_routes() {}
    fn retire_item_routes(_: &Self::ItemRoutes) {}
    fn deliver_events(_: &Self::Routes, _: Self::Events, _: Option<(super::ModelItemId, &())>) {}
}

impl Clone for CounterHandle {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl Model for Counter {
    type Persistence = ();
    type Handle = CounterHandle;
    type Owned = CounterOwned;
    type Snapshot = u32;
    type ObservationChanges = [bool; 1];
    type Sources = [crate::core::reactive::ModelSource; 1];
    type Change = ();
    type Watches = [super::ModelWatch; 0];
    type PendingWatches = [bool; 0];
    type Children = ();

    fn handle(access: ModelRef<Self>) -> Self::Handle {
        CounterHandle(access)
    }

    fn snapshot(&self) -> Self::Snapshot {
        self.0
    }

    fn compare_observed(&self, snapshot: &mut Self::Snapshot) -> Self::ObservationChanges {
        let changed = *snapshot != self.0;
        *snapshot = self.0;
        [changed]
    }

    fn unchanged_observed() -> Self::ObservationChanges {
        [false]
    }

    fn sources() -> Self::Sources {
        [crate::core::reactive::ModelSource::new()]
    }

    fn publish(sources: &Self::Sources, changes: Self::ObservationChanges) {
        if changes[0] {
            sources[0].notify();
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

impl ModelHandle for CounterHandle {
    type Data = Counter;

    fn access(&self) -> &ModelRef<Counter> {
        &self.0
    }
}

impl SharedValue for CounterHandle {
    fn binding_owner(&self) -> BindingOwner {
        BindingOwner::registered(self)
    }
}

impl CounterHandle {
    fn increment(&self) {
        self.update(|counter| counter.0 += 1);
    }

    fn value(&self) -> u32 {
        self.read_observed(0, |counter| counter.0)
    }
}

#[test]
fn registered_instances_are_independent_and_clones_share_one_instance() {
    let mut app = crate::app::App::headless(32, 32);
    let first = app.add_model(Counter(1)).finish();
    let second = app.add_model(Counter(8)).finish();
    let first_copy = first.clone();

    first.increment();
    first_copy.increment();
    second.increment();

    assert_eq!(first.value(), 3);
    assert_eq!(first_copy.value(), 3);
    assert_eq!(second.value(), 9);
}

#[test]
fn access_callbacks_consume_stack_captures_once_without_allocating() {
    struct Payload<'a>(&'a Cell<u32>);

    impl Drop for Payload<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    let mut app = crate::app::App::headless(32, 32);
    let model = app.add_model(Counter(2)).finish();
    let reads = Cell::new(0);
    let updates = Cell::new(0);
    let read_payload = Payload(&reads);
    let update_payload = Payload(&updates);
    assert_eq!(
        tracked_allocations(|| {
            let returned = model.read(move |value| {
                assert_eq!(value.0, 2);
                read_payload
            });
            assert_eq!(reads.get(), 0);
            drop(returned);
            let result = model.try_update(move |value| {
                value.0 += 1;
                Err(update_payload)
            });
            assert_eq!(updates.get(), 0);
            drop(result.unwrap_err());
            assert_eq!(model.value(), 3);
            assert_eq!((reads.get(), updates.get()), (1, 1));
        }),
        0
    );
}

#[test]
fn shared_binding_owners_merge_without_allocating_and_preserve_the_first_error() {
    const UNBOUND: BindingOwner = BindingOwner::unbound();
    let mut app = crate::app::App::headless(32, 32);
    let first = app.add_model(Counter(1)).finish();
    let second = app.add_model(Counter(2)).finish();
    let mut other = crate::app::App::headless(32, 32);
    let foreign = other.add_model(Counter(3)).finish();
    let ended = {
        let mut retired = crate::app::App::headless(32, 32);
        retired.add_model(Counter(4)).finish()
    };
    let absent: Option<Option<CounterHandle>> = None;
    let nested_absent = Some(None::<CounterHandle>);
    let present = Some(Some(first.clone()));
    let signal = Signal::new(5_u32);
    let computed = with_world_scope(&mut other.world, || Computed::new(|| 6_u32));
    let owner = app.world.id();

    assert_eq!(
        tracked_allocations(|| {
            for _ in 0..8 {
                let bound = UNBOUND
                    .merge(absent.binding_owner())
                    .merge(present.binding_owner())
                    .merge(nested_absent.binding_owner())
                    .merge(second.binding_owner())
                    .merge(signal.binding_owner())
                    .merge(computed.binding_owner());
                assert_eq!(bound.check(owner), Ok(()));
                assert_eq!(
                    bound.check(other.world.id()),
                    Err(ModelOwnerError::ForeignOwner)
                );
                let mixed = bound.merge(foreign.binding_owner());
                assert_eq!(mixed.check(owner), Err(ModelOwnerError::MixedOwners));
                assert_eq!(
                    mixed.merge(ended.binding_owner()).check(owner),
                    Err(ModelOwnerError::MixedOwners)
                );
                assert_eq!(
                    ended.binding_owner().merge(mixed).check(owner),
                    Err(ModelOwnerError::RegistrationEnded)
                );
            }
        }),
        0
    );
}

#[test]
fn shared_binding_owner_assertion_uses_the_composition_scope_and_restores_the_outer_owner() {
    let mut app = crate::app::App::headless(32, 32);
    let root = app.spawn_root().id();
    let handle = app.add_model(Counter(1)).finish();
    let outside = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        handle.assert_registered_owner();
    }));
    assert!(outside.is_err());

    let mut other = crate::app::App::headless(32, 32);
    let foreign_handle = other.add_model(Counter(2)).finish();
    let other_owner = other.world.id();
    let _outer = crate::core::reactive::OwnerGuard::enter(&mut other.world);
    {
        let mut scope = crate::ui::UiScope::new(&mut app.world, root);
        scope.assert_binding(&Some(Some(handle.clone())));
    }
    assert_eq!(crate::core::reactive::current_world_id(), Some(other_owner));
    let foreign = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut scope = crate::ui::UiScope::new(&mut app.world, root);
        scope.assert_binding(&Some(Some(foreign_handle.clone())));
    }));
    assert!(foreign.is_err());
    assert_eq!(crate::core::reactive::current_world_id(), Some(other_owner));
}

#[test]
fn handle_rejects_access_after_app_drops() {
    let (handle, owner, captured) = {
        let mut app = crate::app::App::headless(32, 32);
        let handle = app.add_model(Counter(4)).finish();
        let captured = handle.binding_owner();
        (handle, app.world.id(), captured)
    };
    assert_eq!(captured.check(owner), Ok(()));
    assert_eq!(
        handle.binding_owner().check(owner),
        Err(ModelOwnerError::RegistrationEnded)
    );
    let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handle.value()));
    assert!(error.is_err());
}

#[test]
fn direct_model_registration_installs_world_owner_cleanup() {
    let mut world = crate::ecs::World::new();
    let owner = world.id();
    let (registration, _handle) = super::register(&mut world, Counter(4));
    assert!(crate::core::reactive::has_graph_owner(owner));

    drop(world);
    assert!(!crate::core::reactive::has_graph_owner(owner));
    drop(registration);
}

#[test]
fn retained_cell_does_not_keep_a_registration_alive() {
    let (handle, retained_cell, owner) = {
        let mut app = crate::app::App::headless(32, 32);
        let handle = app.add_model(Counter(4)).finish();
        let retained_cell = handle.access().upgrade().unwrap();
        (handle, retained_cell, app.world.id())
    };
    assert_eq!(
        handle.binding_owner().check(owner),
        Err(ModelOwnerError::RegistrationEnded)
    );
    let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handle.value()));
    assert!(error.is_err());
    drop(retained_cell);
}

#[test]
fn despawning_registration_invalidates_retained_handles() {
    let mut app = crate::app::App::headless(32, 32);
    let handle = app.add_model(Counter(4)).finish();
    let retained_cell = handle.access().upgrade().unwrap();
    let registration = app
        .world
        .query::<super::RegisteredModel<Counter>>()
        .iter()
        .next()
        .unwrap()
        .0;

    assert!(app.world.despawn(registration));
    let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handle.value()));
    let write = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handle.increment()));
    assert!(read.is_err());
    assert!(write.is_err());
    drop(retained_cell);
}

#[test]
fn despawned_model_invalidates_cached_computeds_without_rerunning_effects() {
    let mut app = crate::app::App::headless(32, 32);
    let handle = app.add_model(Counter(4)).finish();
    let retained_cell = handle.access().upgrade().unwrap();
    let source = handle.clone();
    let computed = with_world_scope(&mut app.world, || Computed::new(move || source.value()));
    let upstream = computed.clone();
    let downstream = with_world_scope(&mut app.world, || Computed::new(move || upstream.get() * 2));
    let runs = Rc::new(Cell::new(0u32));
    let read = downstream.clone();
    let count = Rc::clone(&runs);
    let _effect = with_world_scope(&mut app.world, || {
        Effect::new(move || {
            let _ = read.get();
            count.set(count.get() + 1);
        })
    });
    assert_eq!((computed.get(), downstream.get(), runs.get()), (4, 8, 1));
    let registration = app
        .world
        .query::<super::RegisteredModel<Counter>>()
        .iter()
        .next()
        .unwrap()
        .0;

    assert!(app.world.despawn(registration));
    flush_signal_dirty(&mut app.world);
    assert_eq!(runs.get(), 1, "cleanup must not schedule the stale Effect");
    let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| computed.get()));
    let downstream_read =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| downstream.get()));
    assert!(
        read.is_err(),
        "Computed must not return a stale cached value"
    );
    assert!(
        downstream_read.is_err(),
        "downstream Computed must also be dirty"
    );
    drop(retained_cell);
}

#[test]
fn explicit_visual_subscriptions_release_one_registration_at_a_time() {
    let mut app = crate::app::App::headless(32, 32);
    let handle = app.add_model(Counter(0)).finish();
    let entity = app.world.spawn_empty();
    let first = handle.subscribe_observed(0, &app.world, entity, ModelInvalidation::Visual);
    let second = handle.subscribe_observed(0, &app.world, entity, ModelInvalidation::Visual);

    handle.increment();
    flush_signal_dirty(&mut app.world);
    assert!(app.world.remove::<VisualDirty>(entity).is_some());

    drop(first);
    handle.increment();
    flush_signal_dirty(&mut app.world);
    assert!(app.world.remove::<VisualDirty>(entity).is_some());

    drop(second);
    handle.increment();
    flush_signal_dirty(&mut app.world);
    assert!(!app.world.has::<VisualDirty>(entity));
}

#[test]
fn automatic_visual_scope_does_not_reuse_an_explicit_view_binding() {
    let mut app = crate::app::App::headless(32, 32);
    let handle = app.add_model(Counter(0)).finish();
    let entity = app.world.spawn_empty();
    let explicit = handle.subscribe_observed(0, &app.world, entity, ModelInvalidation::Visual);

    crate::core::reactive::with_world_scope(&mut app.world, || {
        crate::core::reactive::with_scope(
            crate::core::reactive::Subscriber::VisualWidget(entity),
            || {
                assert_eq!(handle.value(), 0);
            },
        );
    });
    drop(explicit);

    handle.increment();
    flush_signal_dirty(&mut app.world);
    assert!(app.world.has::<VisualDirty>(entity));
}

#[test]
fn nested_write_is_rejected_and_failed_update_poisoned() {
    let mut app = crate::app::App::headless(32, 32);
    let handle = app.add_model(Counter(1)).finish();
    let nested = handle.clone();
    let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        handle.update(|counter| {
            counter.0 = 2;
            nested.increment();
        });
    }));
    assert!(error.is_err());
    assert_eq!(handle.binding_owner().check(app.world.id()), Ok(()));
    let read_after_failure =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handle.value()));
    assert!(read_after_failure.is_err());
}

#[test]
fn active_other_app_cannot_access_a_model() {
    let mut first_app = crate::app::App::headless(32, 32);
    let first = first_app.add_model(Counter(1)).finish();
    let mut second_app = crate::app::App::headless(32, 32);
    let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = crate::core::reactive::OwnerGuard::enter(&mut second_app.world);
        first.increment();
    }));
    assert!(error.is_err());
    assert_eq!(first.value(), 1);
}

#[test]
fn named_revision_wraps_without_stalling_notifications() {
    let watch = super::ModelWatch::new();
    watch.revision.set(u64::MAX);
    watch.publish();
    assert_eq!(watch.revision(), 0);
    watch.publish();
    assert_eq!(watch.revision(), 1);
}
