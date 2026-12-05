//! Model instances whose fields live outside Rust, in a host such as the
//! bytecode VM: the host keeps the values and their observers, and a native
//! root runs its transactions, so an update is accepted, rejected, nested
//! and published exactly as a declared model's is. An instance's owned
//! children are child nodes of its root, as a declared model's are: their
//! updates are the root's.

use alloc::rc::{Rc, Weak};
use alloc::vec::Vec;
use core::any::Any;

use super::{
    BindingOwner, ChildNode, Model, ModelChildren, ModelHandle, ModelItemId, ModelMetadata,
    ModelMethods, ModelPath, ModelRef, ModelRoot, ModelUpdate, ModelWatch, OwnedModel,
    OwnedStorage, RegisteredModel, projection::RootPath,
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
}

/// One dynamic instance and the instances it owns, by the order its schema
/// lists them.
#[doc(hidden)]
pub struct DynNode {
    pub host: Rc<dyn ErasedModelHost>,
    pub children: Vec<DynNode>,
}

/// The value a dynamic instance holds: only its host, as the fields live
/// there, and its owned children.
#[doc(hidden)]
pub struct DynRoot {
    host: Rc<dyn ErasedModelHost>,
    children: Vec<DynOwned>,
}

impl DynRoot {
    fn new(node: DynNode) -> Self {
        Self {
            host: node.host,
            children: node
                .children
                .into_iter()
                .map(|child| Self::new(child).into())
                .collect(),
        }
    }

    fn discard_all(&self) {
        self.host.discard();
        for child in &self.children {
            child.0.value.discard_all();
        }
    }
}

/// Deepest chain of owned children below a dynamic root.
pub const DYN_MAX_DEPTH: usize = 16;

/// The owned child an instance is, as child indices from its root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DynPath {
    steps: [u16; DYN_MAX_DEPTH],
    len: u8,
}

impl DynPath {
    const ROOT: Self = Self {
        steps: [0; DYN_MAX_DEPTH],
        len: 0,
    };

    fn steps(&self) -> &[u16] {
        &self.steps[..usize::from(self.len)]
    }

    fn then(mut self, index: u16) -> Self {
        let len = usize::from(self.len);
        assert!(len < DYN_MAX_DEPTH, "dynamic model children nest too deep");
        self.steps[len] = index;
        self.len += 1;
        self
    }
}

impl ModelPath<DynRoot> for DynPath {
    type Target = DynRoot;

    fn read<'a>(&self, value: &'a DynRoot) -> &'a DynRoot {
        self.steps()
            .iter()
            .fold(value, |value, &i| &value.children[usize::from(i)].0.value)
    }

    fn write<'a>(&self, value: &'a mut DynRoot) -> &'a mut DynRoot {
        let mut value = value;
        for &i in self.steps() {
            value = &mut value.children[usize::from(i)].0.value;
        }
        value
    }

    fn metadata<O>(
        &self,
        root: &ModelMetadata<DynRoot>,
        read: impl FnOnce(&ModelMetadata<DynRoot>) -> O,
    ) -> O {
        let metadata = self.steps().iter().fold(root, |metadata, &i| {
            metadata.children().nodes[usize::from(i)].metadata()
        });
        read(metadata)
    }

    fn update(
        &self,
        value: &mut DynRoot,
        _: &mut [bool; 0],
        update: &mut ModelUpdate<'_, DynRoot>,
    ) -> bool {
        // A dynamic instance records no change kinds: its pending watches
        // are empty, wherever it sits.
        update(self.write(value)).is_some()
    }
}

/// The child nodes of a dynamic instance's owned children.
#[doc(hidden)]
pub struct DynChildren {
    nodes: Vec<ChildNode<DynRoot>>,
}

impl ModelChildren<DynRoot> for DynChildren {
    fn register<R: Model, P: ModelPath<R, Target = DynRoot>>(
        root: &Weak<ModelRoot<R>>,
        owner: BindingOwner,
        path: P,
        value: &mut Option<&mut DynRoot>,
    ) -> Self {
        // Children of any depth share one path type, so registering them
        // does not nest path types; a dynamic tree is rooted at a dynamic
        // instance.
        let root = (root as &dyn Any)
            .downcast_ref::<Weak<ModelRoot<DynRoot>>>()
            .expect("a dynamic model is owned by a dynamic model");
        let path = (&path as &dyn Any)
            .downcast_ref::<DynPath>()
            .copied()
            .or_else(|| {
                (&path as &dyn Any)
                    .is::<RootPath>()
                    .then_some(DynPath::ROOT)
            })
            .expect("a dynamic model's path is a dynamic path");
        let Some(value) = value.as_deref_mut() else {
            return Self { nodes: Vec::new() };
        };
        let nodes = (0u16..)
            .zip(&mut value.children)
            .map(|(i, child)| {
                ChildNode::new::<DynRoot, DynPath>(root, owner, path.then(i), Some(&mut child.0))
            })
            .collect();
        Self { nodes }
    }

    fn begin(&self, value: &DynRoot) {
        for (node, child) in self.nodes.iter().zip(&value.children) {
            node.begin(&child.0);
        }
    }

    fn is_writable(&self) -> bool {
        self.nodes.iter().all(ChildNode::is_writable)
    }

    fn accepts(&self, value: &DynRoot) -> bool {
        value.children.len() == self.nodes.len()
            && self
                .nodes
                .iter()
                .zip(&value.children)
                .all(|(node, child)| node.accepts(&child.0.value))
    }

