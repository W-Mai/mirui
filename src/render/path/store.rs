use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::OnceCell;

use super::{Path, PathCmd};
use crate::core::reactive::{Signal, SignalSubscription};
use crate::ecs::Entity;
use crate::ecs::world::WorldId;

const NO_SLOT: u32 = u32::MAX;

#[mirui::native(opaque)]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PathId {
    slot: u32,
    generation: u32,
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct PathRevision(u32);

#[mirui::native]
impl PathRevision {
    pub const fn get(self) -> u32 {
        self.0
    }

    fn advance(&mut self) {
        self.0 = self.0.wrapping_add(1);
    }
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PathStoreError {
    Allocation,
    CapacityOverflow,
    Full { capacity: usize },
    InUse { paths: usize },
    Missing(PathId),
    Immutable(PathId),
}

enum PathSlot {
    Vacant {
        generation: u32,
        next: u32,
    },
    Static {
        generation: u32,
        path: Path,
        shared: OnceCell<Rc<Path>>,
    },
    Mutable {
        generation: u32,
        revision: PathRevision,
        changed: OnceCell<Signal<PathRevision>>,
        path: Path,
        shared: OnceCell<Rc<Path>>,
    },
}

impl PathSlot {
    fn generation(&self) -> u32 {
        match self {
            Self::Vacant { generation, .. }
            | Self::Static { generation, .. }
            | Self::Mutable { generation, .. } => *generation,
        }
    }

    fn path(&self) -> Option<&Path> {
        match self {
            Self::Static { path, .. } | Self::Mutable { path, .. } => Some(path),
            Self::Vacant { .. } => None,
        }
    }

    fn path_rc(&self) -> Option<Rc<Path>> {
        match self {
            Self::Static { path, shared, .. } | Self::Mutable { path, shared, .. } => {
                Some(Rc::clone(shared.get_or_init(|| Rc::new(path.clone()))))
            }
            Self::Vacant { .. } => None,
        }
    }
}

#[mirui::native(opaque(owned), resource(borrowed))]
pub struct PathStore {
    slots: Vec<PathSlot>,
    free: u32,
    capacity: usize,
    len: usize,
}

pub(crate) struct PathSubscription {
    _inner: SignalSubscription<PathRevision>,
}

#[mirui::native(read_world)]
impl PathStore {
    pub const EMBEDDED_CAPACITY: usize = 32;
    pub const HOST_CAPACITY: usize = 4_096;

    pub fn new(capacity: usize) -> Result<Self, PathStoreError> {
        if capacity >= NO_SLOT as usize {
            return Err(PathStoreError::CapacityOverflow);
        }
        Ok(Self {
            slots: Vec::new(),
            free: NO_SLOT,
            capacity,
            len: 0,
        })
    }

    pub fn try_with_capacity(capacity: usize) -> Result<Self, PathStoreError> {
        let mut store = Self::new(capacity)?;
        store
            .slots
            .try_reserve_exact(capacity)
            .map_err(|_| PathStoreError::Allocation)?;
        Ok(store)
    }

    pub(crate) fn set_capacity_if_empty(&mut self, capacity: usize) -> Result<(), PathStoreError> {
        if !self.is_empty() {
            return Err(PathStoreError::InUse { paths: self.len });
        }
        if capacity >= NO_SLOT as usize {
            return Err(PathStoreError::CapacityOverflow);
        }
        self.capacity = capacity;
        Ok(())
    }

    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn insert_static(
        &mut self,
        commands: &'static [PathCmd],
    ) -> Result<PathId, PathStoreError> {
        self.insert_slot(|generation| PathSlot::Static {
            generation,
            path: Path::from_static(commands),
            shared: OnceCell::new(),
        })
    }

    pub fn insert(&mut self, path: Path) -> Result<PathId, PathStoreError> {
        self.insert_slot(|generation| PathSlot::Mutable {
            generation,
            revision: PathRevision::default(),
            changed: OnceCell::new(),
            path,
            shared: OnceCell::new(),
        })
    }

    #[native(skip)]
    pub fn get(&self, id: PathId) -> Result<&Path, PathStoreError> {
        self.resolve(id)?.path().ok_or(PathStoreError::Missing(id))
    }

