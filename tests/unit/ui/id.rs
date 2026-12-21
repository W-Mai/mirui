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
