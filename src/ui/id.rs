use alloc::borrow::Cow;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use crate::ecs::{Entity, World};

#[mirui::native(opaque, component(builders))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedId(pub Cow<'static, str>);

#[mirui::native(builders)]
impl NamedId {
    pub fn new(id: impl Into<Cow<'static, str>>) -> Self {
        Self(id.into())
    }
}

impl NamedId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&'static str> for NamedId {
    fn from(id: &'static str) -> Self {
        Self(Cow::Borrowed(id))
    }
}

impl From<String> for NamedId {
    fn from(id: String) -> Self {
        Self(Cow::Owned(id))
    }
}

impl From<Cow<'static, str>> for NamedId {
    fn from(id: Cow<'static, str>) -> Self {
        Self(id)
    }
}

impl crate::ecs::Component for NamedId {}

pub struct IdMap {
    map: BTreeMap<Cow<'static, str>, Entity>,
    // Only forward references need storage. Reuse it between mounts.
    reserved: Vec<(Cow<'static, str>, Entity)>,
    building: bool,
    unfinished: Option<Entity>,
}

impl IdMap {
    pub fn new() -> Self {
        Self {
            map: BTreeMap::new(),
            reserved: Vec::new(),
            building: false,
            unfinished: None,
        }
    }

    pub fn insert(&mut self, id: impl Into<Cow<'static, str>>, entity: Entity) {
        let id = id.into();
        if let Some(index) = self.reserved.iter().position(|(key, _)| *key == id) {
            assert_eq!(
                self.reserved[index].1, entity,
                "widget id `{id}` is already bound to another entity"
            );
            self.reserved.swap_remove(index);
        }
        if let Some(current) = self.map.get(id.as_ref()) {
            assert_eq!(
                *current, entity,
                "widget id `{id}` is already bound to another entity"
            );
            return;
        }
        self.map.insert(id, entity);
    }

    pub(super) fn try_reserve_name(&mut self) -> Result<(), alloc::collections::TryReserveError> {
        self.reserved.try_reserve(1)
    }

    pub(super) fn reserve(&mut self, name: Cow<'static, str>, entity: Entity) {
        self.reserved.push((name, entity));
    }

    pub(super) fn resolve(&self, id: &str) -> Option<Entity> {
        self.get(id).or_else(|| {
            self.reserved
                .iter()
                .find_map(|(name, e)| (*name == id).then_some(*e))
        })
    }

    pub(super) fn begin(&mut self, entity: Entity) {
        if self.building {
            self.unfinished = Some(entity);
        }
    }

    pub(super) fn finish(&mut self, entity: Entity) {
        if self.unfinished == Some(entity) {
            self.unfinished = None;
        }
    }

    pub fn get(&self, id: &str) -> Option<Entity> {
        self.map.get(id).copied()
    }

