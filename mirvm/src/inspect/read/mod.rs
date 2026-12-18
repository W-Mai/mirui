//! Read-only tree snapshot decoder (`VmRuntime::inspect_models`) over live
//! `DynamicModelSlot` instances, reactive collections, and `SectionKind::ModelTypes`.

mod keys;
mod raw;
mod value;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use self::keys::format_key_parts_type;
use super::types::{
    InspectedChild, InspectedField, InspectedMapEntry, InspectedSetEntry, InspectedValue,
    ModelNodeSnapshot,
};
use crate::format::{ModelChildKind, ModelSchema, ModelView, ModuleView};
use crate::lang::model_collection::{map_entries_of, set_keys_of};
use crate::lang::model_list::list_items;
use crate::model::{DynamicField, DynamicModelSlot, ModelSlotId, SlotChild};
use crate::reflect::{MAX_REFLECT_DEPTH, ModelTypesSchema, NO_REFLECT_STR, NO_REFLECT_TYPE};
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::Val;

pub use raw::decode_raw_val;

pub(crate) fn inspect_models(rt: &VmRuntime, module_id: ModuleId) -> Vec<ModelNodeSnapshot> {
    let Some(loaded) = rt.get_module(module_id) else {
        return Vec::new();
    };
    let Some(view) = loaded.module.view() else {
        return Vec::new();
    };
    let reflect = ModelTypesSchema::decode(view.model_types_bytes());
    let models: Vec<ModelView<'_>> = view.iter_models().flatten().collect();

    // Determine which models are owned by a parent model/collection so we only
    // emit true top-level root singletons at the root of the tree.
    let mut owned = alloc::vec![false; models.len()];
    for model in &models {
        for entry in model.children() {
            let (kind, child) = ModelSchema::child_kind(entry);
            if kind != ModelChildKind::Set
                && let Some(flag) = owned.get_mut(usize::from(child))
            {
                *flag = true;
            }
        }
    }

    let cx = ReadCx {
        rt,
        module_id,
        view: &view,
        models: &models,
        singleton_slots: &loaded.model_slots,
        reflect: reflect.as_ref(),
    };

    let mut roots = Vec::new();
    for (model_idx, &slot_id) in loaded.model_slots.iter().enumerate() {
        if owned.get(model_idx).copied().unwrap_or(false) {
            continue;
        }
        let Some(slot) = rt.get_model_slot(slot_id) else {
            continue;
        };
        if slot.item_only {
            continue;
        }
        if let Some(model_view) = models.get(model_idx)
            && model_view.item_only
        {
            continue;
        }
        if let Some(node) = cx.snapshot_slot(slot_id, model_idx as u16, 0) {
            roots.push(node);
        }
    }
    roots
}

pub(super) struct ReadCx<'a> {
    pub(super) rt: &'a VmRuntime,
    pub(super) module_id: ModuleId,
    pub(super) view: &'a ModuleView<'a>,
    pub(super) models: &'a [ModelView<'a>],
    pub(super) singleton_slots: &'a [ModelSlotId],
    pub(super) reflect: Option<&'a ModelTypesSchema>,
}

impl<'a> ReadCx<'a> {
    fn snapshot_slot(
        &self,
        slot_id: ModelSlotId,
        model_idx: u16,
        depth: usize,
    ) -> Option<ModelNodeSnapshot> {
        if depth > MAX_REFLECT_DEPTH {
            return None;
        }
        let slot = self.rt.get_model_slot(slot_id)?;
        let model_view = self.models.get(usize::from(model_idx)).copied();
        let exported = model_view.is_some_and(|m| m.exported);

        let fields = match (
            self.reflect,
            self.reflect
                .and_then(|r| r.models.get(usize::from(model_idx))),
        ) {
            (Some(schema), Some(entry)) => self.snapshot_reflected_fields(slot, schema, entry),
            _ => self.snapshot_fallback_fields(slot),
        };

        let children = if let Some(mview) = model_view {
            self.snapshot_children(slot_id, slot, model_idx, mview, depth + 1)
        } else {
            Vec::new()
        };

        Some(ModelNodeSnapshot {
            slot: slot_id,
            generation: slot.generation,
            model_idx,
            name: slot.name.clone(),
            exported,
            fields,
            children,
        })
    }

    fn snapshot_reflected_fields(
        &self,
        slot: &DynamicModelSlot,
        schema: &ModelTypesSchema,
        entry: &crate::reflect::ModelReflectEntry,
    ) -> Vec<InspectedField> {
        let vals: Vec<Val> = slot.fields.iter().map(|f| f.value).collect();
        let mut out = Vec::with_capacity(entry.fields.len());
        for (logical_idx, lf) in entry.fields.iter().enumerate() {
            if lf.is_synthetic() {
                continue;
            }
            let start = usize::from(lf.slot_offset);
            let end = start.saturating_add(usize::from(lf.slot_count));
            let slice = vals.get(start..end).unwrap_or(&[]);
            let name = String::from(self.view.get_str(lf.name_str).unwrap_or("_"));
            let type_name = schema.format_type_name(self.view, lf.ty);
            let (value, editable) = self.decode_value(schema, lf.ty, slice, 0);
            out.push(InspectedField {
                index: logical_idx as u16,
                slot_offset: lf.slot_offset,
                slot_count: lf.slot_count,
                name,
                type_name,
                observed: lf.is_observed(),
                persisted: lf.is_persisted(),
                editable,
                value,
            });
        }
        out
    }

