//! Read-only tree snapshot decoder (`VmRuntime::inspect_models`) over live
//! `DynamicModelSlot` instances, reactive collections, and `SectionKind::ModelTypes`.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use mirui::types::Fixed;
use mirui::ui::theme::ColorTokenKey;
use mirui::ui::widgets::TextDocument;
use mirui::ui::widgets::text_document::TextDocumentHandle;

use super::types::{
    DimensionKind, FloatWidth, InspectedChild, InspectedEnumVariant, InspectedField,
    InspectedMapEntry, InspectedNamedValue, InspectedSetEntry, InspectedValue, IntWidth,
    ModelNodeSnapshot, builtin_color_token_decl_names,
};
use crate::format::{KeyPart, ModelChildKind, ModelSchema, ModelView, ModuleView};
use crate::lang::model_collection::{map_entries_of, set_keys_of};
use crate::lang::model_list::list_items;
use crate::model::{DynamicField, DynamicModelSlot, ModelSlotId, SlotChild};
use crate::reflect::{
    MAX_REFLECT_DEPTH, ModelTypesSchema, NO_REFLECT_STR, NO_REFLECT_TYPE, ReflectType,
    ReflectVariantStyle,
};
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::{DimKind, HandleKind, RefRegion, Val, ValTag};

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

