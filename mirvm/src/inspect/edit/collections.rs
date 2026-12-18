//! Reactive `ModelList`, `ModelMap`, and `ModelSet` collection mutations
//! (push default, insert keyed entry, remove by index/key, clear) with key encoding.

use alloc::format;
use alloc::rc::Rc;
use alloc::vec::Vec;

use mirui::core::model::{DynModel, DynRoot};
use mirui::ecs::World;
use mirui::types::Fixed;

use super::defaults::{ItemSynthCx, synthesize_item_tree_defaults};
use super::{bad_field, trap_err};
use crate::error::VmError;
use crate::format::{KeyPart, ModelChildKind, ModelSchema, ModuleView};
use crate::inspect::types::ModelEditTarget;
use crate::lang::model_collection::{map_entries_of, set_keys_of};
use crate::lang::model_list::{
    CollectionSeed, alloc_item, assign_item, item_node, note_dropped, slot_of_value, slots_needed,
};
use crate::model::ModelSlotId;
use crate::reflect::ModelTypesSchema;
use crate::runtime::{ModuleId, VmRuntime};

pub(super) fn collection_push_default(
    world: &mut World,
    module_id: ModuleId,
    target: &ModelEditTarget,
    child_idx: u16,
    explicit_key: Option<&str>,
) -> Result<bool, VmError> {
    enum PreparedCollectionInsert {
        List {
            owner_model: Rc<DynModel>,
            item_slot: ModelSlotId,
            root: DynRoot,
        },
        Map {
            owner_model: Rc<DynModel>,
            raw_key: Vec<u8>,
            item_slot: ModelSlotId,
            root: DynRoot,
        },
        Set {
            owner_model: Rc<DynModel>,
            raw_key: Vec<u8>,
        },
    }

    let prepared = VmRuntime::with_runtime_checked(world, |rt, world| {
        let loaded = rt.get_module(module_id).ok_or(VmError::ModuleNotFound)?;
        let module_clone = loaded.module.clone();
        let view = module_clone.view().ok_or(VmError::ModuleNotFound)?;
        let reflect = ModelTypesSchema::decode(view.model_types_bytes());

        let (owner_model, model_idx) = {
            let slot = rt
                .get_model_slot(target.slot)
                .ok_or(VmError::ModelSlotNotFound)?;
            if slot.owner_module != Some(module_id) || slot.item_only {
                return Err(VmError::ModelSlotNotFound);
            }
            if let Some(expected_gen) = target.generation
                && slot.generation != expected_gen
            {
                return Err(VmError::ModelSlotNotFound);
            }
            let om = slot.model.clone().ok_or(VmError::ModelSlotNotFound)?;
            (om, slot.model_idx)
        };

        let model_view = view
            .iter_models()
            .nth(usize::from(model_idx))
            .flatten()
            .ok_or(bad_field(0))?;
        let entry = model_view.get_child(child_idx).ok_or(bad_field(0))?;
        let (kind, item_model_idx) = ModelSchema::child_kind(entry);

        match kind {
            ModelChildKind::Model => Err(VmError::TypeMismatch),
            ModelChildKind::List => {
                let (item_slot, root) = alloc_default_item_root(
                    rt,
                    world,
                    module_id,
                    &view,
                    reflect.as_ref(),
                    item_model_idx,
                )?;
                Ok(PreparedCollectionInsert::List {
                    owner_model,
                    item_slot,
                    root,
                })
            }
            ModelChildKind::Map => {
                let key_parts = view
                    .iter_model_collections()
                    .flatten()
                    .find(|c| c.model == model_idx && c.child == child_idx)
                    .map(|c| c.key_parts)
                    .ok_or(bad_field(0))?;
                let existing: Vec<Vec<u8>> = map_entries_of(rt, target.slot, child_idx)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(k, _)| k)
                    .collect();
                let raw_key = build_collection_key(key_parts, explicit_key, &existing)?;
                let (item_slot, root) = alloc_default_item_root(
                    rt,
                    world,
                    module_id,
                    &view,
                    reflect.as_ref(),
                    item_model_idx,
                )?;
                Ok(PreparedCollectionInsert::Map {
                    owner_model,
                    raw_key,
                    item_slot,
                    root,
                })
            }
            ModelChildKind::Set => {
                let key_parts = view
                    .iter_model_collections()
                    .flatten()
                    .find(|c| c.model == model_idx && c.child == child_idx)
                    .map(|c| c.key_parts)
                    .ok_or(bad_field(0))?;
                let existing = set_keys_of(rt, target.slot, child_idx).unwrap_or_default();
                let raw_key = build_collection_key(key_parts, explicit_key, &existing)?;
                Ok(PreparedCollectionInsert::Set {
                    owner_model,
                    raw_key,
                })
            }
        }
    })?;

    match prepared {
        PreparedCollectionInsert::List {
            owner_model,
            item_slot,
            root,
        } => {
            let added = mirui::__macro_support::with_world_scope(world, || {
                let Some(handle) = owner_model.list(child_idx) else {
                    return Err((None, root));
                };
                if handle.len() == handle.capacity() && handle.reserve(1).is_err() {
                    return Err((None, root));
                }
                handle
                    .try_push(root)
                    .map_err(|(e, rejected)| (Some(e), rejected))
            });
            match added {
                Ok(item_id) => {
                    VmRuntime::with_runtime_checked(world, |rt, _| {
                        assign_item(rt, item_slot, owner_model.item(child_idx, item_id));
                        Ok(())
                    })?;
                    Ok(true)
                }
                Err((_, rejected)) => {
                    release_rejected_root(world, rejected)?;
                    Err(VmError::ResourceLimitExceeded)
                }
            }
        }
        PreparedCollectionInsert::Map {
            owner_model,
            raw_key,
            item_slot,
            root,
        } => {
            let added = mirui::__macro_support::with_world_scope(world, || {
                let Some(handle) = owner_model.map(child_idx) else {
                    return Err((None, root));
                };
                if handle.len() == handle.capacity() && handle.reserve(1).is_err() {
                    return Err((None, root));
                }
                handle
                    .try_insert(raw_key, root)
                    .map_err(|(e, _, rejected)| (Some(e), rejected))
            });
            match added {
                Ok((item_id, replaced)) => {
                    let mut dropped = Vec::new();
                    if let Some(old) = replaced {
                        note_dropped(&old, &mut dropped);
                        drop(old);
                    }
                    VmRuntime::with_runtime_checked(world, |rt, _| {
                        for s in dropped {
                            rt.release_item_slot(s);
                        }
                        assign_item(rt, item_slot, owner_model.map_item(child_idx, item_id));
                        Ok(())
                    })?;
                    Ok(true)
                }
                Err((_, rejected)) => {
                    release_rejected_root(world, rejected)?;
                    Err(VmError::ResourceLimitExceeded)
                }
            }
        }
        PreparedCollectionInsert::Set {
            owner_model,
            raw_key,
        } => {
            let inserted = mirui::__macro_support::with_world_scope(world, || {
                let handle = owner_model.set(child_idx).ok_or(bad_field(0))?;
                if handle.contains(&raw_key) {
                    return Ok(false);
                }
                if handle.len() == handle.capacity() {
                    handle
                        .reserve(1)
                        .map_err(|_| VmError::ResourceLimitExceeded)?;
                }
                handle
                    .try_insert(raw_key)
                    .map_err(|_| VmError::ResourceLimitExceeded)
            })?;
            Ok(inserted)
        }
    }
}