    fn snapshot_fallback_fields(&self, slot: &DynamicModelSlot) -> Vec<InspectedField> {
        let mut out = Vec::new();
        for (idx, f) in slot.fields.iter().enumerate() {
            if f.name.ends_with("_revision") || f.name.contains("_revision#") {
                continue;
            }
            let (type_name, value, editable) = self.decode_fallback_field(f);
            out.push(InspectedField {
                index: idx as u16,
                slot_offset: idx as u16,
                slot_count: 1,
                name: f.name.clone(),
                type_name,
                observed: f.observed,
                persisted: false,
                editable,
                value,
            });
        }
        out
    }

    fn decode_fallback_field(&self, f: &DynamicField) -> (String, InspectedValue, bool) {
        decode_raw_val(self.rt, self.module_id, self.view, f.value)
    }

    fn snapshot_children(
        &self,
        owner_slot_id: ModelSlotId,
        owner_slot: &DynamicModelSlot,
        model_idx: u16,
        model_view: ModelView<'_>,
        depth: usize,
    ) -> Vec<InspectedChild> {
        let mut out = Vec::with_capacity(usize::from(model_view.child_count));
        let reflect_entry = self
            .reflect
            .and_then(|r| r.models.get(usize::from(model_idx)));
        for (cidx, entry) in (0u16..).zip(model_view.children()) {
            let (kind, target_model_idx) = ModelSchema::child_kind(entry);
            let child_reflect = reflect_entry.and_then(|e| e.children.get(usize::from(cidx)));
            let field_name = child_reflect
                .and_then(|cr| {
                    (cr.field_name_str != NO_REFLECT_STR)
                        .then(|| self.view.get_str(cr.field_name_str))
                        .flatten()
                })
                .or_else(|| {
                    model_view
                        .get_child_name_str(cidx)
                        .filter(|&s| s != ModelSchema::NO_CHILD_NAME)
                        .and_then(|s| self.view.get_str(s))
                })
                .map(String::from)
                .unwrap_or_else(|| format!("child_{cidx}"));

            let item_type = self
                .models
                .get(usize::from(target_model_idx))
                .and_then(|m| self.view.get_str(m.name_str_idx))
                .map(String::from)
                .unwrap_or_else(|| String::from("Model"));

            match kind {
                ModelChildKind::Model => {
                    let child_slot_id = if owner_slot.item {
                        match owner_slot.children.get(usize::from(cidx)) {
                            Some(SlotChild::Model(id)) => Some(*id),
                            _ => None,
                        }
                    } else {
                        self.singleton_slots
                            .get(usize::from(target_model_idx))
                            .copied()
                    };
                    if let Some(cid) = child_slot_id
                        && let Some(node) = self.snapshot_slot(cid, target_model_idx, depth)
                    {
                        out.push(InspectedChild::Model {
                            child_idx: cidx,
                            field_name,
                            node: Box::new(node),
                        });
                    }
                }
                ModelChildKind::List => {
                    let item_ids = list_items(self.rt, owner_slot_id, cidx).unwrap_or_default();
                    let mut items = Vec::with_capacity(item_ids.len());
                    for item_id in item_ids {
                        if let Some(node) = self.snapshot_slot(item_id, target_model_idx, depth) {
                            items.push(node);
                        }
                    }
                    out.push(InspectedChild::List {
                        child_idx: cidx,
                        field_name,
                        item_type,
                        items,
                    });
                }
                ModelChildKind::Map => {
                    let key_parts = self
                        .view
                        .iter_model_collections()
                        .flatten()
                        .find(|c| c.model == model_idx && c.child == cidx)
                        .map(|c| c.key_parts)
                        .unwrap_or(&[]);
                    let key_ty_id = child_reflect
                        .map(|c| c.key_ty)
                        .filter(|&k| k != NO_REFLECT_TYPE);
                    let key_type = match (self.reflect, key_ty_id) {
                        (Some(s), Some(k)) => s.format_type_name(self.view, k),
                        _ => format_key_parts_type(key_parts),
                    };
                    let raw_entries =
                        map_entries_of(self.rt, owner_slot_id, cidx).unwrap_or_default();
                    let mut entries = Vec::with_capacity(raw_entries.len());
                    for (raw_key, item_id) in raw_entries {
                        if let Some(node) = self.snapshot_slot(item_id, target_model_idx, depth) {
                            let (key, key_label) =
                                self.decode_collection_key(key_parts, key_ty_id, &raw_key);
                            entries.push(InspectedMapEntry {
                                raw_key,
                                key_label,
                                key,
                                node,
                            });
                        }
                    }
                    out.push(InspectedChild::Map {
                        child_idx: cidx,
                        field_name,
                        key_type,
                        item_type,
                        entries,
                    });
                }
                ModelChildKind::Set => {
                    let key_parts = self
                        .view
                        .iter_model_collections()
                        .flatten()
                        .find(|c| c.model == model_idx && c.child == cidx)
                        .map(|c| c.key_parts)
                        .unwrap_or(&[]);
                    let key_ty_id = child_reflect
                        .map(|c| c.key_ty)
                        .filter(|&k| k != NO_REFLECT_TYPE);
                    let key_type = match (self.reflect, key_ty_id) {
                        (Some(s), Some(k)) => s.format_type_name(self.view, k),
                        _ => format_key_parts_type(key_parts),
                    };
                    let raw_keys = set_keys_of(self.rt, owner_slot_id, cidx).unwrap_or_default();
                    let mut entries = Vec::with_capacity(raw_keys.len());
                    for raw_key in raw_keys {
                        let (key, key_label) =
                            self.decode_collection_key(key_parts, key_ty_id, &raw_key);
                        entries.push(InspectedSetEntry {
                            raw_key,
                            key_label,
                            key,
                        });
                    }
                    out.push(InspectedChild::Set {
                        child_idx: cidx,
                        field_name,
                        key_type,
                        entries,
                    });
                }
            }
        }
        out
    }
}