struct ReadCx<'a> {
    rt: &'a VmRuntime,
    module_id: ModuleId,
    view: &'a ModuleView<'a>,
    models: &'a [ModelView<'a>],
    singleton_slots: &'a [ModelSlotId],
    reflect: Option<&'a ModelTypesSchema>,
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

    fn decode_value(
        &self,
        schema: &ModelTypesSchema,
        ty_id: u16,
        slots: &[Val],
        depth: usize,
    ) -> (InspectedValue, bool) {
        if depth > MAX_REFLECT_DEPTH {
            return (
                InspectedValue::Opaque {
                    type_name: String::from("_"),
                    summary: String::from("..."),
                },
                false,
            );
        }
        let Some(ty) = schema.types.get(usize::from(ty_id)) else {
            return (InspectedValue::Unit, false);
        };
        let v0 = slots.first().copied().unwrap_or(Val::UNIT);
        let d = depth + 1;
        match ty {
            ReflectType::Unit => (InspectedValue::Unit, false),
            ReflectType::Bool => (InspectedValue::Bool(v0.data != 0), true),
            ReflectType::Char => {
                let ch = char::from_u32(v0.data).unwrap_or('\u{FFFD}');
                (InspectedValue::Char(ch), true)
            }
            ReflectType::I8 => (
                InspectedValue::Signed {
                    width: IntWidth::I8,
                    value: i64::from(v0.data as i32 as i8),
                },
                true,
            ),
            ReflectType::I16 => (
                InspectedValue::Signed {
                    width: IntWidth::I16,
                    value: i64::from(v0.data as i32 as i16),
                },
                true,
            ),
            ReflectType::I32 => (
                InspectedValue::Signed {
                    width: IntWidth::I32,
                    value: i64::from(v0.data as i32),
                },
                true,
            ),
            ReflectType::Isize => (
                InspectedValue::Signed {
                    width: IntWidth::Isize,
                    value: i64::from(v0.data as i32),
                },
                true,
            ),
            ReflectType::I64 => {
                let lo = u64::from(v0.data);
                let hi = u64::from(slots.get(1).copied().unwrap_or(Val::UNIT).data);
                (
                    InspectedValue::Signed {
                        width: IntWidth::I64,
                        value: ((hi << 32) | lo) as i64,
                    },
                    true,
                )
            }
            ReflectType::U8 => (
                InspectedValue::Unsigned {
                    width: IntWidth::U8,
                    value: u64::from(v0.data & 0xFF),
                },
                true,
            ),
            ReflectType::U16 => (
                InspectedValue::Unsigned {
                    width: IntWidth::U16,
                    value: u64::from(v0.data & 0xFFFF),
                },
                true,
            ),
            ReflectType::U32 => (
                InspectedValue::Unsigned {
                    width: IntWidth::U32,
                    value: u64::from(v0.data),
                },
                true,
            ),
            ReflectType::Usize => (
                InspectedValue::Unsigned {
                    width: IntWidth::Usize,
                    value: u64::from(v0.data),
                },
                true,
            ),
            ReflectType::U64 => {
                let lo = u64::from(v0.data);
                let hi = u64::from(slots.get(1).copied().unwrap_or(Val::UNIT).data);
                (
                    InspectedValue::Unsigned {
                        width: IntWidth::U64,
                        value: (hi << 32) | lo,
                    },
                    true,
                )
            }
            ReflectType::F32 => {
                let f = f32::from_bits(v0.data);
                (
                    InspectedValue::Float {
                        width: FloatWidth::F32,
                        bits: f64::from(f).to_bits(),
                        formatted: format_f32(f),
                    },
                    true,
                )
            }
            ReflectType::F64 => {
                let lo = u64::from(v0.data);
                let hi = u64::from(slots.get(1).copied().unwrap_or(Val::UNIT).data);
                let bits = (hi << 32) | lo;
                let f = f64::from_bits(bits);
                (
                    InspectedValue::Float {
                        width: FloatWidth::F64,
                        bits,
                        formatted: format_f64(f),
                    },
                    true,
                )
            }
            ReflectType::Fixed => {
                let raw_bits = v0.data as i32;
                let fx = Fixed::from_bits(raw_bits);
                (
                    InspectedValue::Fixed {
                        raw_bits,
                        formatted: format!("{fx}"),
                    },
                    true,
                )
            }
            ReflectType::Color => {
                let [r, g, b, a] = v0.data.to_le_bytes();
                (InspectedValue::Color { r, g, b, a }, true)
            }
            ReflectType::ColorToken { slots: ct_slots } => {
                if *ct_slots >= 2 {
                    let disc = v0.data;
                    if let Some((_, name)) =
                        builtin_color_token_decl_names().find(|&(i, _)| i == disc)
                    {
                        (
                            InspectedValue::ColorToken {
                                disc,
                                name: String::from(name),
                                custom_key: None,
                            },
                            true,
                        )
                    } else {
                        let key_val = slots.get(1).copied().unwrap_or(Val::UNIT);
                        let custom_key = self
                            .rt
                            .native_value(self.module_id, key_val)
                            .and_then(|rc| rc.downcast_ref::<ColorTokenKey>().map(|k| k.raw()));
                        let name = match custom_key {
                            Some(k) => format!("Custom(0x{k:016x})"),
                            None => String::from("Custom"),
                        };
                        (
                            InspectedValue::ColorToken {
                                disc: 14,
                                name,
                                custom_key,
                            },
                            true,
                        )
                    }
                } else {
                    decode_1slot_color_token(self.view, v0)
                }
            }
            ReflectType::Dimension { slots: dim_slots } => {
                if *dim_slots >= 2 {
                    let disc = v0.data;
                    let payload = slots.get(1).copied().unwrap_or(Val::UNIT).data as i32;
                    let (kind, raw_bits, formatted) = match disc {
                        0 => (
                            DimensionKind::Px,
                            payload,
                            format!("{}px", Fixed::from_bits(payload)),
                        ),
                        1 => (
                            DimensionKind::Percent,
                            payload,
                            format!("{}%", Fixed::from_bits(payload)),
                        ),
                        3 => (DimensionKind::Content, 0, String::from("Content")),
                        _ => (DimensionKind::Auto, 0, String::from("Auto")),
                    };
                    (
                        InspectedValue::Dimension {
                            kind,
                            raw_bits,
                            formatted,
                        },
                        true,
                    )
                } else {
                    decode_1slot_dimension(v0)
                }
            }
            ReflectType::Transition { inner_ty, .. } => {
                self.decode_value(schema, *inner_ty, slots, d)
            }
            ReflectType::Entity => {
                let raw = (u64::from(v0.flags) << 32) | u64::from(v0.data);
                (
                    InspectedValue::Entity {
                        raw,
                        formatted: format!("Entity({}:{})", v0.data, v0.flags),
                    },
                    false,
                )
            }
            ReflectType::String => {
                let text = self.read_str_val(v0);
                (InspectedValue::String(text), true)
            }
            ReflectType::StaticStr => {
                let text = self.read_str_val(v0);
                (InspectedValue::StaticStr(text), false)
            }
            ReflectType::Option { inner, boxed, .. } => {
                let inner_type = schema.format_type_name(self.view, *inner);
                if *boxed {
                    if v0.is_none() {
                        (
                            InspectedValue::Option {
                                is_some: false,
                                inner_type,
                                value: None,
                            },
                            true,
                        )
                    } else {
                        let (inner_val, _) = self.decode_value(schema, *inner, &[v0], d);
                        (
                            InspectedValue::Option {
                                is_some: true,
                                inner_type,
                                value: Some(Box::new(inner_val)),
                            },
                            true,
                        )
                    }
                } else {
                    let is_some = v0.data != 0;
                    if !is_some {
                        (
                            InspectedValue::Option {
                                is_some: false,
                                inner_type,
                                value: None,
                            },
                            true,
                        )
                    } else {
                        let payload = slots.get(1..).unwrap_or(&[]);
                        let (inner_val, _) = self.decode_value(schema, *inner, payload, d);
                        (
                            InspectedValue::Option {
                                is_some: true,
                                inner_type,
                                value: Some(Box::new(inner_val)),
                            },
                            true,
                        )
                    }
                }
            }
            ReflectType::Result { ok, err, boxed, .. } => {
                let ok_type = schema.format_type_name(self.view, *ok);
                let err_type = schema.format_type_name(self.view, *err);
                if *boxed {
                    let is_ok = v0.is_ok();
                    let inner_raw = if is_ok { v0 } else { v0.unwrap_err() };
                    let target_ty = if is_ok { *ok } else { *err };
                    let (inner_val, _) = self.decode_value(schema, target_ty, &[inner_raw], d);
                    (
                        InspectedValue::Result {
                            is_ok,
                            ok_type,
                            err_type,
                            value: Box::new(inner_val),
                        },
                        true,
                    )
                } else {
                    let is_ok = v0.data == 0;
                    let payload = slots.get(1..).unwrap_or(&[]);
                    let target_ty = if is_ok { *ok } else { *err };
                    let (inner_val, _) = self.decode_value(schema, target_ty, payload, d);
                    (
                        InspectedValue::Result {
                            is_ok,
                            ok_type,
                            err_type,
                            value: Box::new(inner_val),
                        },
                        true,
                    )
                }
            }
            ReflectType::Array {
                elem,
                len,
                elem_slots,
            } => {
                let elem_type = schema.format_type_name(self.view, *elem);
                let stride = usize::from(*elem_slots);
                let count = (*len as usize).min(256);
                let mut elements = Vec::with_capacity(count);
                for i in 0..count {
                    let start = i.saturating_mul(stride);
                    let end = start.saturating_add(stride);
                    let slice = slots.get(start..end).unwrap_or(&[]);
                    let (val, _) = self.decode_value(schema, *elem, slice, d);
                    elements.push(val);
                }
                (
                    InspectedValue::Array {
                        elem_type,
                        elements,
                    },
                    true,
                )
            }
            ReflectType::Vec {
                elem, elem_slots, ..
            } => {
                let elem_type = schema.format_type_name(self.view, *elem);
                let elements = self.decode_vec_elements(schema, *elem, *elem_slots, v0, d);
                (
                    InspectedValue::Vec {
                        elem_type,
                        elements,
                    },
                    true,
                )
            }
            ReflectType::CowSlice { elem, elem_slots } => {
                let elem_type = schema.format_type_name(self.view, *elem);
                let is_owned = v0.data != 0;
                let elements = if is_owned {
                    let vec_val = slots.get(1).copied().unwrap_or(Val::UNIT);
                    self.decode_vec_elements(schema, *elem, *elem_slots, vec_val, d)
                } else {
                    let ref_val = slots.get(1).copied().unwrap_or(Val::UNIT);
                    let len = slots.get(2).copied().unwrap_or(Val::UNIT).data as usize;
                    self.decode_ref_slice_elements(schema, *elem, *elem_slots, ref_val, len, d)
                };
                (
                    InspectedValue::CowSlice {
                        elem_type,
                        is_owned,
                        elements,
                    },
                    true,
                )
            }
            ReflectType::Tuple { elems, .. } => {
                let mut elements = Vec::with_capacity(elems.len());
                for (i, &(e_ty, off)) in elems.iter().enumerate() {
                    let width = schema
                        .types
                        .get(usize::from(e_ty))
                        .map_or(0, ReflectType::slot_count);
                    let start = usize::from(off);
                    let end = start.saturating_add(usize::from(width));
                    let slice = slots.get(start..end).unwrap_or(&[]);
                    let (val, editable) = self.decode_value(schema, e_ty, slice, d);
                    elements.push(InspectedNamedValue {
                        name: format!("{i}"),
                        type_name: schema.format_type_name(self.view, e_ty),
                        editable,
                        value: val,
                    });
                }
                (InspectedValue::Tuple { elements }, true)
            }
            ReflectType::Struct {
                name_str, fields, ..
            } => {
                let type_name = String::from(self.view.get_str(*name_str).unwrap_or("Struct"));
                let mut out_fields = Vec::with_capacity(fields.len());
                for (i, f) in fields.iter().enumerate() {
                    let fname = if f.name_str == NO_REFLECT_STR {
                        format!("{i}")
                    } else {
                        String::from(self.view.get_str(f.name_str).unwrap_or("_"))
                    };
                    let width = schema
                        .types
                        .get(usize::from(f.ty))
                        .map_or(0, ReflectType::slot_count);
                    let start = usize::from(f.slot_offset);
                    let end = start.saturating_add(usize::from(width));
                    let slice = slots.get(start..end).unwrap_or(&[]);
                    let (val, editable) = self.decode_value(schema, f.ty, slice, d);
                    out_fields.push(InspectedNamedValue {
                        name: fname,
                        type_name: schema.format_type_name(self.view, f.ty),
                        editable,
                        value: val,
                    });
                }
                (
                    InspectedValue::Struct {
                        type_name,
                        fields: out_fields,
                    },
                    true,
                )
            }
            ReflectType::Enum {
                name_str,
                boxed,
                variants,
                ..
            } => {
                let type_name = String::from(self.view.get_str(*name_str).unwrap_or("Enum"));
                let variant_summaries: Vec<InspectedEnumVariant> = variants
                    .iter()
                    .map(|v| InspectedEnumVariant {
                        disc: v.disc,
                        name: String::from(self.view.get_str(v.name_str).unwrap_or("_")),
                        has_payload: !v.fields.is_empty(),
                    })
                    .collect();

                let (disc, boxed_payload) = if *boxed {
                    let disc = v0.enum_discriminant().unwrap_or(0);
                    let payload = v0.enum_unwrap_payload().ok();
                    (disc, payload)
                } else {
                    (v0.data, None)
                };

                let active = variants
                    .iter()
                    .find(|v| v.disc == disc)
                    .or_else(|| variants.first());
                let (variant_name, style, out_fields) = if let Some(v) = active {
                    let vname = String::from(self.view.get_str(v.name_str).unwrap_or("_"));
                    let mut out_fields = Vec::with_capacity(v.fields.len());
                    for (fi, f) in v.fields.iter().enumerate() {
                        let fname = if f.name_str == NO_REFLECT_STR {
                            format!("{fi}")
                        } else {
                            String::from(self.view.get_str(f.name_str).unwrap_or("_"))
                        };
                        let (val, editable) = if *boxed {
                            let p = boxed_payload.unwrap_or(Val::UNIT);
                            self.decode_value(schema, f.ty, &[p], d)
                        } else {
                            let width = schema
                                .types
                                .get(usize::from(f.ty))
                                .map_or(0, ReflectType::slot_count);
                            let start = usize::from(f.slot_offset);
                            let end = start.saturating_add(usize::from(width));
                            let slice = slots.get(start..end).unwrap_or(&[]);
                            self.decode_value(schema, f.ty, slice, d)
                        };
                        out_fields.push(InspectedNamedValue {
                            name: fname,
                            type_name: schema.format_type_name(self.view, f.ty),
                            editable,
                            value: val,
                        });
                    }
                    (vname, v.style, out_fields)
                } else {
                    (
                        format!("Variant({disc})"),
                        ReflectVariantStyle::Unit,
                        Vec::new(),
                    )
                };

                (
                    InspectedValue::Enum {
                        type_name,
                        disc,
                        variant_name,
                        style,
                        variants: variant_summaries,
                        fields: out_fields,
                    },
                    !variants.is_empty(),
                )
            }
            ReflectType::Opaque { name_str, .. } => {
                let type_name = String::from(self.view.get_str(*name_str).unwrap_or("Opaque"));
                if type_name == "TextDocument"
                    && let Some(doc_val) = self.read_text_document(v0)
                {
                    return doc_val;
                }
                let summary = match v0.tag_enum() {
                    Some(ValTag::Handle) => format!("{type_name} @{}", v0.data),
                    _ => type_name.clone(),
                };
                (InspectedValue::Opaque { type_name, summary }, false)
            }
        }
    }

    fn read_str_val(&self, v: Val) -> String {
        match v.tag_enum() {
            Some(ValTag::ConstStr) => String::from(self.view.get_str(v.flags).unwrap_or("")),
            Some(ValTag::Handle) if v.aux == HandleKind::StringSlot as u8 => {
                String::from(self.rt.read_string_slot(v.data).unwrap_or(""))
            }
            _ => String::new(),
        }
    }

    fn read_text_document(&self, v: Val) -> Option<(InspectedValue, bool)> {
        let rc = self.rt.native_value(self.module_id, v)?;
        if let Some(handle) = rc.downcast_ref::<TextDocumentHandle>() {
            let text = handle.read(|s| String::from(s));
            let len = handle.len();
            let capacity = handle.capacity();
            return Some((
                InspectedValue::TextDocument {
                    text,
                    len,
                    capacity,
                },
                true,
            ));
        }
        if let Some(doc) = rc.downcast_ref::<TextDocument>() {
            let text = doc.read(|s| String::from(s));
            let len = doc.len();
            let capacity = doc.capacity();
            return Some((
                InspectedValue::TextDocument {
                    text,
                    len,
                    capacity,
                },
                false,
            ));
        }
        None
    }

    fn decode_vec_elements(
        &self,
        schema: &ModelTypesSchema,
        elem_ty: u16,
        elem_slots: u16,
        vec_val: Val,
        depth: usize,
    ) -> Vec<InspectedValue> {
        let Some(raw) = self.rt.heap.elements(self.module_id, vec_val) else {
            return Vec::new();
        };
        let stride = usize::from(elem_slots);
        if stride == 0 {
            let len = self
                .rt
                .heap
                .shape(self.module_id, vec_val)
                .map_or(0, |(l, _, _)| l as usize)
                .min(256);
            let mut out = Vec::with_capacity(len);
            for _ in 0..len {
                let (v, _) = self.decode_value(schema, elem_ty, &[], depth);
                out.push(v);
            }
            return out;
        }
        let count = (raw.len() / stride).min(256);
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let slice = &raw[i * stride..(i + 1) * stride];
            let (v, _) = self.decode_value(schema, elem_ty, slice, depth);
            out.push(v);
        }
        out
    }

    fn decode_ref_slice_elements(
        &self,
        schema: &ModelTypesSchema,
        elem_ty: u16,
        elem_slots: u16,
        ref_val: Val,
        len: usize,
        depth: usize,
    ) -> Vec<InspectedValue> {
        let count = len.min(256);
        let stride = u32::from(elem_slots);
        let Some((region, key, base_off)) = ref_val.as_reference() else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(count);
        let mut buf = Vec::with_capacity(usize::from(elem_slots));
        for i in 0..count {
            buf.clear();
            let Some(elem_base) = (i as u32)
                .checked_mul(stride)
                .and_then(|d| base_off.checked_add(d))
            else {
                break;
            };
            let mut ok = true;
            for j in 0..stride {
                let slot = elem_base.saturating_add(j);
                let val = match region {
                    RefRegion::Const => self.view.const_data_slot(slot),
                    RefRegion::Heap => self.rt.heap.read(self.module_id, key, slot),
                    _ => None,
                };
                if let Some(val) = val {
                    buf.push(val);
                } else {
                    ok = false;
                    break;
                }
            }
            if !ok {
                break;
            }
            let (v, _) = self.decode_value(schema, elem_ty, &buf, depth);
            out.push(v);
        }
        out
    }

    fn decode_collection_key(
        &self,
        key_parts: &[u8],
        key_ty_id: Option<u16>,
        bytes: &[u8],
    ) -> (InspectedValue, String) {
        let mut decoded_slots = Vec::with_capacity(key_parts.len());
        let mut string_overrides: Vec<(usize, String)> = Vec::new();
        if decode_raw_key_parts(key_parts, bytes, &mut decoded_slots, &mut string_overrides)
            && let (Some(schema), Some(ty_id)) = (self.reflect, key_ty_id)
        {
            let val =
                self.decode_key_with_schema(schema, ty_id, &decoded_slots, &string_overrides, 0, 0);
            let label = format_key_label(&val);
            return (val, label);
        }

        // Stripped-reflection fallback: decode directly from KeyPart sequence.
        if decoded_slots.len() == 1 {
            if let Some((_, s)) = string_overrides.into_iter().next() {
                let label = format!("{s:?}");
                return (InspectedValue::String(s), label);
            }
            let (_, val, _) = decode_raw_val(self.rt, self.module_id, self.view, decoded_slots[0]);
            let label = format_key_label(&val);
            return (val, label);
        }
        let mut elems = Vec::with_capacity(decoded_slots.len());
        for (idx, v) in decoded_slots.into_iter().enumerate() {
            let val = if let Some((_, s)) = string_overrides.iter().find(|(si, _)| *si == idx) {
                InspectedValue::String(s.clone())
            } else {
                decode_raw_val(self.rt, self.module_id, self.view, v).1
            };
            elems.push(InspectedNamedValue {
                name: format!("{idx}"),
                type_name: String::from("_"),
                editable: false,
                value: val,
            });
        }
        let tuple = InspectedValue::Tuple { elements: elems };
        let label = format_key_label(&tuple);
        (tuple, label)
    }

    fn decode_key_with_schema(
        &self,
        schema: &ModelTypesSchema,
        ty_id: u16,
        slots: &[Val],
        strings: &[(usize, String)],
        base_slot: usize,
        depth: usize,
    ) -> InspectedValue {
        if depth > MAX_REFLECT_DEPTH {
            return InspectedValue::Unit;
        }
        let Some(ty) = schema.types.get(usize::from(ty_id)) else {
            return InspectedValue::Unit;
        };
        match ty {
            ReflectType::String | ReflectType::StaticStr => {
                let text = strings
                    .iter()
                    .find(|(idx, _)| *idx == base_slot)
                    .map(|(_, s)| s.clone())
                    .unwrap_or_default();
                InspectedValue::String(text)
            }
            ReflectType::Tuple { elems, .. } => {
                let mut elements = Vec::with_capacity(elems.len());
                for (i, &(e_ty, off)) in elems.iter().enumerate() {
                    let val = self.decode_key_with_schema(
                        schema,
                        e_ty,
                        slots,
                        strings,
                        base_slot + usize::from(off),
                        depth + 1,
                    );
                    elements.push(InspectedNamedValue {
                        name: format!("{i}"),
                        type_name: schema.format_type_name(self.view, e_ty),
                        editable: false,
                        value: val,
                    });
                }
                InspectedValue::Tuple { elements }
            }
            ReflectType::Struct {
                name_str, fields, ..
            } => {
                let type_name = String::from(self.view.get_str(*name_str).unwrap_or("Struct"));
                let mut out_fields = Vec::with_capacity(fields.len());
                for (i, f) in fields.iter().enumerate() {
                    let fname = if f.name_str == NO_REFLECT_STR {
                        format!("{i}")
                    } else {
                        String::from(self.view.get_str(f.name_str).unwrap_or("_"))
                    };
                    let val = self.decode_key_with_schema(
                        schema,
                        f.ty,
                        slots,
                        strings,
                        base_slot + usize::from(f.slot_offset),
                        depth + 1,
                    );
                    out_fields.push(InspectedNamedValue {
                        name: fname,
                        type_name: schema.format_type_name(self.view, f.ty),
                        editable: false,
                        value: val,
                    });
                }
                InspectedValue::Struct {
                    type_name,
                    fields: out_fields,
                }
            }
            _ => {
                let width = usize::from(ty.slot_count());
                let slice = slots
                    .get(base_slot..base_slot.saturating_add(width))
                    .unwrap_or(&[]);
                self.decode_value(schema, ty_id, slice, depth + 1).0
            }
        }
    }
}

