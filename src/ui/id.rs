use alloc::borrow::Cow;
use alloc::collections::BTreeMap;
use alloc::string::String;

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
}

impl IdMap {
    pub fn new() -> Self {
        Self {
            map: BTreeMap::new(),
        }
    }

    pub fn insert(&mut self, id: impl Into<Cow<'static, str>>, entity: Entity) {
        let id = id.into();
        if let Some(current) = self.map.get(id.as_ref()) {
            assert_eq!(
                *current, entity,
                "widget id `{id}` is already bound to another entity"
            );
            return;
        }
        self.map.insert(id, entity);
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
