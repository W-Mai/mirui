//! Short-lived resource capabilities used by generated composition code.

use ::core::any::type_name;
use ::core::marker::PhantomData;

use crate::core::reactive::{OwnerGuard, WorldAccessGuard};
use crate::ecs::World;
use crate::ecs::resource::{ResourceMut, ResourceRef};

struct Access<'scope> {
    world: &'scope mut World,
    _suppression: WorldAccessGuard,
    _owner: OwnerGuard,
}

impl<'scope> Access<'scope> {
    fn new(world: &'scope mut World) -> Self {
        let owner = OwnerGuard::enter(world);
        let suppression = WorldAccessGuard::suppress(world);
        Self {
            world,
            _suppression: suppression,
            _owner: owner,
        }
    }
}

impl Drop for Access<'_> {
    fn drop(&mut self) {
        // Keep the World loan alive until its suppression and owner guards drop.
    }
}

/// Read one required resource within a short composition borrow.
#[doc(hidden)]
pub struct ResourceRead<'scope, T: 'static> {
    access: Access<'scope>,
    _type: PhantomData<fn() -> T>,
}

impl<'scope, T: 'static> ResourceRead<'scope, T> {
    pub(crate) fn new(world: &'scope mut World) -> Self {
        Self {
            access: Access::new(world),
            _type: PhantomData,
        }
    }

    pub fn with<R>(&self, read: impl for<'resource> FnOnce(ResourceRef<'resource, T>) -> R) -> R {
        let value = self
            .access
            .world
            .resource::<T>()
            .unwrap_or_else(|| panic!("composition requires resource `{}`", type_name::<T>()));
        read(ResourceRef::new(value, self.access.world.id()))
    }
}

/// Read an optional resource without exposing a reference outside the closure.
#[doc(hidden)]
pub struct OptionalResourceRead<'scope, T: 'static> {
    access: Access<'scope>,
    _type: PhantomData<fn() -> T>,
}

impl<'scope, T: 'static> OptionalResourceRead<'scope, T> {
    pub(crate) fn new(world: &'scope mut World) -> Self {
        Self {
            access: Access::new(world),
            _type: PhantomData,
        }
    }

    pub fn with<R>(
        &self,
        read: impl for<'resource> FnOnce(Option<ResourceRef<'resource, T>>) -> R,
    ) -> R {
        read(
            self.access
                .world
                .resource::<T>()
                .map(|value| ResourceRef::new(value, self.access.world.id())),
        )
    }
}

/// Mutate one required resource within a short composition borrow.
#[doc(hidden)]
pub struct ResourceWrite<'scope, T: 'static> {
    access: Access<'scope>,
    _type: PhantomData<fn() -> T>,
}

impl<'scope, T: 'static> ResourceWrite<'scope, T> {
    pub(crate) fn new(world: &'scope mut World) -> Self {
        Self {
            access: Access::new(world),
            _type: PhantomData,
        }
    }

    pub fn with<R>(
        &mut self,
        write: impl for<'resource> FnOnce(ResourceMut<'resource, T>) -> R,
    ) -> R {
        let owner = self.access.world.id();
        let value = self
            .access
            .world
            .resource_mut::<T>()
            .unwrap_or_else(|| panic!("composition requires resource `{}`", type_name::<T>()));
        write(ResourceMut::new(value, owner))
    }
}

/// Install and remove owned resources immediately during composition.
#[doc(hidden)]
pub struct Resources<'scope> {
    access: Access<'scope>,
}

impl<'scope> Resources<'scope> {
    pub(crate) fn new(world: &'scope mut World) -> Self {
        Self {
            access: Access::new(world),
        }
    }

    pub fn insert<T: 'static>(&mut self, value: T) {
        self.access.world.insert_resource(value);
    }

    pub fn remove<T: 'static>(&mut self) -> Option<T> {
        self.access.world.remove_resource::<T>()
    }

    /// Access persistence after other resource borrows have ended.
    #[cfg(feature = "persistence")]
    pub fn persistence(&mut self) -> crate::core::persistence::Persistence<'_> {
        crate::core::persistence::Persistence::new(self.access.world)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ui/resource_access.rs"]
mod tests;
