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
#[path = "../../tests/unit/ui/niche.rs"]
mod tests;