/// Decode a single VM [`Val`] without `SectionKind::ModelTypes` reflection
/// (used for `--strip-reflection` fallback and ECS entity component inspection).
pub fn decode_raw_val(
    rt: &VmRuntime,
    module_id: ModuleId,
    view: &ModuleView<'_>,
    v: Val,
) -> (String, InspectedValue, bool) {
    match v.tag_enum() {
        Some(ValTag::Unit) => (String::from("()"), InspectedValue::Unit, false),
        Some(ValTag::Bool) => (
            String::from("bool"),
            InspectedValue::Bool(v.data != 0),
            true,
        ),
        Some(ValTag::I32) => (
            String::from("i32"),
            InspectedValue::Signed {
                width: IntWidth::I32,
                value: i64::from(v.data as i32),
            },
            true,
        ),
        Some(ValTag::U32) => (
            String::from("u32"),
            InspectedValue::Unsigned {
                width: IntWidth::U32,
                value: u64::from(v.data),
            },
            true,
        ),
        Some(ValTag::F32) => {
            let f = f32::from_bits(v.data);
            (
                String::from("f32"),
                InspectedValue::Float {
                    width: FloatWidth::F32,
                    bits: f64::from(f).to_bits(),
                    formatted: format_f32(f),
                },
                true,
            )
        }
        Some(ValTag::Fixed) => {
            let raw_bits = v.data as i32;
            let fx = Fixed::from_bits(raw_bits);
            (
                String::from("Fixed"),
                InspectedValue::Fixed {
                    raw_bits,
                    formatted: format!("{fx}"),
                },
                true,
            )
        }
        Some(ValTag::Color) => {
            let [r, g, b, a] = v.data.to_le_bytes();
            (
                String::from("Color"),
                InspectedValue::Color { r, g, b, a },
                true,
            )
        }
        Some(ValTag::BuiltinColorToken | ValTag::CustomColorToken) => {
            let (val, editable) = decode_1slot_color_token(view, v);
            (String::from("ColorToken"), val, editable)
        }
        Some(ValTag::Dimension) => {
            let (val, editable) = decode_1slot_dimension(v);
            (String::from("Dimension"), val, editable)
        }
        Some(ValTag::ConstStr) => {
            let s = String::from(view.get_str(v.flags).unwrap_or(""));
            (String::from("str"), InspectedValue::StaticStr(s), false)
        }
        Some(ValTag::Handle) if v.aux == HandleKind::StringSlot as u8 => {
            let s = String::from(rt.read_string_slot(v.data).unwrap_or(""));
            (String::from("String"), InspectedValue::String(s), true)
        }
        Some(ValTag::Handle) if v.aux == HandleKind::Opaque as u8 => {
            if let Some(rc) = rt.native_value(module_id, v)
                && let Some(handle) = rc.downcast_ref::<TextDocumentHandle>()
            {
                return (
                    String::from("TextDocument"),
                    InspectedValue::TextDocument {
                        text: handle.read(|s| String::from(s)),
                        len: handle.len(),
                        capacity: handle.capacity(),
                    },
                    true,
                );
            }
            (
                String::from("Opaque"),
                InspectedValue::Opaque {
                    type_name: String::from("Opaque"),
                    summary: format!("Opaque @{}", v.data),
                },
                false,
            )
        }
        Some(ValTag::Handle) => (
            String::from("Handle"),
            InspectedValue::Opaque {
                type_name: String::from("Handle"),
                summary: format!("Handle({}) @{}", v.aux, v.data),
            },
            false,
        ),
        Some(ValTag::Enum) => (
            String::from("enum"),
            InspectedValue::Enum {
                type_name: String::from("enum"),
                disc: v.data,
                variant_name: format!("Variant({})", v.data),
                style: ReflectVariantStyle::Unit,
                variants: Vec::new(),
                fields: Vec::new(),
            },
            false,
        ),
        Some(ValTag::EnumPayload) => {
            let inner = v.enum_unwrap_payload().unwrap_or(Val::UNIT);
            let (inner_ty, inner_val, _) = decode_raw_val(rt, module_id, view, inner);
            (
                String::from("enum"),
                InspectedValue::Enum {
                    type_name: String::from("enum"),
                    disc: u32::from(v.flags),
                    variant_name: format!("Variant({})", v.flags),
                    style: ReflectVariantStyle::Tuple,
                    variants: Vec::new(),
                    fields: alloc::vec![InspectedNamedValue {
                        name: String::from("0"),
                        type_name: inner_ty,
                        editable: false,
                        value: inner_val,
                    }],
                },
                false,
            )
        }
        Some(ValTag::None) => (
            String::from("Option"),
            InspectedValue::Option {
                is_some: false,
                inner_type: String::from("_"),
                value: None,
            },
            false,
        ),
        Some(ValTag::Entity) => {
            let raw = (u64::from(v.flags) << 32) | u64::from(v.data);
            (
                String::from("Entity"),
                InspectedValue::Entity {
                    raw,
                    formatted: format!("Entity({}:{})", v.data, v.flags),
                },
                false,
            )
        }
        Some(ValTag::Vec) => {
            let len = rt
                .heap
                .shape(module_id, v)
                .map_or(0, |(l, _, _)| l as usize);
            (
                String::from("Vec"),
                InspectedValue::Opaque {
                    type_name: String::from("Vec"),
                    summary: format!("Vec(len={len})"),
                },
                false,
            )
        }
        _ => (
            String::from("Val"),
            InspectedValue::Opaque {
                type_name: String::from("Val"),
                summary: format!("0x{:x}", v.data),
            },
            false,
        ),
    }
}

