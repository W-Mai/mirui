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
