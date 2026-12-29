//! Module heap for `Vec<T>` (D1).
//!
//! A vector is a heap object owned by one module and named by a one-slot
//! [`ValTag::Vec`](crate::val::ValTag::Vec) handle carrying the object index
//! and a generation, so a handle to a freed object is detected. Each module's
//! objects count against `VmLimits::heap_bytes`: a fixed header per live
//! object plus the capacity of every element buffer it holds. Freed objects
//! keep their buffer for reuse; it is trimmed when the budget runs short.

use alloc::vec::Vec;

use crate::error::TrapCode;
use crate::runtime::ModuleId;
use crate::val::Val;

/// Bytes charged for each live object on top of its element buffer.
pub const HEAP_OBJECT_BYTES: usize = 16;

/// `VecNew` aux bit: elements own strings / vectors and release them when
/// they are dropped.
pub const VEC_OWNS_ELEMENTS: u8 = 1;

const SLOT_BYTES: usize = core::mem::size_of::<Val>();

pub(crate) struct HeapObject {
    owner: ModuleId,
    generation: u16,
    live: bool,
    owns: bool,
    elem_slots: u16,
    len: u32,
    data: Vec<Val>,
}

#[derive(Default)]
pub(crate) struct Heap {
    objects: Vec<HeapObject>,
    free: Vec<u16>,
    /// Objects waiting to be freed; kept to free nested vectors without
    /// recursion or allocation.
    pub(crate) worklist: Vec<u16>,
}

impl Heap {
    /// Number of live heap objects owned by `owner`.
    pub fn live_count(&self, owner: ModuleId) -> usize {
        self.objects
            .iter()
            .filter(|object| object.owner == owner && object.live)
            .count()
    }

    /// Bytes the module's objects hold, freed buffers included.
    pub fn used_bytes(&self, owner: ModuleId) -> usize {
        self.objects
            .iter()
            .filter(|object| object.owner == owner)
            .map(|object| {
                usize::from(object.live) * HEAP_OBJECT_BYTES + object.data.capacity() * SLOT_BYTES
            })
            .sum()
    }

    fn ensure_budget(
        &mut self,
        owner: ModuleId,
        extra: usize,
        budget: u32,
    ) -> Result<(), TrapCode> {
        let budget = budget as usize;
        if self.used_bytes(owner) + extra <= budget {
            return Ok(());
        }
        for object in &mut self.objects {
            if object.owner == owner && !object.live {
                object.data = Vec::new();
            }
        }
        if self.used_bytes(owner) + extra <= budget {
            Ok(())
        } else {
            Err(TrapCode::HeapBudget)
        }
    }

    /// A new empty vector of `elem_slots`-slot elements.
    pub fn alloc(
        &mut self,
        owner: ModuleId,
        elem_slots: u16,
        owns: bool,
        budget: u32,
    ) -> Result<Val, TrapCode> {
        let reuse = self
            .free
            .iter()
            .rposition(|&idx| self.objects[usize::from(idx)].owner == owner);
        let reuse = reuse.or_else(|| self.free.len().checked_sub(1));
        if let Some(pos) = reuse {
            let idx = self.free[pos];
            let object = &mut self.objects[usize::from(idx)];
            if object.owner != owner {
                object.owner = owner;
                object.data = Vec::new();
            }
            self.ensure_budget(owner, HEAP_OBJECT_BYTES, budget)?;
            self.free.swap_remove(pos);
            let object = &mut self.objects[usize::from(idx)];
            object.live = true;
            object.owns = owns;
            object.elem_slots = elem_slots;
            object.len = 0;
            return Ok(Val::vec_handle(idx, object.generation));
        }
        let Ok(idx) = u16::try_from(self.objects.len()) else {
            return Err(TrapCode::HeapBudget);
        };
        if idx == u16::MAX {
            return Err(TrapCode::HeapBudget);
        }
        self.ensure_budget(owner, HEAP_OBJECT_BYTES, budget)?;
        self.objects.push(HeapObject {
            owner,
            generation: 0,
            live: true,
            owns,
            elem_slots,
            len: 0,
            data: Vec::new(),
        });
        Ok(Val::vec_handle(idx, 0))
    }