fn decode_1slot_color_token(view: &ModuleView<'_>, v: Val) -> (InspectedValue, bool) {
    if v.tag_enum() == Some(ValTag::CustomColorToken) {
        let name = view
            .get_str(v.flags)
            .map(|s| format!("Custom({s:?})"))
            .unwrap_or_else(|| String::from("Custom"));
        return (
            InspectedValue::ColorToken {
                disc: 14,
                name,
                custom_key: None,
            },
            false,
        );
    }
    let disc = u32::from(v.aux);
    let name = mirui_schema::color::ColorTokenId::from_u16(v.aux as u16)
        .and_then(mirui_schema::color::color_token_by_id)
        .unwrap_or("Primary");
    (
        InspectedValue::ColorToken {
            disc,
            name: String::from(name),
            custom_key: None,
        },
        true,
    )
}

fn decode_1slot_dimension(v: Val) -> (InspectedValue, bool) {
    let raw_bits = v.data as i32;
    let (kind, formatted) = match v.aux {
        x if x == DimKind::Px as u8 => (
            DimensionKind::Px,
            format!("{}px", Fixed::from_bits(raw_bits)),
        ),
        x if x == DimKind::Percent as u8 => (
            DimensionKind::Percent,
            format!("{}%", Fixed::from_bits(raw_bits)),
        ),
        x if x == DimKind::Content as u8 => (DimensionKind::Content, String::from("Content")),
        _ => (DimensionKind::Auto, String::from("Auto")),
    };
    (
        InspectedValue::Dimension {
            kind,
            raw_bits: if matches!(kind, DimensionKind::Px | DimensionKind::Percent) {
                raw_bits
            } else {
                0
            },
            formatted,
        },
        true,
    )
}

