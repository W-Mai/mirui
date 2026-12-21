use super::*;
use crate::app::App;
use crate::ecs::Component;

struct Tag(u32);
impl Component for Tag {}

#[test]
fn closure_children_wire_parent_and_children() {
    let mut app = App::headless(32, 32);
    let root = app.spawn_root().id();
    let (panel, ()) = app.compose(root, |tree| {
        tree.children(Tag(0), |c| {
            c.spawn(Tag(1));
            c.spawn(Tag(2));
        })
    });
    let world = &app.world;
    let kids = &world.get::<Children>(panel).unwrap().0;
    assert_eq!(kids.len(), 2);
    assert_eq!(world.get::<Tag>(kids[0]).unwrap().0, 1);
    assert_eq!(world.get::<Tag>(kids[1]).unwrap().0, 2);
    assert_eq!(world.get::<Parent>(kids[0]).unwrap().0, panel);
    assert_eq!(world.get::<Parent>(kids[1]).unwrap().0, panel);
    assert!(world.has::<Widget>(panel));
}

#[test]
fn nested_closure_children_return_their_results() {
    let mut app = App::headless(32, 32);
    let root = app.spawn_root().id();
    let (panel, (child, leaf)) = app.compose(root, |tree| {
        tree.children(Tag(0), |c| c.children(Tag(2), |gc| gc.spawn(Tag(3))))
    });
    let world = &app.world;
    assert_eq!(world.get::<Children>(panel).unwrap().0, [child]);
    assert_eq!(world.get::<Tag>(child).unwrap().0, 2);
    assert_eq!(world.get::<Children>(child).unwrap().0, [leaf]);
    assert_eq!(world.get::<Parent>(child).unwrap().0, panel);
}

#[test]
fn despawn_subtree_recurses_and_unlinks_parent() {
    let mut app = App::headless(32, 32);
    let root = app.spawn_root().id();
    let (panel, (child, leaf)) = app.compose(root, |tree| {
        tree.children(Tag(0), |c| {
            let branch = c.children(Tag(1), |gc| gc.spawn(Tag(9)));
            c.spawn(Tag(2));
            branch
        })
    });
    assert_eq!(app.world.get::<Children>(panel).unwrap().0.len(), 2);
    despawn_subtree(&mut app.world, child);
    assert!(!app.world.is_alive(child));
    assert!(!app.world.is_alive(leaf));
    let kids = &app.world.get::<Children>(panel).unwrap().0;
    assert_eq!(kids.len(), 1);
    assert!(!kids.contains(&child));
}

#[test]
fn despawn_subtree_clears_named_id() {
    let mut app = App::headless(32, 32);
    let root = app.spawn_root().id();
    let entity = app.compose(root, |tree| tree.spawn((Tag(0), NamedId::new("panel"))));
    assert_eq!(app.world.find_by_id("panel"), Some(entity));
    despawn_subtree(&mut app.world, entity);
    assert!(app.world.find_by_id("panel").is_none());
}

#[test]
fn despawn_subtree_on_dead_entity_is_noop() {
    let mut app = App::headless(32, 32);
    let root = app.spawn_root().id();
    let entity = app.compose(root, |tree| tree.spawn(Tag(0)));
    despawn_subtree(&mut app.world, entity);
    despawn_subtree(&mut app.world, entity);
    assert!(!app.world.is_alive(entity));
}
