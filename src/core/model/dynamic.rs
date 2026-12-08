//! Model instances whose fields live outside Rust, in a host such as the
//! bytecode VM: the host keeps the values and their observers, and a native
//! root runs its transactions, so an update is accepted, rejected, nested
//! and published exactly as a declared model's is. An instance's owned
//! children, single instances or a [`ModelList`] of them, are child nodes
//! of its root, as a declared model's are: their updates are the root's.

use alloc::boxed::Box;
use alloc::rc::{Rc, Weak};
use alloc::vec::Vec;
use core::any::Any;
use core::cell::{OnceCell, RefCell};

use super::{
    BindingOwner, ChildNode, Model, ModelAccess, ModelChildren, ModelHandle, ModelItemId,
    ModelList, ModelListHandle, ModelListOwned, ModelMap, ModelMapHandle, ModelMapOwned,
    ModelMetadata, ModelMethods, ModelPath, ModelRef, ModelRoot, ModelSet, ModelSetHandle,
    ModelSetOwned, ModelUpdate, ModelWatch, OwnedModel, OwnedStorage, RegisteredModel,
    projection::RootPath,
};
use crate::core::reactive::ModelSource;

/// What a native root asks of the host that keeps a dynamic instance's
/// fields.
#[doc(hidden)]
pub trait ErasedModelHost {
    /// Notify the observers of the fields written since the last publish:
    /// the root accepted the update that wrote them.
    fn publish(&self);

    /// Forget the fields written since the last publish without notifying
    /// anyone: the root rejected the update that wrote them.
    fn discard(&self);

    /// The host itself, so its owner can tell which of its instances an
    /// item of an owned list is.
    fn as_any(&self) -> &dyn Any;
}

/// One dynamic instance and what it owns, by the order its schema lists it.
#[doc(hidden)]
pub struct DynNode {
    pub host: Rc<dyn ErasedModelHost>,
    pub children: Vec<DynChildInit>,
}

/// An owned child of a dynamic instance: one instance, a list, a map, or a set.
#[doc(hidden)]
pub enum DynChildInit {
    Model(DynNode),
    List(Vec<DynNode>),
    Map(Vec<(Vec<u8>, DynNode)>),
    Set(Vec<Vec<u8>>),
}

/// The value a dynamic instance holds: only its host, as the fields live
/// there, and its owned children.
#[doc(hidden)]
pub struct DynRoot {
    host: Rc<dyn ErasedModelHost>,
    children: Vec<DynChild>,
}

enum DynChild {
    Model(DynOwned),
    List(ModelListOwned<DynRoot>),
    Map(ModelMapOwned<Vec<u8>, DynRoot>),
    Set(ModelSetOwned<Vec<u8>>),
}

impl DynRoot {
    /// The value of `node` and everything it owns.
    pub fn new(node: DynNode) -> Self {
        Self {
            host: node.host,
            children: node
                .children
                .into_iter()
                .map(|child| match child {
                    DynChildInit::Model(node) => DynChild::Model(Self::new(node).into()),
                    DynChildInit::List(items) => {
                        DynChild::List(items.into_iter().map(Self::new).collect())
                    }
                    DynChildInit::Map(entries) => {
                        let mut map = ModelMap::with_capacity(entries.len());
                        for (key, item) in entries {
                            let _ = map.try_insert(key, Self::new(item));
                        }
                        DynChild::Map(map.into())
                    }
                    DynChildInit::Set(keys) => DynChild::Set(keys.into_iter().collect()),
                })
                .collect(),
        }
    }

    /// The host of this instance's fields.
    pub fn host(&self) -> &Rc<dyn ErasedModelHost> {
        &self.host
    }

    /// Owned list `index` of the schema.
    pub fn list_mut(&mut self, index: u16) -> Option<&mut ModelList<DynRoot>> {
        match self.children.get_mut(usize::from(index))? {
            DynChild::List(list) => Some(&mut list.storage_mut().value),
            DynChild::Model(_) | DynChild::Map(_) | DynChild::Set(_) => None,
        }
    }

    /// Owned list `index` of the schema.
    pub fn list(&self, index: u16) -> Option<&ModelList<DynRoot>> {
        match self.children.get(usize::from(index))? {
            DynChild::List(list) => Some(&list.storage().value),
            DynChild::Model(_) | DynChild::Map(_) | DynChild::Set(_) => None,
        }
    }

    /// Owned map `index` of the schema.
    pub fn map_mut(&mut self, index: u16) -> Option<&mut ModelMap<Vec<u8>, DynRoot>> {
        match self.children.get_mut(usize::from(index))? {
            DynChild::Map(map) => Some(&mut map.storage_mut().value),
            DynChild::Model(_) | DynChild::List(_) | DynChild::Set(_) => None,
        }
    }

    /// Owned map `index` of the schema.
    pub fn map(&self, index: u16) -> Option<&ModelMap<Vec<u8>, DynRoot>> {
        match self.children.get(usize::from(index))? {
            DynChild::Map(map) => Some(&map.storage().value),
            DynChild::Model(_) | DynChild::List(_) | DynChild::Set(_) => None,
        }
    }

    /// Owned set `index` of the schema.
    pub fn set_mut(&mut self, index: u16) -> Option<&mut ModelSet<Vec<u8>>> {
        match self.children.get_mut(usize::from(index))? {
            DynChild::Set(set) => Some(&mut set.storage_mut().value),
            DynChild::Model(_) | DynChild::List(_) | DynChild::Map(_) => None,
        }
    }