    fn get_rc(&self, id: PathId) -> Result<Rc<Path>, PathStoreError> {
        self.resolve(id)?
            .path_rc()
            .ok_or(PathStoreError::Missing(id))
    }

    #[native(skip)]
    pub fn with<R>(
        &self,
        id: PathId,
        inspect: impl FnOnce(&Path) -> R,
    ) -> Result<R, PathStoreError> {
        self.get(id).map(inspect)
    }

    pub fn revision(&self, id: PathId) -> Result<Option<PathRevision>, PathStoreError> {
        match self.resolve(id)? {
            PathSlot::Static { .. } => Ok(None),
            PathSlot::Mutable { revision, .. } => Ok(Some(*revision)),
            PathSlot::Vacant { .. } => Err(PathStoreError::Missing(id)),
        }
    }

    #[native(skip)]
    pub fn edit<R>(
        &mut self,
        id: PathId,
        edit: impl FnOnce(&mut Path) -> R,
    ) -> Result<R, PathStoreError> {
        let (output, revision, changed) = match self.resolve_mut(id)? {
            PathSlot::Mutable {
                revision,
                changed,
                path,
                shared,
                ..
            } => {
                let _ = shared.take();
                let output = edit(path);
                revision.advance();
                (output, *revision, changed.get().cloned())
            }
            PathSlot::Static { .. } => return Err(PathStoreError::Immutable(id)),
            PathSlot::Vacant { .. } => return Err(PathStoreError::Missing(id)),
        };
        if let Some(changed) = changed {
            changed.set(revision);
        }
        Ok(output)
    }

    pub(crate) fn subscribe(
        &self,
        id: PathId,
        world: WorldId,
        entity: Entity,
        visual_only: bool,
    ) -> Result<Option<PathSubscription>, PathStoreError> {
        match self.resolve(id)? {
            PathSlot::Static { .. } => Ok(None),
            PathSlot::Mutable {
                revision, changed, ..
            } => {
                let signal = changed.get_or_init(|| Signal::new(*revision));
                Ok(Some(PathSubscription {
                    _inner: if visual_only {
                        signal.subscribe_visual_widget(world, entity)
                    } else {
                        signal.subscribe_widget(world, entity)
                    },
                }))
            }
            PathSlot::Vacant { .. } => Err(PathStoreError::Missing(id)),
        }
    }

    pub(crate) fn subscribe_scoped(
        &self,
        id: PathId,
        entity: Entity,
        visual_only: bool,
    ) -> Option<PathSubscription> {
        let owner = crate::core::reactive::current_world_id()?;
        self.subscribe(id, owner, entity, visual_only)
            .ok()
            .flatten()
    }

    #[native(no_panic = "resolve verifies id.slot is in bounds and occupied before indexing")]
    pub fn remove(&mut self, id: PathId) -> Result<Path, PathStoreError> {
        self.resolve(id)?;
        let generation = id.generation.wrapping_add(1);
        let vacant = PathSlot::Vacant {
            generation,
            next: self.free,
        };
        let slot = core::mem::replace(&mut self.slots[id.slot as usize], vacant);
        self.free = id.slot;
        self.len -= 1;
        match slot {
            PathSlot::Static { path, .. } => Ok(path),
            PathSlot::Mutable {
                path,
                mut revision,
                changed,
                ..
            } => {
                revision.advance();
                if let Some(changed) = changed.into_inner() {
                    changed.set(revision);
                }
                Ok(path)
            }
            PathSlot::Vacant { .. } => Err(PathStoreError::Missing(id)),
        }
    }

    fn insert_slot(
        &mut self,
        make: impl FnOnce(u32) -> PathSlot,
    ) -> Result<PathId, PathStoreError> {
        if self.len >= self.capacity {
            return Err(PathStoreError::Full {
                capacity: self.capacity,
            });
        }
        if self.free != NO_SLOT {
            let slot = self.free as usize;
            let (generation, next) = match self.slots[slot] {
                PathSlot::Vacant { generation, next } => (generation, next),
                _ => unreachable!("free path slot must be vacant"),
            };
            self.slots[slot] = make(generation);
            self.free = next;
            self.len += 1;
            return Ok(PathId {
                slot: slot as u32,
                generation,
            });
        }
        if self.slots.len() == self.slots.capacity() {
            self.slots
                .try_reserve_exact(1)
                .map_err(|_| PathStoreError::Allocation)?;
        }
        let slot = self.slots.len() as u32;
        self.slots.push(make(0));
        self.len += 1;
        Ok(PathId {
            slot,
            generation: 0,
        })
    }

