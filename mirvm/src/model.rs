//! `ModelSlotId` indirection and zero-allocation bitmask-dirty `DynamicModelSlot`.

use alloc::string::String;
use alloc::vec::Vec;

use mirui::core::reactive::Signal;

use crate::error::VmError;
use crate::runtime::ModuleId;
use crate::val::{HandleKind, Val, ValTag};

/// Stable handle identifying a live VM model slot across hot-reloads.
///
/// Host code, Bevy systems, and sibling modules retain `ModelSlotId` rather than
/// direct references into a module generation so hot-reload can migrate fields
/// in place without disconnecting callers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModelSlotId(pub u32);

impl crate::val::IntoVal for ModelSlotId {
    fn into_val(self) -> Val {
        Val::handle(crate::val::HandleKind::ModelSlot, self.0)
    }
}

pub struct DynamicField {
    pub name: String,
    pub value: Val,
    pub signal: Signal<u32>,
    pub observed: bool,
}

pub struct DynamicModelSlot {
    pub owner_module: Option<ModuleId>,
    pub name: String,
    pub fields: Vec<DynamicField>,
    dirty_low: u64,
    dirty_overflow: Vec<u64>,
}

impl DynamicModelSlot {
    pub fn new(
        owner_module: ModuleId,
        name: impl Into<String>,
        initial_fields: &[(&str, Val, bool)],
    ) -> Self {
        let mut fields = Vec::with_capacity(initial_fields.len());
        for &(fname, value, observed) in initial_fields {
            fields.push(DynamicField {
                name: String::from(fname),
                value,
                signal: Signal::new(0),
                observed,
            });
        }
        let overflow_words = fields.len().saturating_sub(64).div_ceil(64);
        Self {
            owner_module: Some(owner_module),
            name: name.into(),
            fields,
            dirty_low: 0,
            dirty_overflow: alloc::vec![0u64; overflow_words],
        }
    }

    pub fn field_index(&self, name: &str) -> Option<u16> {
        self.fields
            .iter()
            .position(|field| field.name == name)
            .map(|idx| idx as u16)
    }

    /// Observed field read — subscribes the active reactive effect to this field's `Signal`.
    pub fn load_observed(&self, index: u16) -> Result<Val, VmError> {
        let field = self
            .fields
            .get(usize::from(index))
            .ok_or(VmError::InvalidField { index })?;
        if field.observed {
            let _ = field.signal.get();
        }
        Ok(field.value)
    }

    /// Untracked field read (0 allocations, no reactive dependency recorded).
    pub fn load_untracked(&self, index: u16) -> Result<Val, VmError> {
        self.fields
            .get(usize::from(index))
            .map(|field| field.value)
            .ok_or(VmError::InvalidField { index })
    }

    /// Write field in place and set its dirty bit iff the 8-byte `Val` actually changed.
    pub fn store(&mut self, index: u16, value: Val) -> Result<bool, VmError> {
        let idx = usize::from(index);
        let field = self
            .fields
            .get_mut(idx)
            .ok_or(VmError::InvalidField { index })?;
        if field.value == value {
            return Ok(false);
        }
        field.value = value;
        self.mark_dirty(index)?;
        Ok(true)
    }

    /// Force-mark `index` dirty (used when an in-place pooled handle like `StringSlot` mutates
    /// its backing buffer while keeping the same 8-byte handle `Val`).
    pub fn mark_dirty(&mut self, index: u16) -> Result<(), VmError> {
        let idx = usize::from(index);
        if idx >= self.fields.len() {
            return Err(VmError::InvalidField { index });
        }
        if idx < 64 {
            self.dirty_low |= 1u64 << idx;
        } else {
            let word = (idx - 64) / 64;
            let bit = (idx - 64) % 64;
            if let Some(slot) = self.dirty_overflow.get_mut(word) {
                *slot |= 1u64 << bit;
            }
        }
        Ok(())
    }