    /// Owned set `index` of the schema.
    pub fn set(&self, index: u16) -> Option<&ModelSet<Vec<u8>>> {
        match self.children.get(usize::from(index))? {
            DynChild::Set(set) => Some(&set.storage().value),
            DynChild::Model(_) | DynChild::List(_) | DynChild::Map(_) => None,
        }
    }

    fn child(&self, index: u16) -> Option<&DynRoot> {
        match self.children.get(usize::from(index))? {
            DynChild::Model(child) => Some(&child.0.value),
            DynChild::List(_) | DynChild::Map(_) | DynChild::Set(_) => None,
        }
    }

    fn child_mut(&mut self, index: u16) -> Option<&mut DynRoot> {
        match self.children.get_mut(usize::from(index))? {
            DynChild::Model(child) => Some(&mut child.0.value),
            DynChild::List(_) | DynChild::Map(_) | DynChild::Set(_) => None,
        }
    }

    /// Every host of this instance's tree, its own first.
    pub fn for_each_host(&self, visit: &mut dyn FnMut(&Rc<dyn ErasedModelHost>)) {
        visit(&self.host);
        for child in &self.children {
            match child {
                DynChild::Model(child) => child.0.value.for_each_host(visit),
                DynChild::List(list) => {
                    for item in list.storage().value.iter() {
                        item.0.value.for_each_host(visit);
                    }
                }
                DynChild::Map(map) => {
                    for item in map.storage().value.values() {
                        item.0.value.for_each_host(visit);
                    }
                }
                DynChild::Set(_) => {}
            }
        }
    }

    fn discard_all(&self) {
        self.for_each_host(&mut |host| host.discard());
    }
}

/// Deepest chain of owned instances below a dynamic root, list items
/// included.
pub const DYN_MAX_DEPTH: usize = 16;

/// A native path to a dynamic instance, erased so one type serves any
/// depth.
trait ErasedPath<R: Model> {
    fn erased_read<'a>(&self, value: &'a R) -> &'a DynRoot;
    fn erased_write<'a>(&self, value: &'a mut R) -> &'a mut DynRoot;
    fn erased_metadata(
        &self,
        root: &ModelMetadata<R>,
        read: &mut dyn FnMut(&ModelMetadata<DynRoot>),
    );
    fn erased_update(
        &self,
        value: &mut R,
        pending: &mut R::PendingWatches,
        update: &mut ModelUpdate<'_, DynRoot>,
    ) -> bool;
}

impl<R: Model, P: ModelPath<R, Target = DynRoot>> ErasedPath<R> for P {
    fn erased_read<'a>(&self, value: &'a R) -> &'a DynRoot {
        ModelPath::read(self, value)
    }
    fn erased_write<'a>(&self, value: &'a mut R) -> &'a mut DynRoot {
        ModelPath::write(self, value)
    }
    fn erased_metadata(
        &self,
        root: &ModelMetadata<R>,
        read: &mut dyn FnMut(&ModelMetadata<DynRoot>),
    ) {
        ModelPath::metadata(self, root, read);
    }
    fn erased_update(
        &self,
        value: &mut R,
        pending: &mut R::PendingWatches,
        update: &mut ModelUpdate<'_, DynRoot>,
    ) -> bool {
        ModelPath::update(self, value, pending, update)
    }
}

/// The path of a dynamic instance: a native path to the dynamic instance
/// it descends from, then single-instance child indices. Children of any
/// depth share this type, so registering them does not nest path types.
#[doc(hidden)]
pub struct DynPath<R: Model> {
    base: Rc<dyn ErasedPath<R>>,
    steps: [u16; DYN_MAX_DEPTH],
    len: u8,
}

impl<R: Model> Clone for DynPath<R> {
    fn clone(&self) -> Self {
        Self {
            base: Rc::clone(&self.base),
            steps: self.steps,
            len: self.len,
        }
    }
}

impl<R: Model> DynPath<R> {
    fn of<P: ModelPath<R, Target = DynRoot>>(path: P) -> Self {
        match (&path as &dyn Any).downcast_ref::<Self>() {
            Some(path) => path.clone(),
            None => Self {
                base: Rc::new(path),
                steps: [0; DYN_MAX_DEPTH],
                len: 0,
            },
        }
    }

    fn steps(&self) -> &[u16] {
        &self.steps[..usize::from(self.len)]
    }

    fn then(&self, index: u16) -> Self {
        let mut path = self.clone();
        let len = usize::from(path.len);
        assert!(len < DYN_MAX_DEPTH, "dynamic model children nest too deep");
        path.steps[len] = index;
        path.len += 1;
        path
    }
}

fn walk<'a>(value: &'a DynRoot, steps: &[u16]) -> &'a DynRoot {
    steps.iter().fold(value, |value, &i| {
        value
            .child(i)
            .expect("a dynamic path names an owned instance")
    })
}

fn walk_mut<'a>(value: &'a mut DynRoot, steps: &[u16]) -> &'a mut DynRoot {
    let mut value = value;
    for &i in steps {
        value = value
            .child_mut(i)
            .expect("a dynamic path names an owned instance");
    }
    value
}

impl<R: Model> ModelPath<R> for DynPath<R> {
    type Target = DynRoot;