fn alloc_default_item_root(
    rt: &mut VmRuntime,
    world: &mut World,
    module_id: ModuleId,
    view: &ModuleView<'_>,
    reflect: Option<&ModelTypesSchema>,
    item_model_idx: u16,
) -> Result<(ModelSlotId, DynRoot), VmError> {
    let needed = slots_needed(view, item_model_idx, 0).map_err(|t| trap_err(module_id, t))?;
    if !rt.can_alloc_item_slots(needed) {
        return Err(VmError::ResourceLimitExceeded);
    }
    let mut default_vals = Vec::new();
    let mut synth_cx = ItemSynthCx {
        rt,
        world,
        module_id,
        view,
        schema: reflect,
    };
    if let Err(e) =
        synthesize_item_tree_defaults(&mut synth_cx, item_model_idx, &mut default_vals, 0)
    {
        for v in default_vals {
            rt.drop_value(module_id, v);
        }
        return Err(e);
    }
    let mut made = Vec::new();
    let mut slice = Some(default_vals.as_slice());
    let item_slot = match alloc_item(rt, module_id, view, item_model_idx, &mut slice, &mut made) {
        Ok(s) => s,
        Err(trap) => {
            for s in made {
                rt.release_item_slot(s);
            }
            return Err(trap_err(module_id, trap));
        }
    };
    let Some(node) = item_node(rt, item_slot, &CollectionSeed::empty()) else {
        for s in made {
            rt.release_item_slot(s);
        }
        return Err(VmError::ResourceLimitExceeded);
    };
    Ok((item_slot, DynRoot::new(node)))
}