    pub fn remove(&mut self, id: &str) -> Option<Entity> {
        self.map.remove(id)
    }
}

impl Default for IdMap {
    fn default() -> Self {
        Self::new()
    }
}

impl World {
    pub fn find_by_id(&self, id: &str) -> Option<Entity> {
        self.resource::<IdMap>().and_then(|m| m.get(id))
    }
}

/// The outer construction owns its unfinished node and forward references.
/// Committed children are unlinked in reverse order if construction aborts.
#[doc(hidden)]
pub fn with_widget_batch<T, E>(
    world: &mut World,
    parent: Entity,
    build: impl FnOnce(&mut World) -> Result<T, E>,
) -> Result<T, E> {
    use super::Children;
    let Some(ids) = world.resource_mut::<IdMap>() else {
        return build(world);
    };
    if ids.building {
        return build(world);
    }
    ids.building = true;
    struct Batch<'a> {
        world: &'a mut World,
        parent: Entity,
        before: usize,
        committed: bool,
    }
    impl Drop for Batch<'_> {
        fn drop(&mut self) {
            let Some(ids) = self.world.resource_mut::<IdMap>() else {
                return;
            };
            ids.building = false;
            let partial = ids.unfinished.take();
            if self.committed && partial.is_none() && ids.reserved.is_empty() {
                return;
            }
            if let Some(entity) = partial {
                super::despawn_subtree(self.world, entity);
            }
            while let Some((_, entity)) = self
                .world
                .resource_mut::<IdMap>()
                .and_then(|ids| ids.reserved.pop())
            {
                if self.world.is_alive(entity) {
                    self.world.despawn(entity);
                }
            }
            if !self.committed {
                while let Some(child) =
                    self.world
                        .get_mut::<Children>(self.parent)
                        .and_then(|list| {
                            if list.0.len() > self.before {
                                list.0.pop()
                            } else {
                                None
                            }
                        })
                {
                    super::despawn_subtree(self.world, child);
                }
            }
        }
    }
    let before = world
        .get::<Children>(parent)
        .map_or(0, |children| children.0.len());
    let mut batch = Batch {
        world,
        parent,
        before,
        committed: false,
    };
    let result = build(batch.world);
    batch.committed = result.is_ok();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ecs::World;

    fn fresh() -> (World, Entity, Entity) {
        let mut w = World::new();
        let a = w.spawn_empty();
        let b = w.spawn_empty();
        (w, a, b)
    }

    #[test]
    fn reserving_an_id_never_publishes_it_or_leaks_the_entity() {
        let mut world = World::new();
        world.insert_resource(IdMap::new());
        let root = world.spawn_empty();
        let mut reserved = None;
        let result = with_widget_batch(&mut world, root, |world| {
            let slot = crate::ui::construction::ReservedWidget::new(world, "later");
            reserved = Some(slot.entity());
            assert_eq!(world.find_by_id("later"), None);
            assert_eq!(
                world.resource::<IdMap>().unwrap().resolve("later"),
                reserved
            );
            Err::<(), _>(())
        });
        assert!(result.is_err());
        assert!(!world.is_alive(reserved.unwrap()));
        assert_eq!(world.resource::<IdMap>().unwrap().resolve("later"), None);
    }

    #[test]
    fn insert_then_get() {
        let (_, a, _) = fresh();
        let mut m = IdMap::new();
        m.insert("hero", a);
        assert_eq!(m.get("hero"), Some(a));
    }

    #[test]
    fn missing_id_returns_none() {
        let m = IdMap::new();
        assert_eq!(m.get("ghost"), None);
    }

    #[test]
    #[should_panic(expected = "widget id `slot` is already bound to another entity")]
    fn duplicate_id_is_rejected() {
        let (_, a, b) = fresh();
        let mut m = IdMap::new();
        m.insert("slot", a);
        m.insert("slot", b);
    }

    #[test]
    fn reinserting_the_same_entity_is_idempotent() {
        let (_, a, _) = fresh();
        let mut m = IdMap::new();
        m.insert("slot", a);
        m.insert("slot", a);
        assert_eq!(m.get("slot"), Some(a));
    }

    #[test]
    fn remove_clears_entry() {
        let (_, a, _) = fresh();
        let mut m = IdMap::new();
        m.insert("hero", a);
        let removed = m.remove("hero");
        assert_eq!(removed, Some(a));
        assert_eq!(m.get("hero"), None);
    }

    #[test]
    fn remove_missing_returns_none() {
        let mut m = IdMap::new();
        assert_eq!(m.remove("ghost"), None);
    }

    #[test]
    fn world_find_by_id_returns_none_without_map() {
        let w = World::new();
        assert_eq!(w.find_by_id("anything"), None);
    }

    #[test]
    fn world_find_by_id_hits_resource() {
        let mut w = World::new();
        w.insert_resource(IdMap::new());
        let e = w.spawn_empty();
        if let Some(map) = w.resource_mut::<IdMap>() {
            map.insert("hero", e);
        }
        assert_eq!(w.find_by_id("hero"), Some(e));
        assert_eq!(w.find_by_id("ghost"), None);
    }

    #[test]
    fn dynamic_owned_ids_insert_lookup_and_remove() {
        let mut w = World::new();
        w.insert_resource(IdMap::new());
        let e = w.spawn_empty();
        let dynamic = String::from("module_slot_7");
        w.resource_mut::<IdMap>()
            .unwrap()
            .insert(dynamic.clone(), e);
        assert_eq!(w.find_by_id("module_slot_7"), Some(e));
        assert_eq!(w.find_by_id(&dynamic), Some(e));
        assert_eq!(
            w.resource_mut::<IdMap>().unwrap().remove("module_slot_7"),
            Some(e)
        );
        assert_eq!(w.find_by_id("module_slot_7"), None);
    }
}