    fn read<'a>(&self, value: &'a R) -> &'a DynRoot {
        walk(self.base.erased_read(value), self.steps())
    }

    fn write<'a>(&self, value: &'a mut R) -> &'a mut DynRoot {
        walk_mut(self.base.erased_write(value), self.steps())
    }

    fn metadata<O>(
        &self,
        root: &ModelMetadata<R>,
        read: impl FnOnce(&ModelMetadata<DynRoot>) -> O,
    ) -> O {
        let mut read = Some(read);
        let mut out = None;
        self.base.erased_metadata(root, &mut |metadata| {
            let metadata = self.steps().iter().fold(metadata, |metadata, &i| {
                match &metadata.children().nodes()[usize::from(i)] {
                    DynChildNode::Model(node) => node.metadata(),
                    DynChildNode::List(_) | DynChildNode::Map(_) | DynChildNode::Set(_) => {
                        panic!("a dynamic path names an owned instance")
                    }
                }
            });
            out = read.take().map(|read| read(metadata));
        });
        out.expect("the path's metadata was read")
    }

    fn update(
        &self,
        value: &mut R,
        pending: &mut R::PendingWatches,
        update: &mut ModelUpdate<'_, DynRoot>,
    ) -> bool {
        if self.len == 0 {
            return self.base.erased_update(value, pending, update);
        }
        // A dynamic instance records no change kinds: its pending watches
        // are empty, wherever it sits.
        update(self.write(value)).is_some()
    }
}

/// The path of an owned list of a dynamic instance.
#[doc(hidden)]
pub struct DynListPath<R: Model> {
    owner: DynPath<R>,
    index: u16,
}

impl<R: Model> Clone for DynListPath<R> {
    fn clone(&self) -> Self {
        Self {
            owner: self.owner.clone(),
            index: self.index,
        }
    }
}

impl<R: Model> ModelPath<R> for DynListPath<R> {
    type Target = ModelList<DynRoot>;

    fn read<'a>(&self, value: &'a R) -> &'a ModelList<DynRoot> {
        self.owner
            .read(value)
            .list(self.index)
            .expect("a dynamic list path names an owned list")
    }

    fn write<'a>(&self, value: &'a mut R) -> &'a mut ModelList<DynRoot> {
        self.owner
            .write(value)
            .list_mut(self.index)
            .expect("a dynamic list path names an owned list")
    }

    fn metadata<O>(
        &self,
        root: &ModelMetadata<R>,
        read: impl FnOnce(&ModelMetadata<ModelList<DynRoot>>) -> O,
    ) -> O {
        self.owner.metadata(root, |metadata| {
            match &metadata.children().nodes()[usize::from(self.index)] {
                DynChildNode::List(node) => read(node.metadata()),
                DynChildNode::Model(_) | DynChildNode::Map(_) | DynChildNode::Set(_) => {
                    panic!("a dynamic list path names an owned list")
                }
            }
        })
    }

    fn update(
        &self,
        value: &mut R,
        _: &mut R::PendingWatches,
        update: &mut ModelUpdate<'_, ModelList<DynRoot>>,
    ) -> bool {
        let DynChild::List(list) = &mut self.owner.write(value).children[usize::from(self.index)]
        else {
            panic!("a dynamic list path names an owned list");
        };
        let storage = list.storage_mut();
        let Some(change) = update(&mut storage.value) else {
            return false;
        };
        ModelList::<DynRoot>::record_change(&mut storage.pending, change);
        true
    }
}

/// The path of an owned map of a dynamic instance.
#[doc(hidden)]
pub struct DynMapPath<R: Model> {
    owner: DynPath<R>,
    index: u16,
}

impl<R: Model> Clone for DynMapPath<R> {
    fn clone(&self) -> Self {
        Self {
            owner: self.owner.clone(),
            index: self.index,
        }
    }
}

impl<R: Model> ModelPath<R> for DynMapPath<R> {
    type Target = ModelMap<Vec<u8>, DynRoot>;

    fn read<'a>(&self, value: &'a R) -> &'a ModelMap<Vec<u8>, DynRoot> {
        self.owner
            .read(value)
            .map(self.index)
            .expect("a dynamic map path names an owned map")
    }

    fn write<'a>(&self, value: &'a mut R) -> &'a mut ModelMap<Vec<u8>, DynRoot> {
        self.owner
            .write(value)
            .map_mut(self.index)
            .expect("a dynamic map path names an owned map")
    }

    fn metadata<O>(
        &self,
        root: &ModelMetadata<R>,
        read: impl FnOnce(&ModelMetadata<ModelMap<Vec<u8>, DynRoot>>) -> O,
    ) -> O {
        self.owner.metadata(root, |metadata| {
            match &metadata.children().nodes()[usize::from(self.index)] {
                DynChildNode::Map(node) => read(node.metadata()),
                DynChildNode::Model(_) | DynChildNode::List(_) | DynChildNode::Set(_) => {
                    panic!("a dynamic map path names an owned map")
                }
            }
        })
    }

    fn update(
        &self,
        value: &mut R,
        _: &mut R::PendingWatches,
        update: &mut ModelUpdate<'_, ModelMap<Vec<u8>, DynRoot>>,
    ) -> bool {
        let DynChild::Map(map) = &mut self.owner.write(value).children[usize::from(self.index)]
        else {
            panic!("a dynamic map path names an owned map");
        };
        let storage = map.storage_mut();
        let Some(change) = update(&mut storage.value) else {
            return false;
        };
        ModelMap::<Vec<u8>, DynRoot>::record_change(&mut storage.pending, change);
        true
    }
}

/// The path of an owned set of a dynamic instance.
#[doc(hidden)]
pub struct DynSetPath<R: Model> {
    owner: DynPath<R>,
    index: u16,
}

impl<R: Model> Clone for DynSetPath<R> {
    fn clone(&self) -> Self {
        Self {
            owner: self.owner.clone(),
            index: self.index,
        }
    }
}

