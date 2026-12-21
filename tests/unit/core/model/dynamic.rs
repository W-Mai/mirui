use super::{DynChildInit, DynModel, DynNode, DynRoot, ErasedModelHost};
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::Cell;

#[derive(Default)]
struct Host {
    published: Cell<u32>,
    discarded: Cell<u32>,
}

impl ErasedModelHost for Host {
    fn publish(&self) {
        self.published.set(self.published.get() + 1);
    }

    fn discard(&self) {
        self.discarded.set(self.discarded.get() + 1);
    }

    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

fn leaf(host: &Rc<Host>) -> DynNode {
    DynNode {
        host: host.clone(),
        children: Vec::new(),
    }
}

#[test]
fn accepted_updates_publish_once_and_rejected_ones_never() {
    let mut app = crate::app::App::headless(32, 32);
    let host = Rc::new(Host::default());
    let model = DynModel::register(&mut app.world, leaf(&host));
    assert!(model.ready(true));
    model.update(|_| {
        assert!(model.is_updating());
        assert!(!model.ready(true), "an update is running");
        true
    });
    assert_eq!(host.published.get(), 1);
    model.update(|_| false);
    assert_eq!(
        host.published.get(),
        1,
        "a rejected update publishes nothing"
    );
    assert_eq!(host.discarded.get(), 1);
    assert!(!model.is_updating());
    crate::core::model::with_model_read_only(|| assert!(!model.ready(true)));
}

#[test]
fn a_child_update_is_one_of_its_root() {
    let mut app = crate::app::App::headless(32, 32);
    let (root_host, child_host, leaf_host) = (
        Rc::new(Host::default()),
        Rc::new(Host::default()),
        Rc::new(Host::default()),
    );
    let root = DynModel::register(
        &mut app.world,
        DynNode {
            host: root_host.clone(),
            children: alloc::vec![DynChildInit::Model(DynNode {
                host: child_host.clone(),
                children: alloc::vec![DynChildInit::Model(leaf(&leaf_host))],
            })],
        },
    );
    let child = root.child(0);
    let grandchild = child.child(0);
    assert!(!child.is_root() && root.is_root() && child.same_tree(&root));
    grandchild.update(|value| {
        assert!(root.is_updating() && child.is_updating());
        assert!(!root.ready(true), "the root's update is running");
        assert!(Rc::ptr_eq(
            grandchild.locate(value).unwrap().host(),
            &(leaf_host.clone() as Rc<dyn ErasedModelHost>)
        ));
        true
    });
    // One publish of the tree reaches every host once.
    for host in [&root_host, &child_host, &leaf_host] {
        assert_eq!(host.published.get(), 1);
    }
    child.update(|_| false);
    for host in [&root_host, &child_host, &leaf_host] {
        assert_eq!(host.published.get(), 1);
        assert_eq!(host.discarded.get(), 1);
    }
    drop(root);
    assert!(grandchild.ready(true), "a child keeps its tree registered");
}

/// Items of an owned list are native list items: pushed and removed in
/// the root's update, published with it, addressed by their identity,
/// and observed through the native list handle.
#[test]
fn list_items_are_native_list_items_of_the_root() {
    let mut app = crate::app::App::headless(32, 32);
    let root_host = Rc::new(Host::default());
    let item_hosts: Vec<Rc<Host>> = (0..3).map(|_| Rc::new(Host::default())).collect();
    let root = DynModel::register(
        &mut app.world,
        DynNode {
            host: root_host.clone(),
            children: alloc::vec![DynChildInit::List(alloc::vec![leaf(&item_hosts[0])])],
        },
    );
    let mut ids = Vec::new();
    root.update(|value| {
        let list = value.list_mut(0).unwrap();
        list.reserve(2).unwrap();
        ids.push(list.iter().next().map(|item| item.0.identity.is_some()));
        let id = list
            .try_push(DynRoot::new(leaf(&item_hosts[1])))
            .unwrap_or_else(|_| panic!("push"));
        list.try_push(DynRoot::new(leaf(&item_hosts[2])))
            .unwrap_or_else(|_| panic!("push"));
        assert_eq!(list.len(), 3);
        let item = root.item(0, id);
        assert!(item.locate(value).is_some());
        true
    });
    assert_eq!(ids, alloc::vec![Some(true)], "the first item is registered");
    let counts: Vec<u32> = item_hosts.iter().map(|h| h.published.get()).collect();
    assert_eq!(
        counts,
        alloc::vec![1, 1, 1],
        "one publish reaches every item"
    );
    let (first, second) = root.read(|value| {
        let list = value.list(0).unwrap();
        assert_eq!(list.len(), 3);
        (
            list.entries().next().unwrap().0,
            list.entries().nth(1).unwrap().0,
        )
    });
    let item = root.item(0, second);
    item.update(|value| {
        assert!(item.locate_mut(value).is_some());
        value.list_mut(0).unwrap().remove(first);
        true
    });
    assert!(root.read(|value| item.locate(value).is_some()));
    assert!(root.read(|value| root.item(0, first).locate(value).is_none()));
    assert_eq!(item_hosts[1].published.get(), 2);
}

#[test]
fn list_reads_track_its_structure_and_handle_edits_are_updates() {
    use crate::core::reactive::{Computed, with_world_scope};
    let mut app = crate::app::App::headless(32, 32);
    let root_host = Rc::new(Host::default());
    let item_host = Rc::new(Host::default());
    let root = Rc::new(DynModel::register(
        &mut app.world,
        DynNode {
            host: root_host.clone(),
            children: alloc::vec![DynChildInit::List(Vec::new())],
        },
    ));
    let watched = root.clone();
    let len = with_world_scope(&mut app.world, || {
        Computed::new(move || watched.read_list(0, super::ModelList::len).unwrap())
    });
    assert_eq!(len.get(), 0);
    let list = root.list(0).unwrap();
    assert_eq!(
        list.try_push(DynRoot::new(leaf(&item_host)))
            .err()
            .map(|e| e.0),
        Some(super::super::CollectionError::Capacity)
    );
    assert_eq!(
        root_host.published.get(),
        0,
        "a rejected edit publishes nothing"
    );
    list.reserve(1).unwrap();
    let id = list
        .try_push(DynRoot::new(leaf(&item_host)))
        .unwrap_or_else(|_| panic!("push"));
    assert_eq!(len.get(), 1, "the read tracked the list's structure");
    assert_eq!(item_host.published.get(), 1);
    let item = root.item(0, id);
    assert_eq!(item.item_of(&root, 0), Some(id));
    assert_eq!(item.item_of(&root, 1), None);
    assert!(item.list(0).is_none(), "a leaf owns no list");
    assert!(list.remove(id).unwrap().is_some());
    assert_eq!(len.get(), 0);
    assert!(root.can_update());
    assert!(!crate::core::model::with_model_read_only(
        || root.can_update()
    ));
}

#[test]
fn map_and_set_children_track_reactivity_and_share_root_transactions() {
    use crate::core::reactive::{Computed, with_world_scope};
    let mut app = crate::app::App::headless(32, 32);
    let root_host = Rc::new(Host::default());
    let a_host = Rc::new(Host::default());
    let b_host = Rc::new(Host::default());
    let root = Rc::new(DynModel::register(
        &mut app.world,
        DynNode {
            host: root_host.clone(),
            children: alloc::vec![
                DynChildInit::Map(alloc::vec![(b"b".to_vec(), leaf(&b_host))]),
                DynChildInit::Set(alloc::vec![b"x".to_vec()]),
            ],
        },
    ));
    let watched_map = root.clone();
    let watched_set = root.clone();
    let map_len = with_world_scope(&mut app.world, || {
        Computed::new(move || watched_map.read_map(0, super::ModelMap::len).unwrap())
    });
    let set_has_y = with_world_scope(&mut app.world, || {
        Computed::new(move || {
            watched_set
                .read_set(1, |set| set.contains(b"y".as_slice()))
                .unwrap()
        })
    });
    assert_eq!(map_len.get(), 1);
    assert!(!set_has_y.get());

    let map = root.map(0).unwrap();
    map.reserve(1).unwrap();
    let (a_id, replaced) = map
        .try_insert(b"a".to_vec(), DynRoot::new(leaf(&a_host)))
        .unwrap_or_else(|_| panic!("insert"));
    assert!(replaced.is_none());
    assert_eq!(map_len.get(), 2);
    let a_item = root.map_item(0, a_id);
    assert_eq!(a_item.map_item_of(&root, 0), Some(a_id));
    assert_eq!(a_item.map_item_of(&root, 1), None);
    assert!(root.read(|value| a_item.locate(value).is_some()));
    assert_eq!(a_host.published.get(), 1);

    let set = root.set(1).unwrap();
    set.reserve(1).unwrap();
    assert_eq!(set.try_insert(b"y".to_vec()), Ok(true));
    assert!(set_has_y.get());
    assert!(set.remove(b"y".as_slice()));
    assert!(!set_has_y.get());
}
