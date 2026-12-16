//! Opaque native objects (`Signal<T>`, `Theme`, …) referenced from VM slots.
//!
//! A handle is `Val::Handle(Opaque)` with the entry index in `data` and a
//! generation in `flags`, so a handle to a freed entry is rejected. Entries
//! belong to the module whose native call created them and are freed like
//! strings: when the scoped frame that received them returns without moving
//! them out, by `Drop`, with an owning vector, when a reload finds them
//! unreachable, or when the module unloads. An entry a native call creates
//! but does not return is freed when the call ends.

use alloc::rc::Rc;
use alloc::vec::Vec;
use core::any::Any;

use crate::native::{NativeHandles, Trap};
use crate::runtime::ModuleId;
use crate::val::{HandleKind, Val, ValTag};

/// Marks a handle index in the runtime's scope list.
pub const HANDLE_SCOPE_BIT: u32 = 1 << 30;

/// Most live handles a runtime holds at once.
pub const MAX_LIVE_HANDLES: usize = 4096;

struct Entry {
    owner: ModuleId,
    generation: u16,
    value: Option<Rc<dyn Any>>,
    /// The value was moved out by a by-value native argument; the entry
    /// stays allocated until it is released.
    moved: bool,
}

impl Entry {
    fn held(&self) -> bool {
        self.value.is_some() || self.moved
    }
}

#[derive(Default)]
pub(crate) struct VmHandles {
    entries: Vec<Entry>,
    free: Vec<u32>,
    live: usize,
    /// Module of the native call in progress.
    module: Option<ModuleId>,
    /// Entries the native calls in progress created, innermost call last.
    created: Vec<u32>,
}

/// `(index, generation)` of an opaque handle value.
pub(crate) fn decode(value: Val) -> Option<(u32, u16)> {
    (value.tag == ValTag::Handle as u8 && value.aux == HandleKind::Opaque as u8)
        .then_some((value.data, value.flags))
}

fn encode(index: u32, generation: u16) -> Val {
    let mut value = Val::handle(HandleKind::Opaque, index);
    value.flags = generation;
    value
}

/// A native call in progress, from [`VmHandles::begin_call`].
#[derive(Clone, Copy)]
pub(crate) struct HandleCall {
    /// Module of the call this one is nested in (a native call made by a
    /// bytecode closure that another native call is running).
    outer: Option<ModuleId>,
    /// First entry of `created` that belongs to this call.
    mark: usize,
}

impl VmHandles {
    pub fn begin_call(&mut self, module: ModuleId) -> HandleCall {
        HandleCall {
            outer: self.module.replace(module),
            mark: self.created.len(),
        }
    }

    /// Free what the call created and did not return (all of it on failure).
    pub fn end_call(&mut self, call: HandleCall, out: &[Val], ok: bool) {
        let Some(owner) = self.module else {
            return;
        };
        let mut index = call.mark;
        while index < self.created.len() {
            let id = self.created[index];
            let returned = ok
                && out
                    .iter()
                    .any(|&value| decode(value).is_some_and(|(i, _)| i == id));
            if returned {
                index += 1;
            } else {
                self.free_index(owner, id);
                self.created.swap_remove(index);
            }
        }
    }

    /// Keep the handle `value`, created by a native call in progress, past
    /// the end of that call: it was stored where the module owns it.
    pub fn keep_created(&mut self, value: Val) {
        if let Some((id, generation)) = decode(value)
            && self.is_live(id, generation)
            && let Some(at) = self.created.iter().rposition(|&c| c == id)
        {
            self.created.swap_remove(at);
        }
    }

    /// Whether `value` is a handle `call` created and returned.
    pub fn created_in_call(&self, call: HandleCall, value: Val) -> bool {
        decode(value).is_some_and(|(id, generation)| {
            self.created[call.mark..].contains(&id) && self.is_live(id, generation)
        })
    }

    /// Close `call`, resuming the call it was nested in.
    pub fn finish_call(&mut self, call: HandleCall) {
        self.created.truncate(call.mark);
        self.module = call.outer;
    }

    fn is_live(&self, id: u32, generation: u16) -> bool {
        self.entries
            .get(id as usize)
            .is_some_and(|entry| entry.held() && entry.generation == generation)
    }