fn release_rejected_root(world: &mut World, rejected: DynRoot) -> Result<(), VmError> {
    let mut dropped = Vec::new();
    note_dropped(&rejected, &mut dropped);
    drop(rejected);
    VmRuntime::with_runtime_checked(world, |rt, _| {
        for s in dropped {
            rt.release_item_slot(s);
        }
        Ok(())
    })
}

pub(super) fn collection_remove_index(
    world: &mut World,
    module_id: ModuleId,
    target: &ModelEditTarget,
    child_idx: u16,
    index: u32,
) -> Result<bool, VmError> {
    let owner_model =
        resolve_owner_dyn_model(world, module_id, target, child_idx, &[ModelChildKind::List])?;
    let mut dropped = Vec::new();
    let removed = mirui::__macro_support::with_world_scope(world, || {
        let item_id = owner_model.read(|root| {
            owner_model
                .locate(root)?
                .list(child_idx)?
                .entries()
                .nth(index as usize)
                .map(|(id, _)| id)
        })?;
        let handle = owner_model.list(child_idx)?;
        let item = handle.remove(item_id).ok()??;
        note_dropped(&item, &mut dropped);
        drop(item);
        Some(())
    });
    if !dropped.is_empty() {
        VmRuntime::with_runtime_checked(world, |rt, _| {
            for s in dropped {
                rt.release_item_slot(s);
            }
            Ok(())
        })?;
    }
    Ok(removed.is_some())
}

pub(super) fn collection_remove_key(
    world: &mut World,
    module_id: ModuleId,
    target: &ModelEditTarget,
    child_idx: u16,
    raw_key: &[u8],
) -> Result<bool, VmError> {
    let (owner_model, kind) =
        resolve_owner_dyn_model_with_kind(world, module_id, target, child_idx)?;
    match kind {
        ModelChildKind::Map => {
            let mut dropped = Vec::new();
            let removed = mirui::__macro_support::with_world_scope(world, || {
                let handle = owner_model.map(child_idx)?;
                let item = handle.remove(raw_key).ok()??;
                note_dropped(&item, &mut dropped);
                drop(item);
                Some(())
            });
            if !dropped.is_empty() {
                VmRuntime::with_runtime_checked(world, |rt, _| {
                    for s in dropped {
                        rt.release_item_slot(s);
                    }
                    Ok(())
                })?;
            }
            Ok(removed.is_some())
        }
        ModelChildKind::Set => {
            let removed = mirui::__macro_support::with_world_scope(world, || {
                owner_model
                    .set(child_idx)
                    .map(|handle| handle.remove(raw_key))
            })
            .unwrap_or(false);
            Ok(removed)
        }
        _ => Err(VmError::TypeMismatch),
    }
}

pub(super) fn collection_clear(
    world: &mut World,
    module_id: ModuleId,
    target: &ModelEditTarget,
    child_idx: u16,
) -> Result<bool, VmError> {
    let (owner_model, kind) =
        resolve_owner_dyn_model_with_kind(world, module_id, target, child_idx)?;
    let mut dropped = Vec::new();
    let changed = mirui::__macro_support::with_world_scope(world, || match kind {
        ModelChildKind::List => {
            owner_model.read(|root| {
                if let Some(list) = owner_model.locate(root).and_then(|v| v.list(child_idx)) {
                    for item in list.iter() {
                        if slot_of_value(item).is_some() {
                            note_dropped(item, &mut dropped);
                        }
                    }
                }
            });
            if dropped.is_empty() {
                return false;
            }
            owner_model
                .list(child_idx)
                .is_some_and(|h| h.clear().is_ok())
        }
        ModelChildKind::Map => {
            owner_model.read(|root| {
                if let Some(map) = owner_model.locate(root).and_then(|v| v.map(child_idx)) {
                    for item in map.values() {
                        note_dropped(item, &mut dropped);
                    }
                }
            });
            if dropped.is_empty() {
                return false;
            }
            owner_model
                .map(child_idx)
                .is_some_and(|h| h.clear().is_ok())
        }
        ModelChildKind::Set => {
            let non_empty = owner_model
                .read(|root| {
                    owner_model
                        .locate(root)
                        .and_then(|v| v.set(child_idx))
                        .map(|s| !s.is_empty())
                })
                .unwrap_or(false);
            if !non_empty {
                return false;
            }
            if let Some(handle) = owner_model.set(child_idx) {
                handle.clear();
                true
            } else {
                false
            }
        }
        ModelChildKind::Model => false,
    });
    if changed && !dropped.is_empty() {
        VmRuntime::with_runtime_checked(world, |rt, _| {
            for s in dropped {
                rt.release_item_slot(s);
            }
            Ok(())
        })?;
    }
    Ok(changed)
}