impl<R: Model> ModelPath<R> for DynSetPath<R> {
    type Target = ModelSet<Vec<u8>>;

    fn read<'a>(&self, value: &'a R) -> &'a ModelSet<Vec<u8>> {
        self.owner
            .read(value)
            .set(self.index)
            .expect("a dynamic set path names an owned set")
    }

    fn write<'a>(&self, value: &'a mut R) -> &'a mut ModelSet<Vec<u8>> {
        self.owner
            .write(value)
            .set_mut(self.index)
            .expect("a dynamic set path names an owned set")
    }

    fn metadata<O>(
        &self,
        root: &ModelMetadata<R>,
        read: impl FnOnce(&ModelMetadata<ModelSet<Vec<u8>>>) -> O,
    ) -> O {
        self.owner.metadata(root, |metadata| {
            match &metadata.children().nodes()[usize::from(self.index)] {
                DynChildNode::Set(node) => read(node.metadata()),
                DynChildNode::Model(_) | DynChildNode::List(_) | DynChildNode::Map(_) => {
                    panic!("a dynamic set path names an owned set")
                }
            }
        })
    }

    fn update(
        &self,
        value: &mut R,
        _: &mut R::PendingWatches,
        update: &mut ModelUpdate<'_, ModelSet<Vec<u8>>>,
    ) -> bool {
        let DynChild::Set(set) = &mut self.owner.write(value).children[usize::from(self.index)]
        else {
            panic!("a dynamic set path names an owned set");
        };
        let storage = set.storage_mut();
        let Some(change) = update(&mut storage.value) else {
            return false;
        };
        ModelSet::<Vec<u8>>::record_change(&mut storage.pending, change);
        true
    }
}

enum DynChildNode {
    Model(ChildNode<DynRoot>),
    List(ChildNode<ModelList<DynRoot>>),
    Map(ChildNode<ModelMap<Vec<u8>, DynRoot>>),
    Set(ChildNode<ModelSet<Vec<u8>>>),
}

/// Registers the child nodes of an item that arrives in a prepared slot.
type BuildChildren = Box<dyn Fn(&mut DynRoot) -> Vec<DynChildNode>>;

/// The child nodes of a dynamic instance's owned children. A list slot
/// prepared before it holds an item registers them when the item arrives,
/// as only the item tells their shape.
#[doc(hidden)]
pub struct DynChildren {
    /// The host of the instance these children belong to: the instance it
    /// was registered or last activated with.
    host: RefCell<Option<Rc<dyn ErasedModelHost>>>,
    nodes: OnceCell<Vec<DynChildNode>>,
    build: Option<BuildChildren>,
}

fn register_children<R: Model>(
    root: &Weak<ModelRoot<R>>,
    owner: BindingOwner,
    path: &DynPath<R>,
    value: &mut DynRoot,
) -> Vec<DynChildNode> {
    (0u16..)
        .zip(&mut value.children)
        .map(|(i, child)| match child {
            DynChild::Model(child) => DynChildNode::Model(ChildNode::new::<R, DynPath<R>>(
                root,
                owner,
                path.then(i),
                Some(&mut child.0),
            )),
            DynChild::List(list) => DynChildNode::List(ChildNode::new::<R, DynListPath<R>>(
                root,
                owner,
                DynListPath {
                    owner: path.clone(),
                    index: i,
                },
                Some(list.storage_mut()),
            )),
            DynChild::Map(map) => DynChildNode::Map(ChildNode::new::<R, DynMapPath<R>>(
                root,
                owner,
                DynMapPath {
                    owner: path.clone(),
                    index: i,
                },
                Some(map.storage_mut()),
            )),
            DynChild::Set(set) => DynChildNode::Set(ChildNode::new::<R, DynSetPath<R>>(
                root,
                owner,
                DynSetPath {
                    owner: path.clone(),
                    index: i,
                },
                Some(set.storage_mut()),
            )),
        })
        .collect()
}

impl DynChildren {
    fn nodes(&self) -> &[DynChildNode] {
        self.nodes.get().map_or(&[], Vec::as_slice)
    }

    fn each(
        &self,
        model: impl Fn(&ChildNode<DynRoot>),
        list: impl Fn(&ChildNode<ModelList<DynRoot>>),
        map: impl Fn(&ChildNode<ModelMap<Vec<u8>, DynRoot>>),
        set: impl Fn(&ChildNode<ModelSet<Vec<u8>>>),
    ) {
        for node in self.nodes() {
            match node {
                DynChildNode::Model(node) => model(node),
                DynChildNode::List(node) => list(node),
                DynChildNode::Map(node) => map(node),
                DynChildNode::Set(node) => set(node),
            }
        }
    }
}

impl ModelChildren<DynRoot> for DynChildren {
    fn register<R: Model, P: ModelPath<R, Target = DynRoot>>(
        root: &Weak<ModelRoot<R>>,
        owner: BindingOwner,
        path: P,
        value: &mut Option<&mut DynRoot>,
    ) -> Self {
        let path = DynPath::of(path);
        match value.as_deref_mut() {
            Some(value) => Self {
                host: RefCell::new(Some(Rc::clone(&value.host))),
                nodes: OnceCell::from(register_children(root, owner, &path, value)),
                build: None,
            },
            None => {
                let root = root.clone();
                Self {
                    host: RefCell::new(None),
                    nodes: OnceCell::new(),
                    build: Some(Box::new(move |value| {
                        register_children(&root, owner, &path, value)
                    })),
                }
            }
        }
    }

