//! `ModelSlotId` indirection and `DynamicModelSlot`, whose updates run on a
//! native model root that publishes its zero-allocation bitmask-dirty fields.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use mirui::core::model::DynModel;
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

/// Live model slots a runtime can hold: the slot index of a handle is 16
/// bits, the other 32 its generation.
pub const MAX_MODEL_SLOTS: u32 = 1 << 16;

impl ModelSlotId {
    /// The handle of this slot at `generation` (0 for a declaration's
    /// instance): the index in the low half of `data`, the generation's high
    /// half in its high half and its low half in `flags`.
    pub(crate) fn handle(self, generation: u32) -> Val {
        let mut handle = Val::handle(
            HandleKind::ModelSlot,
            (self.0 & 0xffff) | (generation & 0xffff_0000),
        );
        handle.flags = generation as u16;
        handle
    }

    /// The slot and generation `handle` names.
    pub(crate) fn of_handle(handle: Val) -> Option<(Self, u32)> {
        (handle.tag == ValTag::Handle as u8 && handle.aux == HandleKind::ModelSlot as u8).then(
            || {
                (
                    Self(handle.data & 0xffff),
                    (handle.data & 0xffff_0000) | u32::from(handle.flags),
                )
            },
        )
    }
}

impl crate::val::IntoVal for ModelSlotId {
    fn into_val(self) -> Val {
        Val::handle(crate::val::HandleKind::ModelSlot, self.0)
    }
}

#[derive(Clone)]
pub struct DynamicField {
    pub name: String,
    pub value: Val,
    pub signal: Option<Signal<u32>>,
    pub observed: bool,
    pub schema_flags: u16,
}

/// The written fields of one instance and the `Signal`s that tell their
/// observers, shared with the instance's native root: the root publishes
/// them when it accepts an update, so publication never touches the
/// runtime.
#[derive(Default)]
pub(crate) struct DynPublish {
    /// The slot of the instance, so the item of a native list tells which
    /// slot holds its fields.
    pub(crate) slot: Cell<u32>,
    dirty_low: Cell<u64>,
    dirty_overflow: RefCell<Vec<u64>>,
    /// Per field, the `Signal` of an observed field.
    signals: RefCell<Vec<Option<Signal<u32>>>>,
}

impl DynPublish {
    /// Take `fields`' signals and forget pending writes, after the fields
    /// were created, migrated or restored by a rollback.
    fn rebind(&self, fields: &[DynamicField]) {
        let mut signals = self.signals.borrow_mut();
        signals.clear();
        signals.extend(
            fields
                .iter()
                .map(|field| field.observed.then(|| field.signal.clone()).flatten()),
        );
        let mut overflow = self.dirty_overflow.borrow_mut();
        overflow.clear();
        overflow.resize(fields.len().saturating_sub(64).div_ceil(64), 0);
        self.dirty_low.set(0);
    }

    fn mark(&self, idx: usize) {
        if idx < 64 {
            self.dirty_low.set(self.dirty_low.get() | 1u64 << idx);
        } else if let Some(word) = self.dirty_overflow.borrow_mut().get_mut((idx - 64) / 64) {
            *word |= 1u64 << ((idx - 64) % 64);
        }
    }

    fn clear(&self) {
        self.dirty_low.set(0);
        self.dirty_overflow.borrow_mut().fill(0);
    }

    fn notify(&self, idx: usize) {
        let signal = self.signals.borrow().get(idx).cloned().flatten();
        if let Some(signal) = signal {
            signal.update(|rev| *rev = rev.wrapping_add(1));
        }
    }
}

impl mirui::core::model::ErasedModelHost for DynPublish {
    /// Flush the dirty bits to the field `Signal`s with zero heap
    /// allocations.
    fn publish(&self) {
        let mut mask = self.dirty_low.replace(0);
        while mask != 0 {
            let bit = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            self.notify(bit);
        }
        let words = self.dirty_overflow.borrow().len();
        for word_idx in 0..words {
            let Some(mut w) = self
                .dirty_overflow
                .borrow_mut()
                .get_mut(word_idx)
                .map(core::mem::take)
            else {
                break;
            };
            while w != 0 {
                let bit = w.trailing_zeros() as usize;
                w &= w - 1;
                self.notify(64 + word_idx * 64 + bit);
            }
        }
    }

    fn discard(&self) {
        self.clear();
    }

    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

/// One owned child slot of a dynamic model item, matching its schema entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SlotChild {
    Model(ModelSlotId),
    List,
    Map,
    Set,
}