    fn free_index_taking(&mut self, owner: ModuleId, id: u32) -> Option<Option<Rc<dyn Any>>> {
        match self.entries.get_mut(id as usize) {
            Some(entry) if entry.held() && entry.owner == owner => {
                let value = entry.value.take();
                entry.moved = false;
                entry.generation = entry.generation.wrapping_add(1);
                self.free.push(id);
                self.live -= 1;
                Some(value)
            }
            _ => None,
        }
    }

    fn free_index(&mut self, owner: ModuleId, id: u32) -> bool {
        self.free_index_taking(owner, id).is_some()
    }

    /// Free the entry `value` names, if `owner` holds it.
    #[cfg(test)]
    pub fn free(&mut self, owner: ModuleId, value: Val) -> bool {
        match decode(value) {
            Some((id, generation)) if self.is_live(id, generation) => self.free_index(owner, id),
            _ => false,
        }
    }

    /// Free the entry `value` names, if `owner` holds it, returning the held object.
    pub fn free_taking(&mut self, owner: ModuleId, value: Val) -> Option<Rc<dyn Any>> {
        match decode(value) {
            Some((id, generation)) if self.is_live(id, generation) => {
                self.free_index_taking(owner, id).flatten()
            }
            _ => None,
        }
    }

    /// Free entry `id` directly if `owner` still holds it (used for reload snapshot cleanup).
    pub fn free_by_id(&mut self, owner: ModuleId, id: u32) -> bool {
        self.free_index(owner, id)
    }

    /// Owner and current handle of a live entry.
    pub fn live_handle(&self, id: u32) -> Option<(ModuleId, Val)> {
        let entry = self.entries.get(id as usize)?;
        entry
            .held()
            .then(|| (entry.owner, encode(id, entry.generation)))
    }

    /// The value of the entry `value` names, if `owner` holds it.
    pub fn value_of(&self, owner: ModuleId, value: Val) -> Option<Rc<dyn Any>> {
        self.value_ref(owner, value).cloned()
    }

    pub fn value_ref(&self, owner: ModuleId, value: Val) -> Option<&Rc<dyn Any>> {
        let (id, generation) = decode(value)?;
        let entry = self.entries.get(id as usize)?;
        (entry.owner == owner && entry.generation == generation)
            .then_some(entry.value.as_ref())
            .flatten()
    }

    /// Move the value out of the entry `value` names, if `owner` holds it
    /// and nothing else shares it: a native object an op consumes. The entry
    /// stays allocated, empty, until it is released, as after a by-value
    /// native argument.
    pub fn take_owned(&mut self, owner: ModuleId, value: Val) -> Option<Rc<dyn Any>> {
        let (id, generation) = decode(value)?;
        let entry = self.entries.get_mut(id as usize)?;
        if entry.owner != owner || entry.generation != generation {
            return None;
        }
        if entry
            .value
            .as_ref()
            .is_none_or(|v| Rc::strong_count(v) != 1)
        {
            return None;
        }
        entry.moved = true;
        entry.value.take()
    }

    pub fn live_count(&self) -> usize {
        self.live
    }

    /// Entries allocated, live or free.
    pub fn slot_count(&self) -> usize {
        self.entries.len()
    }

    /// Free the entries of `owner` that `keep` does not mark.
    pub fn retain_module(&mut self, owner: ModuleId, keep: impl Fn(u32) -> bool) {
        for id in 0..self.entries.len() as u32 {
            if self.entries[id as usize].owner == owner && !keep(id) {
                self.free_index(owner, id);
            }
        }
    }

    /// Free every entry of an unloaded module.
    pub fn release_module(&mut self, owner: ModuleId) {
        self.retain_module(owner, |_| false);
    }
}

impl VmHandles {
    /// The entry `slot` names, held by the module of the call in progress.
    fn entry_mut(&mut self, slot: Val) -> Result<&mut Entry, Trap> {
        let (id, generation) = decode(slot).ok_or(Trap::InvalidHandle)?;
        let module = self.module;
        let entry = self
            .entries
            .get_mut(id as usize)
            .ok_or(Trap::InvalidHandle)?;
        if entry.generation != generation || Some(entry.owner) != module {
            return Err(Trap::InvalidHandle);
        }
        Ok(entry)
    }
}