    fn can_rebind(&self, value: &DynRoot, owner: BindingOwner) -> bool {
        self.nodes
            .iter()
            .zip(&value.children)
            .all(|(node, child)| node.can_rebind(&child.0.value, owner))
    }

    fn can_activate(&self, value: &DynRoot, owner: BindingOwner) -> bool {
        self.nodes
            .iter()
            .zip(&value.children)
            .all(|(node, child)| node.can_activate(&child.0, owner))
    }

    fn activate(&self, value: &mut DynRoot, owner: BindingOwner) {
        for (node, child) in self.nodes.iter().zip(&mut value.children) {
            node.activate_prepared(&mut child.0, owner);
        }
    }

    fn extract(&self, value: &mut DynRoot) {
        for (node, child) in self.nodes.iter().zip(&mut value.children) {
            node.extract(&mut child.0);
        }
    }

    fn finish(&self, value: &mut DynRoot, reset: bool) {
        for (node, child) in self.nodes.iter().zip(&mut value.children) {
            node.finish(&mut child.0, reset);
        }
    }

    fn capture_after(&self, value: &DynRoot) {
        for (node, child) in self.nodes.iter().zip(&value.children) {
            node.capture_after(&child.0);
        }
    }

    fn publish(&self) {
        self.nodes.iter().for_each(ChildNode::publish);
    }

    fn deliver(&self) {
        self.nodes.iter().for_each(ChildNode::deliver);
    }

    fn discard(&self) {
        self.nodes.iter().for_each(ChildNode::discard);
    }

    fn retire(&self) {
        self.nodes.iter().for_each(ChildNode::retire);
    }
}

/// The observation sources of a dynamic instance: its host, which publishes
/// the per-field sources it keeps.
#[doc(hidden)]
pub struct DynSources(Option<Rc<dyn ErasedModelHost>>);

impl AsRef<[ModelSource]> for DynSources {
    fn as_ref(&self) -> &[ModelSource] {
        &[]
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
    type Sources = DynSources;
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
        DynSources(None)
    }

    fn instance_sources(value: Option<&Self>) -> Self::Sources {
        DynSources(value.map(|value| Rc::clone(&value.host)))
    }

    fn publish(sources: &Self::Sources, _: Self::ObservationChanges) {
        if let Some(host) = &sources.0 {
            host.publish();
        }
    }

    fn watches() -> Self::Watches {
        []
    }

    fn pending_watches() -> Self::PendingWatches {
        []
    }

    fn record_change(_: &mut Self::PendingWatches, _: Self::Change) {}
}

/// A registered dynamic instance: a root, or an owned child of one. Its
/// updates run on the root, so an update of a child is one of the root's.
/// Dropping the last instance of a tree retires its registration.
#[doc(hidden)]
pub struct DynModel {
    registration: Rc<RegisteredModel<DynRoot>>,
    path: DynPath,
}

impl DynModel {
    /// Register a root instance and its owned children in `world`.
    pub fn register(world: &mut crate::ecs::World, node: DynNode) -> Self {
        let (registration, _) = super::register(world, DynRoot::new(node));
        Self {
            registration: Rc::new(registration),
            path: DynPath::ROOT,
        }
    }

    /// The owned child at `index` of this instance's schema.
    ///
    /// # Panics
    ///
    /// When the tree nests deeper than [`DYN_MAX_DEPTH`].
    pub fn child(&self, index: u16) -> Self {
        Self {
            registration: Rc::clone(&self.registration),
            path: self.path.then(index),
        }
    }

    /// Whether this instance is the root of its tree.
    pub fn is_root(&self) -> bool {
        self.path.len == 0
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
    /// instance is alive and healthy, writes are allowed here, and no update
    /// is running.
    pub fn ready(&self, write: bool) -> bool {
        self.root().ready_path(&self.path, write)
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

    /// Run one update: `run` writes the hosts' fields and says whether the
    /// update is accepted. An accepted update publishes through the hosts of
    /// the tree; a rejected one keeps its writes and discards them from
    /// every host, publishing nothing.
    ///
    /// # Panics
    ///
    /// When [`ready(true)`](Self::ready) is false.
    pub fn update(&self, run: impl FnOnce() -> bool) {
        let mut run = Some(run);
        let mut accepted = false;
        self.root().update_path(&self.path, &mut |_| {
            accepted = run.take().expect("model access called more than once")();
            accepted.then_some(())
        });
        if !accepted {
            self.root().value.borrow().discard_all();
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::{DynModel, DynNode, ErasedModelHost};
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
        model.update(|| {
            assert!(model.is_updating());
            assert!(!model.ready(true), "an update is running");
            true
        });
        assert_eq!(host.published.get(), 1);
        model.update(|| false);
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
                children: alloc::vec![DynNode {
                    host: child_host.clone(),
                    children: alloc::vec![leaf(&leaf_host)],
                }],
            },
        );
        let child = root.child(0);
        let grandchild = child.child(0);
        assert!(!child.is_root() && root.is_root());
        grandchild.update(|| {
            assert!(root.is_updating() && child.is_updating());
            assert!(!root.ready(true), "the root's update is running");
            true
        });
        // One publish of the tree reaches every host once.
        for host in [&root_host, &child_host, &leaf_host] {
            assert_eq!(host.published.get(), 1);
        }
        child.update(|| false);
        for host in [&root_host, &child_host, &leaf_host] {
            assert_eq!(host.published.get(), 1);
            assert_eq!(host.discarded.get(), 1);
        }
        drop(root);
        assert!(grandchild.ready(true), "a child keeps its tree registered");
    }
}