fn resolve_owner_dyn_model(
    world: &mut World,
    module_id: ModuleId,
    target: &ModelEditTarget,
    child_idx: u16,
    allowed: &[ModelChildKind],
) -> Result<Rc<DynModel>, VmError> {
    let (om, kind) = resolve_owner_dyn_model_with_kind(world, module_id, target, child_idx)?;
    if allowed.contains(&kind) {
        Ok(om)
    } else {
        Err(VmError::TypeMismatch)
    }
}

fn resolve_owner_dyn_model_with_kind(
    world: &mut World,
    module_id: ModuleId,
    target: &ModelEditTarget,
    child_idx: u16,
) -> Result<(Rc<DynModel>, ModelChildKind), VmError> {
    VmRuntime::with_runtime_checked(world, |rt, _| {
        let loaded = rt.get_module(module_id).ok_or(VmError::ModuleNotFound)?;
        let view = loaded.module.view().ok_or(VmError::ModuleNotFound)?;
        let slot = rt
            .get_model_slot(target.slot)
            .ok_or(VmError::ModelSlotNotFound)?;
        if slot.owner_module != Some(module_id) || slot.item_only {
            return Err(VmError::ModelSlotNotFound);
        }
        if let Some(expected_gen) = target.generation
            && slot.generation != expected_gen
        {
            return Err(VmError::ModelSlotNotFound);
        }
        let om = slot.model.clone().ok_or(VmError::ModelSlotNotFound)?;
        let model_view = view
            .iter_models()
            .nth(usize::from(slot.model_idx))
            .flatten()
            .ok_or(bad_field(0))?;
        let entry = model_view.get_child(child_idx).ok_or(bad_field(0))?;
        let (kind, _) = ModelSchema::child_kind(entry);
        Ok((om, kind))
    })
}

fn build_collection_key(
    key_parts: &[u8],
    explicit: Option<&str>,
    existing: &[Vec<u8>],
) -> Result<Vec<u8>, VmError> {
    if let Some(text) = explicit
        && !text.is_empty()
    {
        return encode_explicit_key(key_parts, text);
    }
    let single = key_parts.len() == 1;
    for seq in 0u32..4096 {
        let mut candidate = Vec::new();
        let mut ok = true;
        for &part_byte in key_parts {
            let Some(part) = KeyPart::from_u8(part_byte) else {
                return Err(VmError::TypeMismatch);
            };
            if !append_candidate_key_part(part, single, seq, &mut candidate) {
                ok = false;
                break;
            }
        }
        if ok
            && !existing
                .iter()
                .any(|k| k.as_slice() == candidate.as_slice())
        {
            return Ok(candidate);
        }
    }
    Err(VmError::ResourceLimitExceeded)
}

fn encode_explicit_key(key_parts: &[u8], text: &str) -> Result<Vec<u8>, VmError> {
    let single = key_parts.len() == 1;
    if single {
        let part = KeyPart::from_u8(key_parts[0]).ok_or(VmError::TypeMismatch)?;
        let mut out = Vec::new();
        encode_single_key_token(part, true, text, &mut out)?;
        return Ok(out);
    }
    let trimmed = text
        .trim()
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(text.trim());
    let tokens: Vec<&str> = trimmed.split(',').map(str::trim).collect();
    if tokens.len() != key_parts.len() {
        return Err(VmError::TypeMismatch);
    }
    let mut out = Vec::new();
    for (&part_byte, tok) in key_parts.iter().zip(tokens) {
        let part = KeyPart::from_u8(part_byte).ok_or(VmError::TypeMismatch)?;
        encode_single_key_token(part, false, tok, &mut out)?;
    }
    Ok(out)
}

