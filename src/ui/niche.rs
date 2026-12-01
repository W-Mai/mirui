use alloc::borrow::Cow;
use alloc::collections::BTreeMap;

use crate::ecs::Entity;

pub struct NicheMap {
    map: BTreeMap<Cow<'static, str>, Entity>,
}

impl NicheMap {
    pub fn new() -> Self {
        Self {
            map: BTreeMap::new(),
        }
    }

    pub fn insert(&mut self, name: impl Into<Cow<'static, str>>, entity: Entity) {
        self.map.insert(name.into(), entity);
    }

    pub fn get(&self, name: &str) -> Option<Entity> {
        self.map.get(name).copied()
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.map.keys().map(Cow::as_ref)
    }

    pub fn from<K: Into<Cow<'static, str>>, const N: usize>(entries: [(K, Entity); N]) -> Self {
        let mut map = BTreeMap::new();
        for (name, entity) in entries {
            map.insert(name.into(), entity);
        }
        Self { map }
    }
}

impl Default for NicheMap {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ecs::World;

    #[test]
    fn insert_and_get() {
        let mut w = World::new();
        let e = w.spawn_empty();
        let mut m = NicheMap::new();
        m.insert("body", e);
        assert_eq!(m.get("body"), Some(e));
        assert_eq!(m.get("missing"), None);
    }

    #[test]
    fn from_array() {
        let mut w = World::new();
        let a = w.spawn_empty();
        let b = w.spawn_empty();
        let m = NicheMap::from([("header", a), ("body", b)]);
        assert_eq!(m.get("header"), Some(a));
        assert_eq!(m.get("body"), Some(b));
    }

    #[test]
    fn keys_lists_registered_names() {
        let mut w = World::new();
        let a = w.spawn_empty();
        let b = w.spawn_empty();
        let m = NicheMap::from([("a", a), ("b", b)]);
        let names: alloc::vec::Vec<_> = m.keys().collect();
        assert_eq!(names, alloc::vec!["a", "b"]);
    }

    #[test]
    fn dynamic_owned_keys_insert_and_lookup() {
        let mut w = World::new();
        let e = w.spawn_empty();
        let mut m = NicheMap::new();
        m.insert(alloc::string::String::from("slot_0"), e);
        assert_eq!(m.get("slot_0"), Some(e));
        assert_eq!(
            m.keys().collect::<alloc::vec::Vec<_>>(),
            alloc::vec!["slot_0"]
        );
    }
}