    fn index_of(&self, owner: ModuleId, handle: Val) -> Result<usize, TrapCode> {
        let Some((idx, generation)) = handle.as_vec_handle() else {
            return Err(TrapCode::BadOperand);
        };
        match self.objects.get(usize::from(idx)) {
            Some(object)
                if object.live && object.generation == generation && object.owner == owner =>
            {
                Ok(usize::from(idx))
            }
            _ => Err(TrapCode::BadReference),
        }
    }

    /// `(len, elem_slots, owns)` of a live vector.
    pub fn shape(&self, owner: ModuleId, handle: Val) -> Result<(u32, u16, bool), TrapCode> {
        let object = &self.objects[self.index_of(owner, handle)?];
        Ok((object.len, object.elem_slots, object.owns))
    }

    /// Element slots the vector's buffer holds without growing.
    pub fn capacity(&self, owner: ModuleId, handle: Val) -> Result<usize, TrapCode> {
        Ok(self.objects[self.index_of(owner, handle)?].data.capacity())
    }

    /// Give an empty vector made without an element width the width of its
    /// first element.
    pub fn bind_elem_slots(
        &mut self,
        owner: ModuleId,
        handle: Val,
        elem_slots: u16,
    ) -> Result<(), TrapCode> {
        let idx = self.index_of(owner, handle)?;
        let object = &mut self.objects[idx];
        if object.len == 0 && object.elem_slots == 0 {
            object.elem_slots = elem_slots;
        }
        Ok(())
    }

    /// Whether `handle` names a live vector of `owner` whose elements it owns.
    pub fn owns_elements(&self, owner: ModuleId, handle: Val) -> bool {
        self.index_of(owner, handle)
            .is_ok_and(|idx| self.objects[idx].owns)
    }

    fn checked(&self, owner: ModuleId, handle: Val, elem_slots: usize) -> Result<usize, TrapCode> {
        let idx = self.index_of(owner, handle)?;
        if usize::from(self.objects[idx].elem_slots) != elem_slots {
            return Err(TrapCode::BadOperand);
        }
        Ok(idx)
    }

    fn reserve_one(&mut self, owner: ModuleId, idx: usize, budget: u32) -> Result<(), TrapCode> {
        let object = &self.objects[idx];
        let elem = usize::from(object.elem_slots);
        let need = (object.len as usize + 1) * elem;
        let cap = object.data.capacity();
        if need <= cap {
            return Ok(());
        }
        if object.len == u32::MAX {
            return Err(TrapCode::HeapBudget);
        }
        let doubled = need.max(cap * 2).max(4 * elem);
        let target = if self
            .ensure_budget(owner, (doubled - cap) * SLOT_BYTES, budget)
            .is_ok()
        {
            doubled
        } else {
            self.ensure_budget(owner, (need - cap) * SLOT_BYTES, budget)?;
            need
        };
        let data = &mut self.objects[idx].data;
        data.reserve_exact(target - data.len());
        Ok(())
    }

    /// Make room for `additional` more elements of `elem_slots` slots each
    /// (the vector's own width once it has one), as `Vec::try_reserve` does:
    /// `false` when the module's heap budget cannot hold them, which leaves
    /// the vector as it was.
    pub fn try_reserve(
        &mut self,
        owner: ModuleId,
        handle: Val,
        additional: u32,
        elem_slots: u16,
        budget: u32,
    ) -> Result<bool, TrapCode> {
        let idx = self.index_of(owner, handle)?;
        self.bind_elem_slots(owner, handle, elem_slots)?;
        let object = &self.objects[idx];
        let elem = usize::from(object.elem_slots);
        let Some(need) = (object.len as usize)
            .checked_add(additional as usize)
            .and_then(|count| count.checked_mul(elem))
        else {
            return Ok(false);
        };
        let cap = object.data.capacity();
        if need <= cap {
            return Ok(true);
        }
        let Some(extra) = (need - cap).checked_mul(SLOT_BYTES) else {
            return Ok(false);
        };
        if self.ensure_budget(owner, extra, budget).is_err() {
            return Ok(false);
        }
        let data = &mut self.objects[idx].data;
        data.reserve_exact(need - data.len());
        Ok(true)
    }

    pub fn push(
        &mut self,
        owner: ModuleId,
        handle: Val,
        elem: &[Val],
        budget: u32,
    ) -> Result<(), TrapCode> {
        let idx = self.checked(owner, handle, elem.len())?;
        self.reserve_one(owner, idx, budget)?;
        let object = &mut self.objects[idx];
        object.data.extend_from_slice(elem);
        object.len += 1;
        Ok(())
    }