fn decode_raw_key_parts(
    key_parts: &[u8],
    bytes: &[u8],
    out: &mut Vec<Val>,
    strings: &mut Vec<(usize, String)>,
) -> bool {
    let single = key_parts.len() == 1;
    let mut pos = 0usize;
    for &part_byte in key_parts {
        let Some(part) = KeyPart::from_u8(part_byte) else {
            return false;
        };
        match part {
            KeyPart::Bool => {
                let Some(&b) = bytes.get(pos) else {
                    return false;
                };
                out.push(Val::bool(b != 0));
                pos += 1;
            }
            KeyPart::I8 => {
                let Some(&b) = bytes.get(pos) else {
                    return false;
                };
                out.push(Val::i32(i32::from((b ^ 0x80) as i8)));
                pos += 1;
            }
            KeyPart::I16 => {
                let Some(s) = bytes.get(pos..pos + 2) else {
                    return false;
                };
                let v = (u16::from_be_bytes([s[0], s[1]]) ^ 0x8000) as i16;
                out.push(Val::i32(i32::from(v)));
                pos += 2;
            }
            KeyPart::I32 | KeyPart::Isize => {
                let Some(s) = bytes.get(pos..pos + 4) else {
                    return false;
                };
                let v = (u32::from_be_bytes([s[0], s[1], s[2], s[3]]) ^ 0x8000_0000) as i32;
                out.push(Val::i32(v));
                pos += 4;
            }
            KeyPart::Fixed => {
                let Some(s) = bytes.get(pos..pos + 4) else {
                    return false;
                };
                let bits = (u32::from_be_bytes([s[0], s[1], s[2], s[3]]) ^ 0x8000_0000) as i32;
                out.push(Val::fixed(Fixed::from_bits(bits)));
                pos += 4;
            }
            KeyPart::I64 => {
                let Some(s) = bytes.get(pos..pos + 8) else {
                    return false;
                };
                let bits = u64::from_be_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])
                    ^ 0x8000_0000_0000_0000;
                out.push(Val::word(bits as u32));
                out.push(Val::word((bits >> 32) as u32));
                pos += 8;
            }
            KeyPart::U8 => {
                let Some(&b) = bytes.get(pos) else {
                    return false;
                };
                out.push(Val::u32(u32::from(b)));
                pos += 1;
            }
            KeyPart::U16 => {
                let Some(s) = bytes.get(pos..pos + 2) else {
                    return false;
                };
                out.push(Val::u32(u32::from(u16::from_be_bytes([s[0], s[1]]))));
                pos += 2;
            }
            KeyPart::U32 | KeyPart::Usize | KeyPart::Enum | KeyPart::Char => {
                let Some(s) = bytes.get(pos..pos + 4) else {
                    return false;
                };
                out.push(Val::u32(u32::from_be_bytes([s[0], s[1], s[2], s[3]])));
                pos += 4;
            }
            KeyPart::U64 => {
                let Some(s) = bytes.get(pos..pos + 8) else {
                    return false;
                };
                let bits = u64::from_be_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]);
                out.push(Val::word(bits as u32));
                out.push(Val::word((bits >> 32) as u32));
                pos += 8;
            }
            KeyPart::String => {
                let slot_idx = out.len();
                if single {
                    let Ok(s) = core::str::from_utf8(bytes.get(pos..).unwrap_or(&[])) else {
                        return false;
                    };
                    pos = bytes.len();
                    strings.push((slot_idx, String::from(s)));
                } else {
                    let mut raw = Vec::new();
                    loop {
                        let Some(&b) = bytes.get(pos) else {
                            return false;
                        };
                        pos += 1;
                        if b == 0 {
                            let Some(&next) = bytes.get(pos) else {
                                return false;
                            };
                            pos += 1;
                            if next == 0 {
                                break;
                            } else if next == 0xFF {
                                raw.push(0);
                            } else {
                                return false;
                            }
                        } else {
                            raw.push(b);
                        }
                    }
                    let Ok(s) = String::from_utf8(raw) else {
                        return false;
                    };
                    strings.push((slot_idx, s));
                }
                out.push(Val::UNIT);
            }
        }
    }
    pos == bytes.len()
}