impl NativeHandles for VmHandles {
    fn get(&self, slot: Val) -> Result<&dyn Any, Trap> {
        let (id, generation) = decode(slot).ok_or(Trap::InvalidHandle)?;
        let entry = self.entries.get(id as usize).ok_or(Trap::InvalidHandle)?;
        if entry.generation != generation || Some(entry.owner) != self.module {
            return Err(Trap::InvalidHandle);
        }
        entry.value.as_deref().ok_or(Trap::InvalidHandle)
    }

    fn get_mut(&mut self, slot: Val) -> Result<&mut dyn Any, Trap> {
        self.entry_mut(slot)?
            .value
            .as_mut()
            .and_then(Rc::get_mut)
            .ok_or(Trap::InvalidHandle)
    }

    fn put(&mut self, value: Rc<dyn Any>) -> Result<Val, Trap> {
        let owner = self.module.ok_or(Trap::InvalidHandle)?;
        let handle = self.lend(owner, value)?;
        if let Some((id, _)) = decode(handle) {
            self.created.push(id);
        }
        Ok(handle)
    }

    fn share(&self, slot: Val) -> Result<Rc<dyn Any>, Trap> {
        let (id, generation) = decode(slot).ok_or(Trap::InvalidHandle)?;
        let entry = self.entries.get(id as usize).ok_or(Trap::InvalidHandle)?;
        if entry.generation != generation || Some(entry.owner) != self.module {
            return Err(Trap::InvalidHandle);
        }
        entry.value.clone().ok_or(Trap::InvalidHandle)
    }

    fn take(&mut self, slot: Val) -> Result<Rc<dyn Any>, Trap> {
        let entry = self.entry_mut(slot)?;
        match &entry.value {
            Some(value) if Rc::strong_count(value) == 1 => {}
            _ => return Err(Trap::InvalidHandle),
        }
        let value = entry.value.take().ok_or(Trap::InvalidHandle)?;
        entry.moved = true;
        Ok(value)
    }
}

impl VmHandles {
    /// A new handle of `owner` to `value`, which no native call in progress
    /// counts as its own: an object an event binding keeps, lent to its
    /// handler for one run.
    pub fn lend(&mut self, owner: ModuleId, value: Rc<dyn Any>) -> Result<Val, Trap> {
        if self.live >= MAX_LIVE_HANDLES {
            return Err(Trap::OutOfBounds);
        }
        let id = if let Some(id) = self.free.pop() {
            let entry = &mut self.entries[id as usize];
            entry.owner = owner;
            entry.value = Some(value);
            entry.moved = false;
            id
        } else {
            let id = u32::try_from(self.entries.len()).map_err(|_| Trap::OutOfBounds)?;
            self.entries.push(Entry {
                owner,
                generation: 0,
                value: Some(value),
                moved: false,
            });
            id
        };
        self.live += 1;
        Ok(encode(id, self.entries[id as usize].generation))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A taken value leaves its entry allocated: still counted live and
    /// freed by the usual release, but unreadable. A shared value is
    /// neither taken nor changed until the call sharing it lets go.
    #[test]
    fn taken_entries_stay_allocated_until_released() {
        let module = ModuleId(1);
        let mut handles = VmHandles::default();
        let call = handles.begin_call(module);
        let slot = handles.put(Rc::new(7u32)).unwrap();
        handles.end_call(call, &[slot], true);
        handles.finish_call(call);

        let call = handles.begin_call(module);
        let shared = handles.share(slot).unwrap();
        assert_eq!(handles.take(slot).err(), Some(Trap::InvalidHandle));
        assert_eq!(handles.get_mut(slot).err(), Some(Trap::InvalidHandle));
        assert_eq!(handles.get(slot).unwrap().downcast_ref(), Some(&7u32));
        drop(shared);
        assert!(handles.get_mut(slot).is_ok());

        let value = handles.take(slot).unwrap();
        assert_eq!(value.downcast_ref(), Some(&7u32));
        assert_eq!(handles.get(slot).err(), Some(Trap::InvalidHandle));
        assert_eq!(handles.take(slot).err(), Some(Trap::InvalidHandle));
        assert_eq!(handles.live_count(), 1);
        assert!(handles.live_handle(0).is_some());
        assert!(handles.free(module, slot));
        assert_eq!(handles.live_count(), 0);
        handles.finish_call(call);
    }
}