    fn begin(&self, value: &DynRoot) {
        for (node, child) in self.nodes().iter().zip(&value.children) {
            match (node, child) {
                (DynChildNode::Model(node), DynChild::Model(child)) => node.begin(&child.0),
                (DynChildNode::List(node), DynChild::List(list)) => node.begin(list.storage()),
                (DynChildNode::Map(node), DynChild::Map(map)) => node.begin(map.storage()),
                (DynChildNode::Set(node), DynChild::Set(set)) => node.begin(set.storage()),
                _ => {}
            }
        }
    }

    fn is_writable(&self) -> bool {
        self.nodes().iter().all(|node| match node {
            DynChildNode::Model(node) => node.is_writable(),
            DynChildNode::List(node) => node.is_writable(),
            DynChildNode::Map(node) => node.is_writable(),
            DynChildNode::Set(node) => node.is_writable(),
        })
    }

    fn accepts(&self, value: &DynRoot) -> bool {
        if self.nodes.get().is_none() {
            return true;
        }
        value.children.len() == self.nodes().len()
            && self
                .nodes()
                .iter()
                .zip(&value.children)
                .all(|(node, child)| match (node, child) {
                    (DynChildNode::Model(node), DynChild::Model(child)) => {
                        node.accepts(&child.0.value)
                    }
                    (DynChildNode::List(node), DynChild::List(list)) => {
                        node.accepts(&list.storage().value)
                    }
                    (DynChildNode::Map(node), DynChild::Map(map)) => {
                        node.accepts(&map.storage().value)
                    }
                    (DynChildNode::Set(node), DynChild::Set(set)) => {
                        node.accepts(&set.storage().value)
                    }
                    _ => false,
                })
    }

    fn can_rebind(&self, value: &DynRoot, owner: BindingOwner) -> bool {
        self.nodes()
            .iter()
            .zip(&value.children)
            .all(|(node, child)| match (node, child) {
                (DynChildNode::Model(node), DynChild::Model(child)) => {
                    node.can_rebind(&child.0.value, owner)
                }
                (DynChildNode::List(node), DynChild::List(list)) => {
                    node.can_rebind(&list.storage().value, owner)
                }
                (DynChildNode::Map(node), DynChild::Map(map)) => {
                    node.can_rebind(&map.storage().value, owner)
                }
                (DynChildNode::Set(node), DynChild::Set(set)) => {
                    node.can_rebind(&set.storage().value, owner)
                }
                _ => false,
            })
    }

    fn can_activate(&self, value: &DynRoot, owner: BindingOwner) -> bool {
        self.nodes()
            .iter()
            .zip(&value.children)
            .all(|(node, child)| match (node, child) {
                (DynChildNode::Model(node), DynChild::Model(child)) => {
                    node.can_activate(&child.0, owner)
                }
                (DynChildNode::List(node), DynChild::List(list)) => {
                    node.can_activate(list.storage(), owner)
                }
                (DynChildNode::Map(node), DynChild::Map(map)) => {
                    node.can_activate(map.storage(), owner)
                }
                (DynChildNode::Set(node), DynChild::Set(set)) => {
                    node.can_activate(set.storage(), owner)
                }
                _ => false,
            })
    }

    fn activate(&self, value: &mut DynRoot, owner: BindingOwner) {
        *self.host.borrow_mut() = Some(Rc::clone(&value.host));
        if self.nodes.get().is_none() {
            // Registering the item's children activates them.
            let build = self
                .build
                .as_ref()
                .expect("an unprepared dynamic node can build");
            let _ = self.nodes.set(build(value));
            return;
        }
        for (node, child) in self.nodes().iter().zip(&mut value.children) {
            match (node, child) {
                (DynChildNode::Model(node), DynChild::Model(child)) => {
                    node.activate_prepared(&mut child.0, owner);
                }
                (DynChildNode::List(node), DynChild::List(list)) => {
                    node.activate_prepared(list.storage_mut(), owner);
                }
                (DynChildNode::Map(node), DynChild::Map(map)) => {
                    node.activate_prepared(map.storage_mut(), owner);
                }
                (DynChildNode::Set(node), DynChild::Set(set)) => {
                    node.activate_prepared(set.storage_mut(), owner);
                }
                _ => {}
            }
        }
    }

    fn extract(&self, value: &mut DynRoot) {
        for (node, child) in self.nodes().iter().zip(&mut value.children) {
            match (node, child) {
                (DynChildNode::Model(node), DynChild::Model(child)) => node.extract(&mut child.0),
                (DynChildNode::List(node), DynChild::List(list)) => {
                    node.extract(list.storage_mut());
                }
                (DynChildNode::Map(node), DynChild::Map(map)) => {
                    node.extract(map.storage_mut());
                }
                (DynChildNode::Set(node), DynChild::Set(set)) => {
                    node.extract(set.storage_mut());
                }
                _ => {}
            }
        }
    }

    fn finish(&self, value: &mut DynRoot, reset: bool) {
        for (node, child) in self.nodes().iter().zip(&mut value.children) {
            match (node, child) {
                (DynChildNode::Model(node), DynChild::Model(child)) => {
                    node.finish(&mut child.0, reset);
                }
                (DynChildNode::List(node), DynChild::List(list)) => {
                    node.finish(list.storage_mut(), reset);
                }
                (DynChildNode::Map(node), DynChild::Map(map)) => {
                    node.finish(map.storage_mut(), reset);
                }
                (DynChildNode::Set(node), DynChild::Set(set)) => {
                    node.finish(set.storage_mut(), reset);
                }
                _ => {}
            }
        }
    }