    fn resolve(&self, id: PathId) -> Result<&PathSlot, PathStoreError> {
        let slot = self
            .slots
            .get(id.slot as usize)
            .ok_or(PathStoreError::Missing(id))?;
        if slot.generation() != id.generation || matches!(slot, PathSlot::Vacant { .. }) {
            return Err(PathStoreError::Missing(id));
        }
        Ok(slot)
    }

    fn resolve_mut(&mut self, id: PathId) -> Result<&mut PathSlot, PathStoreError> {
        let slot = self
            .slots
            .get_mut(id.slot as usize)
            .ok_or(PathStoreError::Missing(id))?;
        if slot.generation() != id.generation || matches!(slot, PathSlot::Vacant { .. }) {
            return Err(PathStoreError::Missing(id));
        }
        Ok(slot)
    }
}

#[mirui::native]
impl Default for PathStore {
    #[native(no_panic = "default path capacity is representable")]
    fn default() -> Self {
        let capacity = if cfg!(feature = "std") {
            Self::HOST_CAPACITY
        } else {
            Self::EMBEDDED_CAPACITY
        };
        Self::new(capacity).expect("default path capacity is representable")
    }
}

/// Native description for [`PathStore::get`], returning `Result<&Path, PathStoreError>`
/// via [`NativeAbi::put_ref`] while borrowing the World's [`PathStore`] in place.
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __native_impl_PathStore_get(());

impl __native_impl_PathStore_get {
    fn get<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        use crate::api::{ApiType, ApiValue};

        const ERR_SLOTS: usize = <PathStoreError as ApiType>::SLOTS;
        const RET_SLOTS: usize = 1 + if ERR_SLOTS > 1 { ERR_SLOTS } else { 1 };
        crate::api::__check_slots::<A>(1 + <PathId as ApiType>::SLOTS, args.len())?;
        crate::api::__check_slots::<A>(RET_SLOTS, out.len())?;
        let id = <PathId as ApiValue>::read::<A>(cx, &args[1..1 + <PathId as ApiType>::SLOTS], 1)?;
        let res = crate::api::__private::with_borrowed_resource::<A, PathStore, _>(
            cx,
            args[0],
            |store| store.get_rc(id),
        )?;
        out[1..].fill(A::Slot::default());
        match res {
            Ok(path) => {
                out[0] = A::put_u32(0);
                out[1] = A::put_shared_ref::<Path>(cx, path)?;
                Ok(())
            }
            Err(err) => {
                out[0] = A::put_u32(1);
                err.write::<A>(cx, &mut out[1..1 + ERR_SLOTS])
            }
        }
    }
}

impl crate::api::NativeFragment for __native_impl_PathStore_get {
    type Desc = crate::api::ImplDesc;
    const DESC: crate::api::ImplDesc = crate::api::ImplDesc {
        self_ty: <PathStore as crate::api::ApiType>::TY,
        trait_name: None,
        consts: &[],
        fns: &[crate::api::FnDesc {
            name: "get",
            receiver: crate::api::Receiver::Ref,
            params: &[crate::api::ParamDesc {
                name: "id",
                ty: <PathId as crate::api::ApiType>::TY,
            }],
            ret: crate::api::TyRef::Result(
                &crate::api::TyRef::Ref(&<Path as crate::api::ApiType>::TY),
                &<PathStoreError as crate::api::ApiType>::TY,
            ),
            caps: crate::api::Caps::READ_WORLD,
            is_const: false,
            erased: &[],
        }],
    };
}

impl<A: crate::api::NativeAbi> crate::api::__private::NativeThunks<A>
    for __native_impl_PathStore_get
{
    const THUNKS: &'static [crate::api::Thunk<A>] = &[Self::get::<A> as crate::api::Thunk<A>];
}

#[cfg(test)]
#[path = "../../../tests/unit/render/path/store.rs"]
mod tests;
