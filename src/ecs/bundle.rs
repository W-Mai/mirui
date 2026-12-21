use super::entity::Entity;
use super::world::World;

/// A typed widget builder that defers entity creation: it accumulates
/// configuration at compile time, then unfolds into individual component
/// inserts the moment it is spawned. Implementors own their satellite
/// components (style, handlers) and insert each in [`spawn_into`].
///
/// [`spawn_into`]: IntoBundle::spawn_into
pub trait IntoBundle {
    fn spawn_into(self, world: &mut World, entity: Entity);
}

/// Data stored on an entity. A handwritten component needs no declarations.
pub trait Component: 'static {
    #[doc(hidden)]
    const DECLARATION: ComponentDeclaration = ComponentDeclaration {
        shared: None,
        create: None,
    };
}

/// Optional static metadata for typed consumers. ECS insertion never evaluates it.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct ComponentDeclaration {
    pub(crate) shared: Option<&'static (dyn core::any::Any + Sync)>,
    pub(crate) create: Option<&'static (dyn core::any::Any + Sync)>,
}

impl<C: Component> IntoBundle for C {
    fn spawn_into(self, world: &mut World, entity: Entity) {
        world.insert(entity, self);
    }
}

macro_rules! impl_bundle_for_tuple {
    ($($name:ident),+) => {
        impl<$($name: IntoBundle),+> IntoBundle for ($($name,)+) {
            fn spawn_into(self, world: &mut World, entity: Entity) {
                #[allow(non_snake_case)]
                let ($($name,)+) = self;
                $($name.spawn_into(world, entity);)+
            }
        }
    };
}

impl_bundle_for_tuple!(A);
impl_bundle_for_tuple!(A, B);
impl_bundle_for_tuple!(A, B, C);
impl_bundle_for_tuple!(A, B, C, D);
impl_bundle_for_tuple!(A, B, C, D, E);
impl_bundle_for_tuple!(A, B, C, D, E, F);
impl_bundle_for_tuple!(A, B, C, D, E, F, G);
impl_bundle_for_tuple!(A, B, C, D, E, F, G, H);

impl World {
    /// Allocate an entity and let `bundle` unfold its components onto it.
    pub fn spawn<B: IntoBundle>(&mut self, bundle: B) -> Entity {
        let entity = self.spawn_empty();
        bundle.spawn_into(self, entity);
        entity
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ecs/bundle.rs"]
mod tests;