    fn capture_after(&self, value: &DynRoot) {
        for (node, child) in self.nodes().iter().zip(&value.children) {
            match (node, child) {
                (DynChildNode::Model(node), DynChild::Model(child)) => {
                    node.capture_after(&child.0);
                }
                (DynChildNode::List(node), DynChild::List(list)) => {
                    node.capture_after(list.storage());
                }
                (DynChildNode::Map(node), DynChild::Map(map)) => {
                    node.capture_after(map.storage());
                }
                (DynChildNode::Set(node), DynChild::Set(set)) => {
                    node.capture_after(set.storage());
                }
                _ => {}
            }
        }
    }

    fn publish(&self) {
        if let Some(host) = self.host.borrow().as_ref() {
            host.publish();
        }
        self.each(
            ChildNode::publish,
            ChildNode::publish,
            ChildNode::publish,
            ChildNode::publish,
        );
    }

    fn deliver(&self) {
        self.each(
            ChildNode::deliver,
            ChildNode::deliver,
            ChildNode::deliver,
            ChildNode::deliver,
        );
    }

    fn discard(&self) {
        self.each(
            ChildNode::discard,
            ChildNode::discard,
            ChildNode::discard,
            ChildNode::discard,
        );
    }

    fn retire(&self) {
        self.each(
            ChildNode::retire,
            ChildNode::retire,
            ChildNode::retire,
            ChildNode::retire,
        );
    }
}

#[doc(hidden)]
pub struct DynHandle(ModelRef<DynRoot>);

impl Clone for DynHandle {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl ModelHandle for DynHandle {
    type Data = DynRoot;

    fn access(&self) -> &ModelRef<DynRoot> {
        &self.0
    }
}

#[doc(hidden)]
pub struct DynOwned(OwnedStorage<DynRoot>);

impl From<DynRoot> for DynOwned {
    fn from(value: DynRoot) -> Self {
        Self(OwnedStorage::new(value))
    }
}

impl core::ops::Deref for DynOwned {
    type Target = DynRoot;

    fn deref(&self) -> &DynRoot {
        &self.0.value
    }
}

impl core::ops::DerefMut for DynOwned {
    fn deref_mut(&mut self) -> &mut DynRoot {
        &mut self.0.value
    }
}

impl OwnedModel for DynOwned {
    type Data = DynRoot;

    fn storage(&self) -> &OwnedStorage<DynRoot> {
        &self.0
    }

    fn storage_mut(&mut self) -> &mut OwnedStorage<DynRoot> {
        &mut self.0
    }

    fn into_data(self) -> DynRoot {
        self.0.into_data()
    }
}

impl ModelMethods for DynRoot {
    type DerivedSnapshot = ();
    type DerivedChanges = [bool; 0];
    type DerivedSources = [ModelSource; 0];
    type Events = ();
    type Routes = ();
    type ItemRoutes = ();

    fn derived_snapshot(&self) -> Self::DerivedSnapshot {}

    fn compare_derived(&self, _: &()) -> Self::DerivedChanges {
        []
    }

    fn unchanged_derived() -> Self::DerivedChanges {
        []
    }

    fn derived_sources() -> Self::DerivedSources {
        []
    }

    fn publish_derived(_: &Self::DerivedSources, _: Self::DerivedChanges) {}

    fn take_events(&mut self) -> Self::Events {}

    fn routes() -> Self::Routes {}

    fn retire_routes(_: &Self::Routes) {}

    fn item_routes() -> Self::ItemRoutes {}

    fn retire_item_routes(_: &Self::ItemRoutes) {}

    fn deliver_events(_: &Self::Routes, _: Self::Events, _: Option<(ModelItemId, &())>) {}
}

/// The persistence state of a dynamic instance's root.
#[cfg(feature = "persistence")]
type DynPersistence = super::persistence::DynCandidate;
#[cfg(not(feature = "persistence"))]
type DynPersistence = ();

impl Model for DynRoot {
    type Persistence = DynPersistence;
    type Handle = DynHandle;
    type Owned = DynOwned;
    type Snapshot = ();
    type ObservationChanges = [bool; 0];
    type Sources = [ModelSource; 0];
    type Change = ();
    type Watches = [ModelWatch; 0];
    type PendingWatches = [bool; 0];
    type Children = DynChildren;

    fn handle(access: ModelRef<Self>) -> Self::Handle {
        DynHandle(access)
    }

    fn snapshot(&self) -> Self::Snapshot {}

    fn compare_observed(&self, _: &mut Self::Snapshot) -> Self::ObservationChanges {
        []
    }

    fn unchanged_observed() -> Self::ObservationChanges {
        []
    }

    fn sources() -> Self::Sources {
        []
    }

    // The host publishes the fields' sources it keeps, through the
    // instance's children (see `DynChildren::publish`).
    fn publish(_: &Self::Sources, _: Self::ObservationChanges) {}

    fn watches() -> Self::Watches {
        []
    }

    fn pending_watches() -> Self::PendingWatches {
        []
    }

    fn record_change(_: &mut Self::PendingWatches, _: Self::Change) {}
}

/// Where a dynamic instance sits in its tree: owned-instance indices and,
/// for a list or map item, the collection's index and the item's identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub enum DynStep {
    Child(u16),
    Item(u16, ModelItemId),
    MapItem(u16, ModelItemId),
}

