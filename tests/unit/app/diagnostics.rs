use super::*;
use crate::app::App;
use crate::ui::widgets::Text;

#[crate::model]
struct Item {
    #[observe]
    value: u16,
}

#[crate::model]
impl Item {
    fn increment(&mut self) {
        self.value += 1;
    }
}

#[test]
fn capture_counts_entities_and_capacity() {
    let mut world = World::default();
    let e = world.spawn_empty();
    world.insert(e, 42u32);
    let snap = DiagnosticsSnapshot::capture(&world);
    assert_eq!(snap.entities_alive, 1);
    assert!(snap.storage_live_bytes >= core::mem::size_of::<u32>());
    assert!(snap.storage_capacity_bytes >= snap.storage_live_bytes);
    assert!(!snap.storages.is_empty());
    let mut s = alloc::string::String::new();
    snap.format(&mut s).unwrap();
    assert!(s.contains("entities=1"), "unexpected output: {s}");
}

#[test]
fn capture_reports_resident_text_layout_cache_bytes_on_real_app() {
    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let _label =
        crate::ui::UiScope::new(&mut app.world, root).spawn(Text::build("Hello diagnostics cache"));
    app.render().unwrap();

    let snap = app.diagnostics_snapshot();
    assert!(
        snap.text_cache_bytes > 0,
        "text_cache_bytes must read Outputs<TextGeometry>, got 0"
    );
}

#[test]
fn model_collections_report_bytes() {
    use crate::core::model::{ModelList, ModelMap, OwnedStorage};

    let empty = ModelList::<Item>::new();
    assert_eq!(empty.capacity_bytes(), 0);
    assert_eq!(empty.live_bytes(), 0);

    let mut list = ModelList::<Item>::with_capacity(4);
    assert!(list.capacity_bytes() > 0);
    assert_eq!(
        list.live_bytes(),
        0,
        "empty pre-allocated ModelList must report 0 live bytes"
    );
    list.try_push(Item { value: 1 })
        .ok()
        .expect("prepared push");
    assert!(list.live_bytes() > 0);
    assert!(list.capacity_bytes() >= list.live_bytes());

    let capacity_bytes = list.capacity_bytes();
    let live_bytes = list.live_bytes();
    let storage = OwnedStorage::new(list);
    assert_eq!(storage.capacity_bytes(), capacity_bytes);
    assert_eq!(storage.live_bytes(), live_bytes);

    let mut map = ModelMap::<u16, Item>::with_capacity(3);
    assert!(map.capacity_bytes() > 0);
    assert_eq!(
        map.live_bytes(),
        0,
        "empty pre-allocated ModelMap must report 0 live bytes"
    );
    map.try_insert(1, Item { value: 9 })
        .ok()
        .expect("prepared insert");
    assert!(map.live_bytes() > 0);
    assert!(map.capacity_bytes() >= map.live_bytes());
}

#[test]
fn app_shrink_storages_preserves_dirty_reservation_invariant() {
    let mut app = App::headless(200, 100);
    let root = app.spawn_root().id();
    let mut spawned = Vec::new();
    for _ in 0..32 {
        spawned.push(crate::ui::UiScope::new(&mut app.world, root).spawn(Text::build("row")));
    }
    app.render().unwrap();
    for &entity in &spawned[4..] {
        crate::ui::despawn_subtree(&mut app.world, entity);
    }
    app.render().unwrap();

    let before = app.diagnostics_snapshot().storage_capacity_bytes;
    app.shrink_storages();
    let after = app.diagnostics_snapshot().storage_capacity_bytes;
    assert!(after <= before);

    // Dirty and VisualDirty must remain pre-reserved for the live entity count
    // so marking dirty on the next frame stays allocation-free.
    let live = app.world.live_entity_count();
    let dirty_cap = app
        .world
        .storage::<crate::ui::dirty::Dirty>()
        .map_or(0, |s| s.reserved_entity_capacity().1);
    let visual_cap = app
        .world
        .storage::<crate::ui::dirty::VisualDirty>()
        .map_or(0, |s| s.reserved_entity_capacity().1);
    assert!(
        dirty_cap >= live && visual_cap >= live,
        "shrink_storages must re-reserve Dirty ({dirty_cap}) and VisualDirty ({visual_cap}) for {live} live entities"
    );
}