    /// Write `Option<element>` into `out` (tag slot, then the element).
    pub fn pop(&mut self, owner: ModuleId, handle: Val, out: &mut [Val]) -> Result<(), TrapCode> {
        let elem = out.len().saturating_sub(1);
        let idx = self.checked(owner, handle, elem)?;
        let object = &mut self.objects[idx];
        if object.len == 0 {
            out.fill(Val::UNIT);
            out[0] = Val::u32(0);
            return Ok(());
        }
        object.len -= 1;
        let start = object.data.len() - elem;
        out[0] = Val::u32(1);
        out[1..].copy_from_slice(&object.data[start..]);
        object.data.truncate(start);
        Ok(())
    }

    pub fn insert(
        &mut self,
        owner: ModuleId,
        handle: Val,
        index: u32,
        elem: &[Val],
        budget: u32,
    ) -> Result<(), TrapCode> {
        let idx = self.checked(owner, handle, elem.len())?;
        let len = self.objects[idx].len;
        if index > len {
            return Err(TrapCode::OutOfBounds { index, len });
        }
        self.reserve_one(owner, idx, budget)?;
        let object = &mut self.objects[idx];
        let at = index as usize * elem.len();
        object.data.splice(at..at, elem.iter().copied());
        object.len += 1;
        Ok(())
    }

    pub fn remove(
        &mut self,
        owner: ModuleId,
        handle: Val,
        index: u32,
        out: &mut [Val],
    ) -> Result<(), TrapCode> {
        let idx = self.checked(owner, handle, out.len())?;
        let object = &mut self.objects[idx];
        if index >= object.len {
            return Err(TrapCode::OutOfBounds {
                index,
                len: object.len,
            });
        }
        let at = index as usize * out.len();
        out.copy_from_slice(&object.data[at..at + out.len()]);
        object.data.drain(at..at + out.len());
        object.len -= 1;
        Ok(())
    }

    /// Remove elements `lo..hi` without releasing them; the caller has
    /// released or moved them out.
    pub fn remove_range(
        &mut self,
        owner: ModuleId,
        handle: Val,
        lo: u32,
        hi: u32,
    ) -> Result<(), TrapCode> {
        let idx = self.index_of(owner, handle)?;
        let object = &mut self.objects[idx];
        if lo > hi || hi > object.len {
            return Err(TrapCode::OutOfBounds {
                index: hi,
                len: object.len,
            });
        }
        let elem = usize::from(object.elem_slots);
        object.data.drain(lo as usize * elem..hi as usize * elem);
        object.len -= hi - lo;
        Ok(())
    }

    /// Reference to element `index`, bounds-checked.
    pub fn element_ref(&self, owner: ModuleId, handle: Val, index: u32) -> Result<Val, TrapCode> {
        let idx = self.index_of(owner, handle)?;
        let object = &self.objects[idx];
        if index >= object.len {
            return Err(TrapCode::OutOfBounds {
                index,
                len: object.len,
            });
        }
        let offset = index
            .checked_mul(u32::from(object.elem_slots))
            .ok_or(TrapCode::BadReference)?;
        Ok(Val::reference(
            crate::val::RefRegion::Heap,
            idx as u16,
            offset,
        ))
    }

    /// Slot `at` of object `key`, for `Ref(Heap)` reads.
    pub fn read(&self, owner: ModuleId, key: u16, at: u32) -> Option<Val> {
        let object = self.objects.get(usize::from(key))?;
        if !object.live || object.owner != owner {
            return None;
        }
        object.data.get(usize::try_from(at).ok()?).copied()
    }

    /// Slot `at` of object `key`, for `Ref(Heap)` writes. Returns the old
    /// value, or `None` when out of range.
    pub fn write(&mut self, owner: ModuleId, key: u16, at: u32, value: Val) -> Option<Val> {
        let object = self.objects.get_mut(usize::from(key))?;
        if !object.live || object.owner != owner {
            return None;
        }
        let slot = object.data.get_mut(usize::try_from(at).ok()?)?;
        Some(core::mem::replace(slot, value))
    }