/// A registered dynamic instance: a root, an owned child of one, or an item
/// of an owned list. Its updates run on the root, so an update of any
/// instance of a tree is one of the root's. Dropping the last instance of
/// a tree retires its registration.
#[doc(hidden)]
pub struct DynModel {
    registration: Rc<RegisteredModel<DynRoot>>,
    steps: Vec<DynStep>,
}

impl DynModel {
    /// Register a root instance and what it owns in `world`.
    pub fn register(world: &mut crate::ecs::World, node: DynNode) -> Self {
        let (registration, _) = super::register(world, DynRoot::new(node));
        Self {
            registration: Rc::new(registration),
            steps: Vec::new(),
        }
    }

    fn then(&self, step: DynStep) -> Self {
        assert!(
            self.steps.len() < DYN_MAX_DEPTH,
            "dynamic model children nest too deep"
        );
        let mut steps = Vec::with_capacity(self.steps.len() + 1);
        steps.extend_from_slice(&self.steps);
        steps.push(step);
        Self {
            registration: Rc::clone(&self.registration),
            steps,
        }
    }

    /// The owned instance at `index` of this instance's schema.
    pub fn child(&self, index: u16) -> Self {
        self.then(DynStep::Child(index))
    }

    /// Item `id` of owned list `list` of this instance's schema.
    pub fn item(&self, list: u16, id: ModelItemId) -> Self {
        self.then(DynStep::Item(list, id))
    }

    /// Item `id` of owned map `map` of this instance's schema.
    pub fn map_item(&self, map: u16, id: ModelItemId) -> Self {
        self.then(DynStep::MapItem(map, id))
    }

    /// Whether this instance is the root of its tree.
    pub fn is_root(&self) -> bool {
        self.steps.is_empty()
    }