fn encode_single_key_token(
    part: KeyPart,
    single: bool,
    tok: &str,
    out: &mut Vec<u8>,
) -> Result<(), VmError> {
    match part {
        KeyPart::Bool => {
            let b = match tok {
                "true" | "1" => 1u8,
                "false" | "0" => 0u8,
                _ => return Err(VmError::TypeMismatch),
            };
            out.push(b);
        }
        KeyPart::I8 => {
            let v: i8 = tok.parse().map_err(|_| VmError::TypeMismatch)?;
            out.push((v as u8) ^ 0x80);
        }
        KeyPart::I16 => {
            let v: i16 = tok.parse().map_err(|_| VmError::TypeMismatch)?;
            out.extend_from_slice(&((v as u16) ^ 0x8000).to_be_bytes());
        }
        KeyPart::I32 | KeyPart::Isize => {
            let v: i32 = tok.parse().map_err(|_| VmError::TypeMismatch)?;
            out.extend_from_slice(&((v as u32) ^ 0x8000_0000).to_be_bytes());
        }
        KeyPart::I64 => {
            let v: i64 = tok.parse().map_err(|_| VmError::TypeMismatch)?;
            out.extend_from_slice(&((v as u64) ^ 0x8000_0000_0000_0000).to_be_bytes());
        }
        KeyPart::U8 => {
            let v: u8 = tok.parse().map_err(|_| VmError::TypeMismatch)?;
            out.push(v);
        }
        KeyPart::U16 => {
            let v: u16 = tok.parse().map_err(|_| VmError::TypeMismatch)?;
            out.extend_from_slice(&v.to_be_bytes());
        }
        KeyPart::U32 | KeyPart::Usize | KeyPart::Enum => {
            let v: u32 = tok.parse().map_err(|_| VmError::TypeMismatch)?;
            out.extend_from_slice(&v.to_be_bytes());
        }
        KeyPart::U64 => {
            let v: u64 = tok.parse().map_err(|_| VmError::TypeMismatch)?;
            out.extend_from_slice(&v.to_be_bytes());
        }
        KeyPart::Char => {
            let mut chars = tok.chars();
            let c = chars.next().ok_or(VmError::TypeMismatch)?;
            if chars.next().is_some() {
                return Err(VmError::TypeMismatch);
            }
            out.extend_from_slice(&(c as u32).to_be_bytes());
        }
        KeyPart::Fixed => {
            let f: f64 = tok.parse().map_err(|_| VmError::TypeMismatch)?;
            let bits = (f * 256.0) as i32;
            out.extend_from_slice(&((bits as u32) ^ 0x8000_0000).to_be_bytes());
        }
        KeyPart::String => {
            let unquoted = tok
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(tok);
            append_encoded_string_key(single, unquoted, out);
        }
    }
    Ok(())
}

fn append_candidate_key_part(part: KeyPart, single: bool, seq: u32, out: &mut Vec<u8>) -> bool {
    match part {
        KeyPart::Bool => {
            if seq > 1 {
                return false;
            }
            out.push(seq as u8);
        }
        KeyPart::U8 => {
            let Ok(v) = u8::try_from(seq + 1) else {
                return false;
            };
            out.push(v);
        }
        KeyPart::I8 => {
            let Ok(v) = i8::try_from(seq + 1) else {
                return false;
            };
            out.push((v as u8) ^ 0x80);
        }
        KeyPart::U16 => {
            let Ok(v) = u16::try_from(seq + 1) else {
                return false;
            };
            out.extend_from_slice(&v.to_be_bytes());
        }
        KeyPart::I16 => {
            let Ok(v) = i16::try_from(seq + 1) else {
                return false;
            };
            out.extend_from_slice(&((v as u16) ^ 0x8000).to_be_bytes());
        }
        KeyPart::U32 | KeyPart::Usize => {
            out.extend_from_slice(&(seq + 1).to_be_bytes());
        }
        KeyPart::Enum => {
            out.extend_from_slice(&seq.to_be_bytes());
        }
        KeyPart::I32 | KeyPart::Isize => {
            let v = (seq + 1) as i32;
            out.extend_from_slice(&((v as u32) ^ 0x8000_0000).to_be_bytes());
        }
        KeyPart::Fixed => {
            let bits = Fixed::from_int((seq + 1) as i32).to_bits();
            out.extend_from_slice(&((bits as u32) ^ 0x8000_0000).to_be_bytes());
        }
        KeyPart::U64 => {
            out.extend_from_slice(&u64::from(seq + 1).to_be_bytes());
        }
        KeyPart::I64 => {
            let bits = (i64::from(seq + 1) as u64) ^ 0x8000_0000_0000_0000;
            out.extend_from_slice(&bits.to_be_bytes());
        }
        KeyPart::Char => {
            let code = ('a' as u32).saturating_add(seq);
            let Some(c) = char::from_u32(code) else {
                return false;
            };
            out.extend_from_slice(&(c as u32).to_be_bytes());
        }
        KeyPart::String => {
            let s = format!("item-{}", seq + 1);
            append_encoded_string_key(single, &s, out);
        }
    }
    true
}

fn append_encoded_string_key(single: bool, s: &str, out: &mut Vec<u8>) {
    if single {
        out.extend_from_slice(s.as_bytes());
    } else {
        for &b in s.as_bytes() {
            if b == 0 {
                out.push(0);
                out.push(0xFF);
            } else {
                out.push(b);
            }
        }
        out.push(0);
        out.push(0);
    }
}