    /// Mark a live object freed; its elements stay in place until
    /// [`Self::take_freed`] hands them out for release.
    pub fn free(&mut self, owner: ModuleId, handle: Val) -> Option<u16> {
        let idx = self.index_of(owner, handle).ok()?;
        let object = &mut self.objects[idx];
        object.live = false;
        object.generation = object.generation.wrapping_add(1);
        object.len = 0;
        self.free.push(idx as u16);
        Some(idx as u16)
    }

    /// The elements of a freed object; give the buffer back with
    /// [`Self::restore`].
    pub fn take_freed(&mut self, idx: u16) -> (bool, Vec<Val>) {
        let object = &mut self.objects[usize::from(idx)];
        (object.owns, core::mem::take(&mut object.data))
    }

    /// Take a live vector's elements out to clear it; see [`Self::restore`].
    pub fn take_for_clear(
        &mut self,
        owner: ModuleId,
        handle: Val,
    ) -> Result<(u16, bool, Vec<Val>), TrapCode> {
        let idx = self.index_of(owner, handle)?;
        let object = &mut self.objects[idx];
        object.len = 0;
        Ok((idx as u16, object.owns, core::mem::take(&mut object.data)))
    }

    /// Give an emptied buffer back to its object.
    pub fn restore(&mut self, idx: u16, mut data: Vec<Val>) {
        data.clear();
        if let Some(object) = self.objects.get_mut(usize::from(idx)) {
            object.data = data;
        }
    }

    /// Whether object `key` owns its elements (for `Ref(Heap)` writes).
    pub fn owns_key(&self, key: u16) -> bool {
        self.objects
            .get(usize::from(key))
            .is_some_and(|object| object.live && object.owns)
    }

    /// Owner and current handle of a live object.
    pub fn live_handle(&self, idx: u16) -> Option<(ModuleId, Val)> {
        let object = self.objects.get(usize::from(idx))?;
        object
            .live
            .then(|| (object.owner, Val::vec_handle(idx, object.generation)))
    }

    /// Objects allocated, live or free.
    pub fn object_count(&self) -> usize {
        self.objects.len()
    }

    /// Index and elements of a live vector of `owner`.
    pub fn live_elements(&self, owner: ModuleId, handle: Val) -> Option<(usize, &[Val])> {
        let idx = self.index_of(owner, handle).ok()?;
        Some((idx, &self.objects[idx].data))
    }

    /// Whether any live owning vector of `owner` currently holds a value whose
    /// scope entry equals `entry`.
    pub fn contains_scope_entry(&self, owner: ModuleId, entry: u32) -> bool {
        self.objects.iter().any(|obj| {
            obj.live
                && obj.owner == owner
                && obj.owns
                && obj
                    .data
                    .iter()
                    .any(|&v| crate::runtime::VmRuntime::scope_entry(v) == Some(entry))
        })
    }

    /// Free object `idx` directly if `owner` still holds it live (used for reload snapshot cleanup).
    pub fn free_by_idx(&mut self, owner: ModuleId, idx: usize) {
        if let Some(object) = self.objects.get_mut(idx)
            && object.owner == owner
            && object.live
        {
            object.live = false;
            object.generation = object.generation.wrapping_add(1);
            object.len = 0;
            object.data = Vec::new();
            self.free.push(idx as u16);
        }
    }

    /// Free the live objects of `owner` that `keep` does not mark; their
    /// buffers are dropped too.
    pub fn retain_module(&mut self, owner: ModuleId, keep: impl Fn(usize) -> bool) {
        for (idx, object) in self.objects.iter_mut().enumerate() {
            if object.owner == owner && object.live && !keep(idx) {
                object.live = false;
                object.generation = object.generation.wrapping_add(1);
                object.len = 0;
                object.data = Vec::new();
                self.free.push(idx as u16);
            }
        }
    }

    /// Free every object of an unloaded module.
    pub fn release_module(&mut self, owner: ModuleId) {
        for (idx, object) in self.objects.iter_mut().enumerate() {
            if object.owner != owner {
                continue;
            }
            if object.live {
                object.live = false;
                object.generation = object.generation.wrapping_add(1);
                object.len = 0;
                self.free.push(idx as u16);
            }
            object.data = Vec::new();
        }
    }

    /// Elements of a live vector, for host inspection.
    pub fn elements(&self, owner: ModuleId, handle: Val) -> Option<&[Val]> {
        let idx = self.index_of(owner, handle).ok()?;
        Some(&self.objects[idx].data)
    }
}