#[derive(Clone)]
pub struct DynamicModelSlot {
    pub owner_module: Option<ModuleId>,
    pub name: String,
    pub fields: Vec<DynamicField>,
    pub(crate) publish: Rc<DynPublish>,
    /// The native node of this instance (a root, or an owned child of
    /// one), which runs its updates; none on a temporary instance standing
    /// in for one.
    pub(crate) model: Option<Rc<DynModel>>,
    /// The storage key of a persistent root instance.
    #[cfg(feature = "persistence")]
    pub(crate) persistence: Option<crate::persist::SlotPersistence>,
    /// Whether this is an item of an owned model list or map (or an instance an
    /// item owns), created dynamically rather than one per model declaration.
    pub(crate) item: bool,
    /// Whether this slot is a non-instantiated schema placeholder for an
    /// `item_only` model (`ModelSchema::FLAG_ITEM_ONLY`).
    pub(crate) item_only: bool,
    /// Bumped when an item slot is released; an item's handle carries it,
    /// so a handle to a removed item never names the item that reuses the
    /// slot. A slot whose generation reaches its limit is never reused,
    /// so it never wraps.
    pub(crate) generation: u32,
    /// Schema index of this instance's model in its owning module (`0..model_count`).
    pub(crate) model_idx: u16,
    /// For an item, each owned child in schema order.
    pub(crate) children: Vec<SlotChild>,
}

impl DynamicModelSlot {
    pub fn new(
        owner_module: ModuleId,
        name: impl Into<String>,
        initial_fields: &[(&str, Val, u16)],
    ) -> Self {
        let mut fields = Vec::with_capacity(initial_fields.len());
        for &(fname, value, schema_flags) in initial_fields {
            let observed = (schema_flags & ModelFieldSchema::FLAG_OBSERVED) != 0;
            fields.push(DynamicField {
                name: String::from(fname),
                value,
                signal: observed.then(|| Signal::new(0)),
                observed,
                schema_flags,
            });
        }
        let publish = Rc::new(DynPublish::default());
        publish.rebind(&fields);
        Self {
            owner_module: Some(owner_module),
            name: name.into(),
            fields,
            publish,
            model: None,
            #[cfg(feature = "persistence")]
            persistence: None,
            item: false,
            item_only: false,
            generation: 0,
            model_idx: 0,
            children: Vec::new(),
        }
    }

    pub(crate) fn new_item_only_placeholder(
        owner_module: ModuleId,
        name: impl Into<String>,
        model_idx: u16,
    ) -> Self {
        Self {
            owner_module: Some(owner_module),
            name: name.into(),
            fields: Vec::new(),
            publish: Rc::new(DynPublish::default()),
            model: None,
            #[cfg(feature = "persistence")]
            persistence: None,
            item: false,
            item_only: true,
            generation: 0,
            model_idx,
            children: Vec::new(),
        }
    }

    /// The handle bytecode addresses this instance by.
    pub(crate) fn handle(&self, id: ModelSlotId) -> Val {
        id.handle(self.generation)
    }

    /// The host the instance's native node publishes through.
    pub(crate) fn host(&self) -> Rc<dyn mirui::core::model::ErasedModelHost> {
        self.publish.clone()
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
        if field.observed
            && let Some(signal) = &field.signal
        {
            let _ = signal.get();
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
        self.publish.mark(idx);
        Ok(())
    }

    /// Forget pending changes without notifying observers: a Model
    /// initialiser wrote the first values of a new instance, or the update
    /// that wrote them was rejected.
    pub fn clear_dirty(&mut self) {
        self.publish.clear();
    }

    /// Take the fields' signals again after a rollback restored them.
    pub(crate) fn rebind(&self) {
        self.publish.rebind(&self.fields);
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
                if observed {
                    existing.signal.get_or_insert_with(|| Signal::new(0));
                } else {
                    existing.signal = None;
                }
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
                    signal: observed.then(|| Signal::new(0)),
                    observed,
                    schema_flags: new_flags,
                });
            }
        }
        self.fields = migrated;
        self.publish.rebind(&self.fields);
        fresh
    }

    /// Release field storage when the owning module is unloaded while preserving
    /// slot indices for other live modules.
    pub fn release(&mut self) {
        self.owner_module = None;
        self.name = String::new();
        self.fields = Vec::new();
        self.publish.rebind(&[]);
        self.model = None;
        #[cfg(feature = "persistence")]
        {
            self.persistence = None;
        }
        self.children = Vec::new();
        if self.item {
            self.generation = self.generation.saturating_add(1);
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

fn remap_model_value(
    mut value: Val,
    new_default: Val,
    old_view: ModuleView<'_>,
    new_view: ModuleView<'_>,
) -> Option<Val> {
    if value.tag == ValTag::Enum as u8 && new_default.tag == ValTag::Enum as u8 {
        value.flags = new_default.flags;
    }
    value.remap_literal(old_view, new_view)
}

pub(crate) fn is_migratable(
    old_val: Val,
    old_flags: u16,
    new_default: Val,
    new_flags: u16,
) -> bool {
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
