//! `ModelSlotId` indirection and zero-allocation bitmask-dirty `DynamicModelSlot`.

use alloc::string::String;
use alloc::vec::Vec;

use mirui::core::reactive::Signal;

use crate::error::VmError;
use crate::format::{ModelFieldSchema, ModuleView};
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

#[derive(Clone)]
pub struct DynamicField {
    pub name: String,
    pub value: Val,
    pub signal: Signal<u32>,
    pub observed: bool,
    pub schema_flags: u16,
}

#[derive(Clone)]
pub struct DynamicModelSlot {
    pub owner_module: Option<ModuleId>,
    pub name: String,
    pub fields: Vec<DynamicField>,
    dirty_low: u64,
    dirty_overflow: Vec<u64>,
    /// The save candidate of the persistent root this instance belongs to.
    #[cfg(feature = "persistence")]
    pub(crate) persistence: Option<crate::persist::SlotPersistence>,
}

impl DynamicModelSlot {
    pub fn new(
        owner_module: ModuleId,
        name: impl Into<String>,
        initial_fields: &[(&str, Val, u16)],
    ) -> Self {
        let mut fields = Vec::with_capacity(initial_fields.len());
        for &(fname, value, schema_flags) in initial_fields {
            fields.push(DynamicField {
                name: String::from(fname),
                value,
                signal: Signal::new(0),
                observed: (schema_flags & ModelFieldSchema::FLAG_OBSERVED) != 0,
                schema_flags,
            });
        }
        let overflow_words = fields.len().saturating_sub(64).div_ceil(64);
        Self {
            owner_module: Some(owner_module),
            name: name.into(),
            fields,
            dirty_low: 0,
            dirty_overflow: alloc::vec![0u64; overflow_words],
            #[cfg(feature = "persistence")]
            persistence: None,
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

    /// Forget pending changes without notifying observers, after a Model
    /// initialiser wrote the first values of a new instance.
    pub fn clear_dirty(&mut self) {
        self.dirty_low = 0;
        self.dirty_overflow.fill(0);
    }

    /// End a rejected mutation: its writes stay but notify no reader. The
    /// record is still a save candidate, as `ModelRoot::update_path`
    /// marks it before learning the update was rejected.
    pub fn discard(&mut self) {
        #[cfg(feature = "persistence")]
        if let Some(persistence) = &self.persistence {
            mirui::core::model::PersistenceState::changed(&*persistence.candidate);
        }
        self.clear_dirty();
    }

    /// Flush dirty bits to field `Signal`s with zero heap allocations. A
    /// commit ends a mutation, which makes a persistent root a save candidate.
    pub fn commit(&mut self) -> u32 {
        #[cfg(feature = "persistence")]
        if let Some(persistence) = &self.persistence {
            mirui::core::model::PersistenceState::changed(&*persistence.candidate);
        }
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
    /// `Option<T>` `None` <-> `Some(T)` with matching inner type, and `Enum` with remapped
    /// `type_id`), remapping `ConstStr` indices into `new_view` when retained.
    /// Returns the indices of the fields that took their schema default.
    pub fn migrate_schema(
        &mut self,
        new_fields: &[(&str, Val, u16)],
        old_view: ModuleView<'_>,
        new_view: ModuleView<'_>,
    ) -> Vec<usize> {
        let mut old = core::mem::take(&mut self.fields);
        let mut fresh = Vec::new();
        let mut migrated = Vec::with_capacity(new_fields.len());
        for &(fname, default_val, new_flags) in new_fields {
            let observed = (new_flags & ModelFieldSchema::FLAG_OBSERVED) != 0;
            if let Some(pos) = old.iter().position(|existing| {
                existing.name == fname
                    && is_migratable(
                        existing.value,
                        existing.schema_flags,
                        default_val,
                        new_flags,
                    )
            }) {
                let mut existing = old.swap_remove(pos);
                existing.observed = observed;
                existing.schema_flags = new_flags;
                if let Some(remapped) =
                    remap_model_value(existing.value, default_val, old_view, new_view)
                {
                    existing.value = remapped;
                } else {
                    existing.value = default_val;
                }
                migrated.push(existing);
            } else {
                fresh.push(migrated.len());
                migrated.push(DynamicField {
                    name: String::from(fname),
                    value: default_val,
                    signal: Signal::new(0),
                    observed,
                    schema_flags: new_flags,
                });
            }
        }
        let overflow_words = migrated.len().saturating_sub(64).div_ceil(64);
        self.fields = migrated;
        self.dirty_low = 0;
        self.dirty_overflow.clear();
        self.dirty_overflow.resize(overflow_words, 0);
        fresh
    }

    /// Release field storage when the owning module is unloaded while preserving
    /// slot indices for other live modules.
    pub fn release(&mut self) {
        self.owner_module = None;
        self.name = String::new();
        self.fields = Vec::new();
        self.dirty_low = 0;
        self.dirty_overflow = Vec::new();
        #[cfg(feature = "persistence")]
        {
            self.persistence = None;
        }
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

fn is_color_token_like(val: Val) -> bool {
    val.tag == ValTag::BuiltinColorToken as u8 || val.tag == ValTag::CustomColorToken as u8
}

fn value_string_index(val: Val) -> Option<u16> {
    match val.tag_enum() {
        Some(ValTag::ConstStr | ValTag::CustomColorToken) => Some(val.flags),
        Some(ValTag::EnumPayload) if val.aux == ValTag::ConstStr as u8 => {
            u16::try_from(val.data).ok()
        }
        _ => None,
    }
}

fn remap_model_value(
    mut value: Val,
    new_default: Val,
    old_view: ModuleView<'_>,
    new_view: ModuleView<'_>,
) -> Option<Val> {
    if value.tag == ValTag::Enum as u8 && new_default.tag == ValTag::Enum as u8 {
        value.flags = new_default.flags;
    }
    if let Some(old_idx) = value_string_index(value) {
        let text = old_view.get_str(old_idx)?;
        let new_idx =
            (0..new_view.string_count()).find(|&idx| new_view.get_str(idx) == Some(text))?;
        if value.tag == ValTag::EnumPayload as u8 {
            value.data = u32::from(new_idx);
        } else {
            value.flags = new_idx;
        }
    }
    Some(value)
}

fn is_migratable(old_val: Val, old_flags: u16, new_default: Val, new_flags: u16) -> bool {
    let old_tag = ModelFieldSchema::inner_tag_flags(old_flags);
    let new_tag = ModelFieldSchema::inner_tag_flags(new_flags);
    if let (Some(old_inner), Some(new_inner)) = (old_tag, new_tag) {
        if ModelFieldSchema::is_optional_flags(old_flags)
            != ModelFieldSchema::is_optional_flags(new_flags)
        {
            return false;
        }
        if old_inner != new_inner {
            return false;
        }
        let old_enum = ModelFieldSchema::enum_hash_flags(old_flags);
        let new_enum = ModelFieldSchema::enum_hash_flags(new_flags);
        if old_enum.is_some() && new_enum.is_some() && old_enum != new_enum {
            return false;
        }
        return true;
    }
    if old_val.tag == new_default.tag {
        if old_val.tag == ValTag::Handle as u8 {
            return old_val.aux == new_default.aux;
        }
        return true;
    }
    if is_string_like(old_val) && is_string_like(new_default) {
        return true;
    }
    if is_color_token_like(old_val) && is_color_token_like(new_default) {
        return true;
    }
    if is_enum_like(old_val) && is_enum_like(new_default) {
        let old_enum = ModelFieldSchema::enum_hash_flags(old_flags);
        let new_enum = ModelFieldSchema::enum_hash_flags(new_flags);
        if old_enum.is_some() && new_enum.is_some() && old_enum != new_enum {
            return false;
        }
        return true;
    }
    // Untyped hand-built modules without schema type metadata fall back to legacy Option migration.
    old_tag.is_none() && new_tag.is_none() && (old_val.is_none() || new_default.is_none())
}