    /// Whether `other` is an instance of the same tree.
    pub fn same_tree(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.registration, &other.registration)
    }

    fn root(&self) -> &ModelRoot<DynRoot> {
        &self.registration.root
    }

    /// Whether an update of this instance's tree is running: a write now
    /// joins it.
    pub fn is_updating(&self) -> bool {
        self.root().updating.get()
    }

    /// Whether [`update`](Self::update) would run instead of panicking: the
    /// tree is alive and healthy, writes are allowed here, and no update of
    /// it is running.
    pub fn ready(&self, write: bool) -> bool {
        self.root().ready_path(&RootPath, write)
    }

    /// Whether an operation through a [`list`](Self::list) handle would run
    /// instead of panicking: as [`ready(true)`](Self::ready), except that a
    /// list being iterated is the operation's own
    /// [`CollectionError::Iterating`](super::CollectionError::Iterating).
    pub fn can_update(&self) -> bool {
        self.root().can_update()
    }

    /// This instance's value inside `root`, its tree's root value; none for
    /// a removed list or map item.
    pub fn locate<'a>(&self, root: &'a DynRoot) -> Option<&'a DynRoot> {
        self.steps.iter().try_fold(root, |value, step| match *step {
            DynStep::Child(i) => value.child(i),
            DynStep::Item(list, id) => value.list(list)?.get_by_id(id).map(|item| &item.0.value),
            DynStep::MapItem(map, id) => value.map(map)?.get_by_id(id).map(|item| &item.0.value),
        })
    }

    /// As [`locate`](Self::locate), mutably.
    pub fn locate_mut<'a>(&self, root: &'a mut DynRoot) -> Option<&'a mut DynRoot> {
        let mut value = root;
        for step in &self.steps {
            value = match *step {
                DynStep::Child(i) => value.child_mut(i)?,
                DynStep::Item(list, id) => &mut value.list_mut(list)?.get_by_id_mut(id)?.0.value,
                DynStep::MapItem(map, id) => &mut value.map_mut(map)?.get_by_id_mut(id)?.0.value,
            };
        }
        Some(value)
    }

    /// Item `id` of this instance's owned list `list`, when this instance
    /// is that item of `owner`.
    pub fn item_of(&self, owner: &Self, list: u16) -> Option<ModelItemId> {
        let (last, parent) = self.steps.split_last()?;
        match *last {
            DynStep::Item(index, id)
                if index == list && self.same_tree(owner) && parent == owner.steps.as_slice() =>
            {
                Some(id)
            }
            _ => None,
        }
    }

    /// Item `id` of this instance's owned map `map`, when this instance
    /// is that item of `owner`.
    pub fn map_item_of(&self, owner: &Self, map: u16) -> Option<ModelItemId> {
        let (last, parent) = self.steps.split_last()?;
        match *last {
            DynStep::MapItem(index, id)
                if index == map && self.same_tree(owner) && parent == owner.steps.as_slice() =>
            {
                Some(id)
            }
            _ => None,
        }
    }

    /// The registered metadata of this instance, when it is still in its
    /// tree.
    fn with_metadata(&self, read: &mut dyn FnMut(&ModelMetadata<DynRoot>)) {
        fn walk(
            metadata: &ModelMetadata<DynRoot>,
            steps: &[DynStep],
            read: &mut dyn FnMut(&ModelMetadata<DynRoot>),
        ) {
            let Some((step, rest)) = steps.split_first() else {
                read(metadata);
                return;
            };
            match (*step, metadata.children().nodes()) {
                (DynStep::Child(i), nodes) => {
                    if let Some(DynChildNode::Model(node)) = nodes.get(usize::from(i)) {
                        walk(node.metadata(), rest, read);
                    }
                }
                (DynStep::Item(list, id), nodes) => {
                    if let Some(DynChildNode::List(node)) = nodes.get(usize::from(list)) {
                        let state = &node.metadata().children().0;
                        if state.generation(id.slot) == Some(id.generation) {
                            walk(state.node(id.slot).metadata(), rest, read);
                        }
                    }
                }
                (DynStep::MapItem(map, id), nodes) => {
                    if let Some(DynChildNode::Map(node)) = nodes.get(usize::from(map)) {
                        let members = node.handle().members_handle();
                        if let Some(access) = members.access().upgrade() {
                            access.metadata(&mut |list_meta| {
                                let state = &list_meta.children().0;
                                if state.generation(id.slot) == Some(id.generation) {
                                    walk(state.node(id.slot).metadata(), rest, read);
                                }
                            });
                        }
                    }
                }
            }
        }
        ModelAccess::metadata(self.root(), &mut |metadata| {
            walk(metadata, &self.steps, read);
        });
    }

    /// The registered handle of this instance's owned list `index`, whose
    /// operations each run as an update of the tree, as a declared model's
    /// list handle's do; none for a removed item or a list the schema does
    /// not have.
    pub fn list(&self, index: u16) -> Option<ModelListHandle<DynRoot>> {
        let mut out = None;
        self.with_metadata(&mut |metadata| {
            if let Some(DynChildNode::List(node)) =
                metadata.children().nodes().get(usize::from(index))
            {
                out = Some(node.handle());
            }
        });
        out
    }

    /// The registered handle of this instance's owned map `index`.
    pub fn map(&self, index: u16) -> Option<ModelMapHandle<Vec<u8>, DynRoot>> {
        let mut out = None;
        self.with_metadata(&mut |metadata| {
            if let Some(DynChildNode::Map(node)) =
                metadata.children().nodes().get(usize::from(index))
            {
                out = Some(node.handle());
            }
        });
        out
    }

    /// The member list handle backing this instance's owned map `index`.
    pub fn map_members(&self, index: u16) -> Option<ModelListHandle<DynRoot>> {
        self.map(index).map(|handle| handle.members_handle())
    }

    /// The registered handle of this instance's owned set `index`.
    pub fn set(&self, index: u16) -> Option<ModelSetHandle<Vec<u8>>> {
        let mut out = None;
        self.with_metadata(&mut |metadata| {
            if let Some(DynChildNode::Set(node)) =
                metadata.children().nodes().get(usize::from(index))
            {
                out = Some(node.handle());
            }
        });
        out
    }

    /// Read this instance's owned list `index` outside an update, tracking
    /// its structure as a declared model's list handle's reads do; none for
    /// a removed item or a list the schema does not have.
    ///
    /// # Panics
    ///
    /// When [`ready(false)`](Self::ready) is false.
    pub fn read_list<O>(
        &self,
        index: u16,
        read: impl FnOnce(&ModelList<DynRoot>) -> O,
    ) -> Option<O> {
        let handle = self.list(index)?;
        Some(super::read_model(&handle, |value, metadata| {
            metadata.sources[0].track();
            read(value)
        }))
    }

    /// Read this instance's owned map `index` outside an update, tracking
    /// its structure as a declared model's map handle's reads do.
    ///
    /// # Panics
    ///
    /// When [`ready(false)`](Self::ready) is false.
    pub fn read_map<O>(
        &self,
        index: u16,
        read: impl FnOnce(&ModelMap<Vec<u8>, DynRoot>) -> O,
    ) -> Option<O> {
        let handle = self.map(index)?;
        handle.members_handle().observe_structure();
        Some(super::read_model(&handle, |value, _| read(value)))
    }

    /// Read this instance's owned set `index` outside an update, tracking
    /// its membership version as a declared model's set handle's reads do.
    ///
    /// # Panics
    ///
    /// When [`ready(false)`](Self::ready) is false.
    pub fn read_set<O>(&self, index: u16, read: impl FnOnce(&ModelSet<Vec<u8>>) -> O) -> Option<O> {
        let handle = self.set(index)?;
        Some(super::read_model(&handle, |value, metadata| {
            metadata.sources[0].track();
            read(value)
        }))
    }

    /// Read the tree's root value outside an update.
    ///
    /// # Panics
    ///
    /// When [`ready(false)`](Self::ready) is false.
    pub fn read<O>(&self, read: impl FnOnce(&DynRoot) -> O) -> O {
        let mut read = Some(read);
        let mut out = None;
        ModelAccess::read(self.root(), &mut |value, _| {
            out = read.take().map(|read| read(value));
        });
        out.expect("the root was read")
    }

    /// Make updates of this instance's tree mark `candidate` (none: no
    /// candidate), as an update marks its root's own; returns the previous
    /// one.
    #[cfg(feature = "persistence")]
    pub fn set_candidate(
        &self,
        candidate: Option<Rc<super::Candidate>>,
    ) -> Option<Rc<super::Candidate>> {
        self.root().persistence.replace(candidate)
    }

    /// Run one update of this instance's tree: `run` gets the tree's root
    /// value, writes the hosts' fields and the owned lists, and says
    /// whether the update is accepted. An accepted update publishes through
    /// the hosts of the tree; a rejected one keeps its writes and discards
    /// them from every host, publishing nothing.
    ///
    /// # Panics
    ///
    /// When [`ready(true)`](Self::ready) is false.
    pub fn update(&self, run: impl FnOnce(&mut DynRoot) -> bool) {
        let mut run = Some(run);
        let mut accepted = false;
        self.root().update_path(&RootPath, &mut |value| {
            accepted = run.take().expect("model access called more than once")(value);
            accepted.then_some(())
        });
        if !accepted {
            self.root().value.borrow().discard_all();
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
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
}