fn format_key_parts_type(key_parts: &[u8]) -> String {
    let part_name = |b: u8| match KeyPart::from_u8(b) {
        Some(KeyPart::Bool) => "bool",
        Some(KeyPart::I8) => "i8",
        Some(KeyPart::I16) => "i16",
        Some(KeyPart::I32) => "i32",
        Some(KeyPart::I64) => "i64",
        Some(KeyPart::Isize) => "isize",
        Some(KeyPart::U8) => "u8",
        Some(KeyPart::U16) => "u16",
        Some(KeyPart::U32) => "u32",
        Some(KeyPart::U64) => "u64",
        Some(KeyPart::Usize) => "usize",
        Some(KeyPart::Char) => "char",
        Some(KeyPart::Fixed) => "Fixed",
        Some(KeyPart::String) => "String",
        Some(KeyPart::Enum) => "enum",
        None => "_",
    };
    if key_parts.len() == 1 {
        return String::from(part_name(key_parts[0]));
    }
    let mut out = String::from("(");
    for (i, &b) in key_parts.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(part_name(b));
    }
    out.push(')');
    out
}

pub(crate) fn format_key_label(val: &InspectedValue) -> String {
    match val {
        InspectedValue::Bool(b) => format!("{b}"),
        InspectedValue::Char(c) => format!("{c:?}"),
        InspectedValue::Signed { value, .. } => format!("{value}"),
        InspectedValue::Unsigned { value, .. } => format!("{value}"),
        InspectedValue::Fixed { formatted, .. } => formatted.clone(),
        InspectedValue::String(s) | InspectedValue::StaticStr(s) => format!("{s:?}"),
        InspectedValue::Enum { variant_name, .. } => variant_name.clone(),
        InspectedValue::Tuple { elements } => {
            let mut out = String::from("(");
            for (i, e) in elements.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&format_key_label(&e.value));
            }
            out.push(')');
            out
        }
        InspectedValue::Struct { type_name, fields } => {
            let mut out = format!("{type_name} {{ ");
            for (i, f) in fields.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&f.name);
                out.push_str(": ");
                out.push_str(&format_key_label(&f.value));
            }
            out.push_str(" }");
            out
        }
        _ => String::from("_"),
    }
}

fn format_f32(v: f32) -> String {
    if v.is_finite() && v == (v as i64 as f32) && v.abs() < 1e9 {
        format!("{v:.1}")
    } else {
        format!("{v}")
    }
}

fn format_f64(v: f64) -> String {
    if v.is_finite() && v == (v as i64 as f64) && v.abs() < 1e12 {
        format!("{v:.1}")
    } else {
        format!("{v}")
    }
}