    /// Flush dirty bits to field `Signal`s with zero heap allocations.
    pub fn commit(&mut self) -> u32 {
        let mut notified = 0u32;
        let mut mask = self.dirty_low;
        self.dirty_low = 0;
        while mask != 0 {
            let bit = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            if let Some(field) = self.fields.get(bit)
                && field.observed
            {
                field.signal.update(|rev| *rev = rev.wrapping_add(1));
                notified += 1;
            }
        }
        for (word_idx, word) in self.dirty_overflow.iter_mut().enumerate() {
            let mut w = *word;
            *word = 0;
            while w != 0 {
                let bit = w.trailing_zeros() as usize;
                w &= w - 1;
                let idx = 64 + word_idx * 64 + bit;
                if let Some(field) = self.fields.get(idx)
                    && field.observed
                {
                    field.signal.update(|rev| *rev = rev.wrapping_add(1));
                    notified += 1;
                }
            }
        }
        notified
    }

    /// In-place schema migration during hot-reload: preserves both live `Val` state and
    /// existing `Signal` identity for compatible fields (including `StringSlot` <-> `ConstStr`,
    /// `Option` `None` <-> `Some(T)`, and `Enum` <-> `EnumPayload`), while replacing stale
    /// `ConstStr` indices from the old module with the new schema's valid default.
    pub fn migrate_schema(&mut self, new_fields: &[(&str, Val, bool)]) {
        let mut old = core::mem::take(&mut self.fields);
        let mut migrated = Vec::with_capacity(new_fields.len());
        for &(fname, default_val, observed) in new_fields {
            if let Some(pos) = old.iter().position(|existing| {
                existing.name == fname && is_migratable(existing.value, default_val)
            }) {
                let mut existing = old.swap_remove(pos);
                existing.observed = observed;
                // A ConstStr from the previous module references the old string table
                // (whose indices may no longer be valid); refresh it to the new default
                // while keeping the existing Signal identity intact.
                if uses_old_const_str(existing.value) {
                    existing.value = default_val;
                }
                migrated.push(existing);
            } else {
                migrated.push(DynamicField {
                    name: String::from(fname),
                    value: default_val,
                    signal: Signal::new(0),
                    observed,
                });
            }
        }
        let overflow_words = migrated.len().saturating_sub(64).div_ceil(64);
        self.fields = migrated;
        self.dirty_low = 0;
        self.dirty_overflow.clear();
        self.dirty_overflow.resize(overflow_words, 0);
    }

    /// Release field storage when the owning module is unloaded while preserving
    /// slot indices for other live modules.
    pub fn release(&mut self) {
        self.owner_module = None;
        self.name = String::new();
        self.fields = Vec::new();
        self.dirty_low = 0;
        self.dirty_overflow = Vec::new();
    }
}

fn is_string_handle(val: Val) -> bool {
    val.tag == ValTag::Handle as u8 && val.aux == HandleKind::StringSlot as u8
}

fn is_string_like(val: Val) -> bool {
    val.tag == ValTag::ConstStr as u8 || is_string_handle(val)
}

fn is_enum_like(val: Val) -> bool {
    val.tag == ValTag::Enum as u8 || val.tag == ValTag::EnumPayload as u8
}

fn uses_old_const_str(val: Val) -> bool {
    val.tag == ValTag::ConstStr as u8
        || (val.tag == ValTag::EnumPayload as u8 && val.aux == ValTag::ConstStr as u8)
        || val.tag == ValTag::CustomColorToken as u8
}

fn is_migratable(old_val: Val, new_default: Val) -> bool {
    if old_val.tag == new_default.tag {
        if old_val.tag == ValTag::Handle as u8 {
            return old_val.aux == new_default.aux;
        }
        return true;
    }
    if is_string_like(old_val) && is_string_like(new_default) {
        return true;
    }
    if is_enum_like(old_val) && is_enum_like(new_default) {
        return true;
    }
    // Option<T> migrates freely between None and Some(T).
    old_val.is_none() || new_default.is_none()
}
