//! Path-addressed safe mutation engine (`VmRuntime::edit_model`) with strict
//! width/range checking, handle drop accounting, reactive `DynModel` / `Signal`
//! publication, `ModelWatch` revision bumping, and `#[persist]` dirty marking.

use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

use mirui::core::model::{DynModel, DynRoot, ModelRegistration};
use mirui::ecs::World;
use mirui::types::{Color, Fixed};
use mirui::ui::widgets::TextDocument;
use mirui::ui::widgets::text_document::TextDocumentHandle;
use mirui_schema::color::ColorTokenId;

use super::types::{DimensionKind, FieldPathSeg, ModelEditOp, ModelEditTarget, ScalarInput};
use crate::error::{TrapCode, TrapInfo, VmError};
use crate::format::{KeyPart, ModelChildKind, ModelSchema, ModuleView};
use crate::lang::model_collection::{map_entries_of, set_keys_of};
use crate::lang::model_list::{
    CollectionSeed, alloc_item, assign_item, item_node, note_dropped, slot_of_value, slots_needed,
};
use crate::model::ModelSlotId;
use crate::reflect::{MAX_REFLECT_DEPTH, ModelTypesSchema, ReflectType};
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::{RefRegion, Val, ValTag};

const fn bad_field(index: u16) -> VmError {
    VmError::InvalidField { index }
}

fn trap_err(module_id: ModuleId, code: TrapCode) -> VmError {
    VmError::Trap(Box::new(TrapInfo {
        code,
        module: module_id.0,
        function: u16::MAX,
        pc: 0,
        message: None,
    }))
}

pub(crate) fn edit_model(
    world: &mut World,
    module_id: ModuleId,
    target: &ModelEditTarget,
    op: ModelEditOp,
) -> Result<bool, VmError> {
    match op {
        ModelEditOp::CollectionPushDefault { child_idx, key } => {
            collection_push_default(world, module_id, target, child_idx, key.as_deref())
        }
        ModelEditOp::CollectionRemoveIndex { child_idx, index } => {
            collection_remove_index(world, module_id, target, child_idx, index)
        }
        ModelEditOp::CollectionRemoveKey { child_idx, raw_key } => {
            collection_remove_key(world, module_id, target, child_idx, &raw_key)
        }
        ModelEditOp::CollectionClear { child_idx } => {
            collection_clear(world, module_id, target, child_idx)
        }
        value_op => edit_value_path(world, module_id, target, value_op),
    }
}

#[derive(Clone, Copy, Debug)]
enum Loc {
    /// Consecutive slots in `DynamicModelSlot.fields[base .. base + count]`.
    ModelSlots { base: u16, count: u16 },
    /// Payload of a 1-slot `ValTag::EnumPayload` in `DynamicModelSlot.fields[slot_idx]`.
    BoxedEnumPayload { slot_idx: u16, disc: u16 },
    /// Consecutive slots inside a heap `Vec` object `[base .. base + count]`.
    HeapSlots {
        vec_handle: Val,
        base: u32,
        count: u16,
    },
}

enum PostCommit {
    None,
    ModelUpdate {
        dyn_model: Option<Rc<DynModel>>,
        fallback_signals: Vec<mirui::core::reactive::Signal<u32>>,
    },
    TextDocumentSet {
        handle: TextDocumentHandle,
        text: String,
    },
}

fn edit_value_path(
    world: &mut World,
    module_id: ModuleId,
    target: &ModelEditTarget,
    op: ModelEditOp,
) -> Result<bool, VmError> {
    let (changed, post) = VmRuntime::with_runtime_checked(world, |rt, world| {
        let loaded = rt.get_module(module_id).ok_or(VmError::ModuleNotFound)?;
        let module_clone = loaded.module.clone();
        let view = module_clone.view().ok_or(VmError::ModuleNotFound)?;
        let reflect = ModelTypesSchema::decode(view.model_types_bytes());

        let (model_idx, slot_len) = {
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
            (slot.model_idx, slot.fields.len())
        };

        let first_seg = *target.path.first().ok_or(bad_field(0))?;

        // Fallback path when `SectionKind::ModelTypes` was stripped (`--strip-reflection`).
        let Some(schema) = reflect.as_ref() else {
            let raw_idx = match first_seg {
                FieldPathSeg::Field(idx) | FieldPathSeg::SlotOffset(idx) => idx,
                _ => return Err(bad_field(0)),
            };
            if target.path.len() != 1 || usize::from(raw_idx) >= slot_len {
                return Err(bad_field(0));
            }
            return apply_stripped_field_edit(
                rt,
                module_id,
                &view,
                target.slot,
                model_idx,
                raw_idx,
                op,
            );
        };

        let model_entry = schema
            .models
            .get(usize::from(model_idx))
            .ok_or(bad_field(0))?;
        let lf = match first_seg {
            FieldPathSeg::Field(field_idx) => model_entry
                .fields
                .get(usize::from(field_idx))
                .ok_or(bad_field(0))?,
            FieldPathSeg::SlotOffset(slot_offset) => model_entry
                .fields
                .iter()
                .find(|f| f.slot_offset == slot_offset)
                .ok_or(bad_field(0))?,
            _ => return Err(bad_field(0)),
        };
        if lf.is_synthetic() {
            return Err(bad_field(0));
        }

        let mut loc = Loc::ModelSlots {
            base: lf.slot_offset,
            count: lf.slot_count,
        };
        let mut cur_ty_id = lf.ty;
        // Track top-level touched model slot range so dirty tracking & fallback signals know what changed.
        let root_slot_range = lf.slot_offset..lf.slot_offset.saturating_add(lf.slot_count);

        for &seg in &target.path[1..] {
            let (next_loc, next_ty) = step_path(
                rt,
                world,
                module_id,
                &view,
                schema,
                target.slot,
                loc,
                cur_ty_id,
                seg,
            )?;
            loc = next_loc;
            cur_ty_id = next_ty;
        }

        // Special case: `TextDocument` opaque handle updates through its live native `ModelHandle`
        // outside `with_runtime_checked` so subscribed editors/views can re-enter `VmRuntime`.
        let cur_ty = schema
            .types
            .get(usize::from(cur_ty_id))
            .ok_or(VmError::TypeMismatch)?;
        if let ReflectType::Opaque { name_str, .. } = cur_ty
            && view.get_str(*name_str) == Some("TextDocument")
        {
            let ModelEditOp::SetString(new_text) = op else {
                return Err(VmError::TypeMismatch);
            };
            let cur_vals = read_loc(rt, module_id, target.slot, loc)?;
            let v0 = cur_vals.first().copied().ok_or(VmError::TypeMismatch)?;
            let rc = rt
                .native_value(module_id, v0)
                .ok_or(VmError::TypeMismatch)?;
            let handle = rc
                .downcast_ref::<TextDocumentHandle>()
                .ok_or(VmError::TypeMismatch)?
                .clone();
            let same = handle.read(|existing| existing == new_text.as_str());
            if same {
                return Ok((false, PostCommit::None));
            }
            return Ok((
                true,
                PostCommit::TextDocumentSet {
                    handle,
                    text: new_text,
                },
            ));
        }

        let changed = apply_reflected_op(
            rt,
            world,
            module_id,
            &view,
            schema,
            target.slot,
            loc,
            cur_ty_id,
            op,
        )?;
        if !changed {
            if let Some(slot) = rt.get_model_slot_mut(target.slot) {
                slot.clear_dirty();
            }
            return Ok((false, PostCommit::None));
        }

        // Ensure all top-level slots of the mutated field are marked dirty (essential when
        // mutating inside a heap `Vec<T>` whose handle in `slot.fields` didn't change!).
        if let Some(slot) = rt.get_model_slot_mut(target.slot) {
            for s in root_slot_range.clone() {
                let _ = slot.mark_dirty(s);
            }
        }
        rt.bump_revisions(&view, target.slot, model_idx, u32::MAX)?;

        let (dyn_model, fallback_signals) = {
            let slot = rt
                .get_model_slot_mut(target.slot)
                .ok_or(VmError::ModelSlotNotFound)?;
            if let Some(dm) = slot.model.clone() {
                (Some(dm), Vec::new())
            } else {
                let mut sigs = Vec::new();
                for s in root_slot_range {
                    if let Some(sig) = slot
                        .fields
                        .get(usize::from(s))
                        .and_then(|f| f.signal.clone())
                    {
                        sigs.push(sig);
                    }
                }
                slot.clear_dirty();
                (None, sigs)
            }
        };
        Ok((
            true,
            PostCommit::ModelUpdate {
                dyn_model,
                fallback_signals,
            },
        ))
    })?;

    match post {
        PostCommit::None => Ok(changed),
        PostCommit::ModelUpdate {
            dyn_model,
            fallback_signals,
        } => {
            if let Some(dm) = dyn_model {
                mirui::__macro_support::with_world_scope(world, || {
                    dm.update(|_| true);
                });
            } else if !fallback_signals.is_empty() {
                mirui::__macro_support::with_world_scope(world, || {
                    for sig in fallback_signals {
                        sig.update(|rev| *rev = rev.wrapping_add(1));
                    }
                });
            }
            Ok(true)
        }
        PostCommit::TextDocumentSet { handle, text } => {
            let res = mirui::__macro_support::with_world_scope(world, || {
                if text.len() > handle.capacity() {
                    handle.set_capacity(text.len())?;
                }
                handle.set_text(&text)
            });
            res.map(|()| true)
                .map_err(|_| VmError::ResourceLimitExceeded)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn step_path(
    rt: &mut VmRuntime,
    world: &mut World,
    module_id: ModuleId,
    view: &ModuleView<'_>,
    schema: &ModelTypesSchema,
    slot_id: ModelSlotId,
    loc: Loc,
    ty_id: u16,
    seg: FieldPathSeg,
) -> Result<(Loc, u16), VmError> {
    let ty = schema
        .types
        .get(usize::from(ty_id))
        .ok_or(VmError::TypeMismatch)?;
    // Unwrap `Transition` wrapper transparently for struct/variant path steps.
    if let ReflectType::Transition { inner_ty, .. } = ty {
        return step_path(
            rt, world, module_id, view, schema, slot_id, loc, *inner_ty, seg,
        );
    }

    match (seg, ty) {
        (FieldPathSeg::StructField(fi), ReflectType::Struct { fields, .. }) => {
            let f = fields.get(usize::from(fi)).ok_or(bad_field(0))?;
            let f_slots = schema
                .types
                .get(usize::from(f.ty))
                .ok_or(VmError::TypeMismatch)?
                .slot_count();
            Ok((sub_loc(loc, f.slot_offset, f_slots)?, f.ty))
        }
        (FieldPathSeg::TupleIndex(ti), ReflectType::Tuple { elems, .. }) => {
            let &(e_ty, off) = elems.get(usize::from(ti)).ok_or(bad_field(0))?;
            let e_slots = schema
                .types
                .get(usize::from(e_ty))
                .ok_or(VmError::TypeMismatch)?
                .slot_count();
            Ok((sub_loc(loc, off, e_slots)?, e_ty))
        }
        (
            FieldPathSeg::ArrayIndex(ai),
            ReflectType::Array {
                elem,
                len,
                elem_slots,
            },
        ) => {
            if ai >= *len {
                return Err(bad_field(0));
            }
            let off_u32 = ai.checked_mul(u32::from(*elem_slots)).ok_or(bad_field(0))?;
            let off = u16::try_from(off_u32).map_err(|_| bad_field(0))?;
            Ok((sub_loc(loc, off, *elem_slots)?, *elem))
        }
        (
            FieldPathSeg::VecIndex(vi),
            ReflectType::Vec {
                elem, elem_slots, ..
            },
        ) => {
            let cur = read_loc(rt, module_id, slot_id, loc)?;
            let vec_handle = *cur.first().ok_or(VmError::TypeMismatch)?;
            let (len, _, _) = rt
                .heap
                .shape(module_id, vec_handle)
                .map_err(|t| trap_err(module_id, t))?;
            if vi >= len {
                return Err(bad_field(0));
            }
            let base = vi.checked_mul(u32::from(*elem_slots)).ok_or(bad_field(0))?;
            Ok((
                Loc::HeapSlots {
                    vec_handle,
                    base,
                    count: *elem_slots,
                },
                *elem,
            ))
        }
        (FieldPathSeg::VecIndex(vi), ReflectType::CowSlice { elem, elem_slots }) => {
            let vec_handle = ensure_cow_owned(
                rt,
                world,
                module_id,
                view,
                schema,
                slot_id,
                loc,
                *elem,
                *elem_slots,
            )?;
            let (len, _, _) = rt
                .heap
                .shape(module_id, vec_handle)
                .map_err(|t| trap_err(module_id, t))?;
            if vi >= len {
                return Err(bad_field(0));
            }
            let base = vi.checked_mul(u32::from(*elem_slots)).ok_or(bad_field(0))?;
            Ok((
                Loc::HeapSlots {
                    vec_handle,
                    base,
                    count: *elem_slots,
                },
                *elem,
            ))
        }
        (FieldPathSeg::OptionPayload, ReflectType::Option { inner, boxed, .. }) => {
            let cur = read_loc(rt, module_id, slot_id, loc)?;
            let v0 = *cur.first().ok_or(VmError::TypeMismatch)?;
            let inner_slots = schema
                .types
                .get(usize::from(*inner))
                .ok_or(VmError::TypeMismatch)?
                .slot_count();
            if *boxed {
                if v0.is_none() {
                    return Err(bad_field(0));
                }
                Ok((loc, *inner))
            } else {
                if v0.data == 0 {
                    return Err(bad_field(0));
                }
                Ok((sub_loc(loc, 1, inner_slots)?, *inner))
            }
        }
        (FieldPathSeg::ResultPayload, ReflectType::Result { ok, err, boxed, .. }) => {
            let cur = read_loc(rt, module_id, slot_id, loc)?;
            let v0 = *cur.first().ok_or(VmError::TypeMismatch)?;
            if *boxed {
                return Err(VmError::TypeMismatch);
            }
            let target_ty = if v0.data == 0 { *ok } else { *err };
            let inner_slots = schema
                .types
                .get(usize::from(target_ty))
                .ok_or(VmError::TypeMismatch)?
                .slot_count();
            Ok((sub_loc(loc, 1, inner_slots)?, target_ty))
        }
        (
            FieldPathSeg::VariantField(fi),
            ReflectType::Enum {
                boxed, variants, ..
            },
        ) => {
            let cur = read_loc(rt, module_id, slot_id, loc)?;
            let v0 = *cur.first().ok_or(VmError::TypeMismatch)?;
            let disc = if *boxed {
                v0.enum_discriminant()?
            } else {
                v0.data
            };
            let v = variants
                .iter()
                .find(|v| v.disc == disc)
                .ok_or(bad_field(0))?;
            let f = v.fields.get(usize::from(fi)).ok_or(bad_field(0))?;
            let f_slots = schema
                .types
                .get(usize::from(f.ty))
                .ok_or(VmError::TypeMismatch)?
                .slot_count();
            if *boxed {
                let Loc::ModelSlots { base, count: 1 } = loc else {
                    return Err(VmError::TypeMismatch);
                };
                let disc_u16 = u16::try_from(disc).map_err(|_| VmError::TypeMismatch)?;
                Ok((
                    Loc::BoxedEnumPayload {
                        slot_idx: base,
                        disc: disc_u16,
                    },
                    f.ty,
                ))
            } else {
                Ok((sub_loc(loc, f.slot_offset, f_slots)?, f.ty))
            }
        }
        _ => Err(VmError::TypeMismatch),
    }
}

fn sub_loc(loc: Loc, offset: u16, count: u16) -> Result<Loc, VmError> {
    match loc {
        Loc::ModelSlots {
            base,
            count: parent_count,
        } => {
            let end = offset.checked_add(count).ok_or(bad_field(0))?;
            if end > parent_count {
                return Err(bad_field(0));
            }
            Ok(Loc::ModelSlots {
                base: base + offset,
                count,
            })
        }
        Loc::HeapSlots {
            vec_handle,
            base,
            count: parent_count,
        } => {
            let end = offset.checked_add(count).ok_or(bad_field(0))?;
            if end > parent_count {
                return Err(bad_field(0));
            }
            Ok(Loc::HeapSlots {
                vec_handle,
                base: base + u32::from(offset),
                count,
            })
        }
        Loc::BoxedEnumPayload { .. } => Err(VmError::TypeMismatch),
    }
}

fn read_loc(
    rt: &VmRuntime,
    module_id: ModuleId,
    slot_id: ModelSlotId,
    loc: Loc,
) -> Result<Vec<Val>, VmError> {
    match loc {
        Loc::ModelSlots { base, count } => {
            let slot = rt
                .get_model_slot(slot_id)
                .ok_or(VmError::ModelSlotNotFound)?;
            let mut out = Vec::with_capacity(usize::from(count));
            for i in 0..count {
                out.push(slot.load_untracked(base + i)?);
            }
            Ok(out)
        }
        Loc::BoxedEnumPayload { slot_idx, .. } => {
            let slot = rt
                .get_model_slot(slot_id)
                .ok_or(VmError::ModelSlotNotFound)?;
            let raw = slot.load_untracked(slot_idx)?;
            let inner = raw.enum_unwrap_payload()?;
            Ok(alloc::vec![inner])
        }
        Loc::HeapSlots {
            vec_handle,
            base,
            count,
        } => {
            let elems = rt
                .heap
                .elements(module_id, vec_handle)
                .ok_or_else(|| trap_err(module_id, TrapCode::BadOperand))?;
            let start = base as usize;
            let end = start + usize::from(count);
            let slice = elems.get(start..end).ok_or(bad_field(0))?;
            Ok(slice.to_vec())
        }
    }
}

fn write_loc(
    rt: &mut VmRuntime,
    module_id: ModuleId,
    slot_id: ModelSlotId,
    loc: Loc,
    new_vals: &[Val],
) -> Result<bool, VmError> {
    let old_vals = read_loc(rt, module_id, slot_id, loc)?;
    if old_vals.as_slice() == new_vals {
        return Ok(false);
    }
    match loc {
        Loc::ModelSlots { base, count } => {
            if new_vals.len() != usize::from(count) {
                return Err(VmError::TypeMismatch);
            }
            let slot = rt
                .get_model_slot_mut(slot_id)
                .ok_or(VmError::ModelSlotNotFound)?;
            let mut changed = false;
            for (i, &v) in new_vals.iter().enumerate() {
                if slot.store(base + i as u16, v)? {
                    changed = true;
                }
            }
            drop_replaced_handles(rt, module_id, &old_vals, new_vals);
            Ok(changed)
        }
        Loc::BoxedEnumPayload { slot_idx, disc } => {
            let &[inner] = new_vals else {
                return Err(VmError::TypeMismatch);
            };
            let packed = Val::enum_payload(disc, inner)?;
            let slot = rt
                .get_model_slot_mut(slot_id)
                .ok_or(VmError::ModelSlotNotFound)?;
            let prev_packed = slot.load_untracked(slot_idx)?;
            let changed = slot.store(slot_idx, packed)?;
            drop_replaced_handles(rt, module_id, &[prev_packed], &[packed]);
            Ok(changed)
        }
        Loc::HeapSlots {
            vec_handle,
            base,
            count,
        } => {
            if new_vals.len() != usize::from(count) {
                return Err(VmError::TypeMismatch);
            }
            let Some((key, _)) = vec_handle.as_vec_handle() else {
                return Err(trap_err(module_id, TrapCode::BadOperand));
            };
            let _ = rt
                .heap
                .shape(module_id, vec_handle)
                .map_err(|t| trap_err(module_id, t))?;
            for (i, &v) in new_vals.iter().enumerate() {
                if rt.heap.write(module_id, key, base + i as u32, v).is_none() {
                    return Err(bad_field(0));
                }
            }
            drop_replaced_handles(rt, module_id, &old_vals, new_vals);
            Ok(true)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OwnedHandleId {
    String(u32),
    Vec(u16, u16),
    Opaque(u32, u16),
}

fn owned_handle_id(v: Val) -> Option<OwnedHandleId> {
    if let Ok(s) = v.as_string_slot() {
        return Some(OwnedHandleId::String(s));
    }
    if v.tag == ValTag::EnumPayload as u8 && v.aux == ValTag::Handle as u8 {
        return Some(OwnedHandleId::String(v.data));
    }
    if v.tag == ValTag::Vec as u8 {
        return Some(OwnedHandleId::Vec(v.data as u16, v.flags));
    }
    if let Some((id, generation)) = crate::handles::decode(v) {
        return Some(OwnedHandleId::Opaque(id, generation));
    }
    None
}

fn drop_replaced_handles(rt: &mut VmRuntime, module_id: ModuleId, old: &[Val], new: &[Val]) {
    for &old_v in old {
        let Some(old_id) = owned_handle_id(old_v) else {
            continue;
        };
        let still_live = new.iter().any(|&nv| owned_handle_id(nv) == Some(old_id));
        if !still_live {
            rt.drop_value(module_id, old_v);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_reflected_op(
    rt: &mut VmRuntime,
    world: &mut World,
    module_id: ModuleId,
    view: &ModuleView<'_>,
    schema: &ModelTypesSchema,
    slot_id: ModelSlotId,
    loc: Loc,
    ty_id: u16,
    op: ModelEditOp,
) -> Result<bool, VmError> {
    let ty = schema
        .types
        .get(usize::from(ty_id))
        .ok_or(VmError::TypeMismatch)?;
    if let ReflectType::Transition { inner_ty, .. } = ty {
        return apply_reflected_op(
            rt, world, module_id, view, schema, slot_id, loc, *inner_ty, op,
        );
    }

    match op {
        ModelEditOp::SetScalar(input) => {
            let vals = encode_scalar_for_type(ty, input)?;
            write_loc(rt, module_id, slot_id, loc, &vals)
        }
        ModelEditOp::SetString(new_text) => {
            if !matches!(ty, ReflectType::String) {
                return Err(VmError::TypeMismatch);
            }
            let cur = read_loc(rt, module_id, slot_id, loc)?;
            let v0 = *cur.first().ok_or(VmError::TypeMismatch)?;
            if let Ok(str_slot) = v0.as_string_slot() {
                return rt.string_assign_in_place(module_id, str_slot, &new_text);
            }
            if v0.tag_enum() == Some(ValTag::ConstStr)
                && view.get_str(v0.flags) == Some(new_text.as_str())
            {
                return Ok(false);
            }
            let new_slot = rt.alloc_string_slot(module_id, &new_text)?;
            match write_loc(rt, module_id, slot_id, loc, &[Val::string_slot(new_slot)]) {
                Ok(changed) => Ok(changed),
                Err(e) => {
                    rt.drop_value(module_id, Val::string_slot(new_slot));
                    Err(e)
                }
            }
        }
        ModelEditOp::SetOptionSome(want_some) => {
            let ReflectType::Option {
                inner,
                boxed,
                slots,
            } = ty
            else {
                return Err(VmError::TypeMismatch);
            };
            let cur = read_loc(rt, module_id, slot_id, loc)?;
            let v0 = *cur.first().ok_or(VmError::TypeMismatch)?;
            if *boxed {
                let is_some = !v0.is_none();
                if is_some == want_some {
                    return Ok(false);
                }
                if !want_some {
                    return write_loc(rt, module_id, slot_id, loc, &[Val::NONE]);
                }
                let mut def = Vec::with_capacity(1);
                synthesize_default_slots(rt, world, module_id, view, schema, *inner, &mut def, 0)?;
                if def.len() != 1 {
                    return Err(VmError::TypeMismatch);
                }
                write_loc(rt, module_id, slot_id, loc, &def)
            } else {
                let is_some = v0.data != 0;
                if is_some == want_some {
                    return Ok(false);
                }
                let mut next = Vec::with_capacity(usize::from(*slots));
                if !want_some {
                    next.push(Val::u32(0));
                    next.resize(usize::from(*slots), Val::UNIT);
                } else {
                    next.push(Val::u32(1));
                    synthesize_default_slots(
                        rt, world, module_id, view, schema, *inner, &mut next, 0,
                    )?;
                    next.resize(usize::from(*slots), Val::UNIT);
                }
                write_loc(rt, module_id, slot_id, loc, &next)
            }
        }
        ModelEditOp::SetResultOk(want_ok) => {
            let ReflectType::Result {
                ok,
                err,
                boxed,
                slots,
            } = ty
            else {
                return Err(VmError::TypeMismatch);
            };
            if *boxed {
                return Err(VmError::TypeMismatch);
            }
            let cur = read_loc(rt, module_id, slot_id, loc)?;
            let v0 = *cur.first().ok_or(VmError::TypeMismatch)?;
            let is_ok = v0.data == 0;
            if is_ok == want_ok {
                return Ok(false);
            }
            let mut next = Vec::with_capacity(usize::from(*slots));
            next.push(Val::u32(if want_ok { 0 } else { 1 }));
            let payload_ty = if want_ok { *ok } else { *err };
            synthesize_default_slots(rt, world, module_id, view, schema, payload_ty, &mut next, 0)?;
            next.resize(usize::from(*slots), Val::UNIT);
            write_loc(rt, module_id, slot_id, loc, &next)
        }
        ModelEditOp::SetEnumVariant { disc } => {
            let ReflectType::Enum {
                boxed,
                enum_type_id,
                slots,
                variants,
                ..
            } = ty
            else {
                return Err(VmError::TypeMismatch);
            };
            let target_variant = variants
                .iter()
                .find(|v| v.disc == disc)
                .ok_or(bad_field(0))?;
            let cur = read_loc(rt, module_id, slot_id, loc)?;
            let v0 = *cur.first().ok_or(VmError::TypeMismatch)?;
            let cur_disc = if *boxed {
                v0.enum_discriminant().unwrap_or(u32::MAX)
            } else {
                v0.data
            };
            if cur_disc == disc {
                return Ok(false);
            }
            if *boxed {
                let any_payload = variants.iter().any(|v| !v.fields.is_empty());
                let new_val = if let Some(f) = target_variant.fields.first() {
                    let mut p = Vec::with_capacity(1);
                    synthesize_default_slots(rt, world, module_id, view, schema, f.ty, &mut p, 0)?;
                    let inner = *p.first().ok_or(VmError::TypeMismatch)?;
                    let disc_u16 = u16::try_from(disc).map_err(|_| VmError::TypeMismatch)?;
                    match Val::enum_payload(disc_u16, inner) {
                        Ok(packed) => packed,
                        Err(e) => {
                            rt.drop_value(module_id, inner);
                            return Err(e);
                        }
                    }
                } else if any_payload {
                    let disc_u16 = u16::try_from(disc).map_err(|_| VmError::TypeMismatch)?;
                    Val::enum_payload(disc_u16, Val::UNIT)?
                } else {
                    let tid = if *enum_type_id == u16::MAX {
                        0
                    } else {
                        *enum_type_id
                    };
                    Val::enum_val(tid, disc)
                };
                write_loc(rt, module_id, slot_id, loc, &[new_val])
            } else {
                let mut next = alloc::vec![Val::UNIT; usize::from(*slots)];
                if let Some(first) = next.first_mut() {
                    *first = Val::u32(disc);
                }
                for f in &target_variant.fields {
                    let mut f_vals = Vec::new();
                    synthesize_default_slots(
                        rt,
                        world,
                        module_id,
                        view,
                        schema,
                        f.ty,
                        &mut f_vals,
                        0,
                    )?;
                    let start = usize::from(f.slot_offset);
                    let end = start + f_vals.len();
                    if let Some(dst) = next.get_mut(start..end) {
                        dst.copy_from_slice(&f_vals);
                    } else {
                        for v in f_vals {
                            rt.drop_value(module_id, v);
                        }
                        return Err(VmError::TypeMismatch);
                    }
                }
                write_loc(rt, module_id, slot_id, loc, &next)
            }
        }
        ModelEditOp::VecPushDefault => {
            let (vec_handle, elem_ty, elem_slots, elem_owns) = match ty {
                ReflectType::Vec {
                    elem,
                    elem_slots,
                    elem_owns,
                } => {
                    let h =
                        ensure_vec_allocated(rt, module_id, slot_id, loc, *elem_slots, *elem_owns)?;
                    (h, *elem, *elem_slots, *elem_owns)
                }
                ReflectType::CowSlice { elem, elem_slots } => {
                    let h = ensure_cow_owned(
                        rt,
                        world,
                        module_id,
                        view,
                        schema,
                        slot_id,
                        loc,
                        *elem,
                        *elem_slots,
                    )?;
                    let (_, _, owns) = rt
                        .heap
                        .shape(module_id, h)
                        .map_err(|t| trap_err(module_id, t))?;
                    (h, *elem, *elem_slots, owns)
                }
                _ => return Err(VmError::TypeMismatch),
            };
            let mut elem_vals = Vec::with_capacity(usize::from(elem_slots));
            synthesize_default_slots(
                rt,
                world,
                module_id,
                view,
                schema,
                elem_ty,
                &mut elem_vals,
                0,
            )?;
            let budget = rt.vm_limits.heap_bytes;
            if let Err(trap) = rt.heap.push(module_id, vec_handle, &elem_vals, budget) {
                if elem_owns {
                    for v in elem_vals {
                        rt.drop_value(module_id, v);
                    }
                }
                return Err(trap_err(module_id, trap));
            }
            Ok(true)
        }
        ModelEditOp::VecRemove { index } => {
            let (vec_handle, elem_slots) = match ty {
                ReflectType::Vec { elem_slots, .. } => {
                    let cur = read_loc(rt, module_id, slot_id, loc)?;
                    (*cur.first().ok_or(VmError::TypeMismatch)?, *elem_slots)
                }
                ReflectType::CowSlice { elem, elem_slots } => {
                    let h = ensure_cow_owned(
                        rt,
                        world,
                        module_id,
                        view,
                        schema,
                        slot_id,
                        loc,
                        *elem,
                        *elem_slots,
                    )?;
                    (h, *elem_slots)
                }
                _ => return Err(VmError::TypeMismatch),
            };
            let mut removed = alloc::vec![Val::UNIT; usize::from(elem_slots)];
            rt.heap
                .remove(module_id, vec_handle, index, &mut removed)
                .map_err(|t| trap_err(module_id, t))?;
            for v in removed {
                rt.drop_value(module_id, v);
            }
            Ok(true)
        }
        ModelEditOp::VecClear => {
            let vec_handle = match ty {
                ReflectType::Vec { .. } => {
                    let cur = read_loc(rt, module_id, slot_id, loc)?;
                    *cur.first().ok_or(VmError::TypeMismatch)?
                }
                ReflectType::CowSlice { elem, elem_slots } => ensure_cow_owned(
                    rt,
                    world,
                    module_id,
                    view,
                    schema,
                    slot_id,
                    loc,
                    *elem,
                    *elem_slots,
                )?,
                _ => return Err(VmError::TypeMismatch),
            };
            let Ok((len, _, _)) = rt.heap.shape(module_id, vec_handle) else {
                return Ok(false);
            };
            if len == 0 {
                return Ok(false);
            }
            let (idx, owns, mut old_data) = rt
                .heap
                .take_for_clear(module_id, vec_handle)
                .map_err(|t| trap_err(module_id, t))?;
            if owns {
                for v in old_data.drain(..) {
                    rt.drop_value(module_id, v);
                }
            } else {
                old_data.clear();
            }
            rt.heap.restore(idx, old_data);
            Ok(true)
        }
        _ => Err(VmError::TypeMismatch),
    }
}

fn ensure_vec_allocated(
    rt: &mut VmRuntime,
    module_id: ModuleId,
    slot_id: ModelSlotId,
    loc: Loc,
    elem_slots: u16,
    elem_owns: bool,
) -> Result<Val, VmError> {
    let cur = read_loc(rt, module_id, slot_id, loc)?;
    let v0 = *cur.first().ok_or(VmError::TypeMismatch)?;
    if rt.heap.shape(module_id, v0).is_ok() {
        return Ok(v0);
    }
    let budget = rt.vm_limits.heap_bytes;
    let handle = rt
        .heap
        .alloc(module_id, elem_slots, elem_owns, budget)
        .map_err(|t| trap_err(module_id, t))?;
    write_loc(rt, module_id, slot_id, loc, &[handle])?;
    Ok(handle)
}

#[allow(clippy::too_many_arguments)]
fn ensure_cow_owned(
    rt: &mut VmRuntime,
    _world: &mut World,
    module_id: ModuleId,
    view: &ModuleView<'_>,
    schema: &ModelTypesSchema,
    slot_id: ModelSlotId,
    loc: Loc,
    elem_ty: u16,
    elem_slots: u16,
) -> Result<Val, VmError> {
    let cur = read_loc(rt, module_id, slot_id, loc)?;
    if cur.len() < 3 {
        return Err(VmError::TypeMismatch);
    }
    if cur[0].data != 0 && rt.heap.shape(module_id, cur[1]).is_ok() {
        return Ok(cur[1]);
    }
    let elem_owns = type_owns_handles(schema, elem_ty, 0);
    let budget = rt.vm_limits.heap_bytes;
    let handle = rt
        .heap
        .alloc(module_id, elem_slots, elem_owns, budget)
        .map_err(|t| trap_err(module_id, t))?;
    if cur[0].data == 0
        && let Some((RefRegion::Const, _, base_off)) = cur[1].as_reference()
    {
        let len = cur[2].data;
        let stride = u32::from(elem_slots);
        let mut elem_buf = Vec::with_capacity(usize::from(elem_slots));
        for i in 0..len {
            elem_buf.clear();
            let elem_base = base_off.saturating_add(i.saturating_mul(stride));
            for j in 0..stride {
                let v = view.const_data_slot(elem_base + j).unwrap_or(Val::UNIT);
                elem_buf.push(v);
            }
            if let Err(trap) = rt.heap.push(module_id, handle, &elem_buf, budget) {
                rt.drop_value(module_id, handle);
                return Err(trap_err(module_id, trap));
            }
        }
    }
    write_loc(
        rt,
        module_id,
        slot_id,
        loc,
        &[Val::u32(1), handle, Val::UNIT],
    )?;
    Ok(handle)
}

fn type_owns_handles(schema: &ModelTypesSchema, ty_id: u16, depth: usize) -> bool {
    if depth > MAX_REFLECT_DEPTH {
        return false;
    }
    let Some(ty) = schema.types.get(usize::from(ty_id)) else {
        return false;
    };
    let d = depth + 1;
    match ty {
        ReflectType::String
        | ReflectType::Vec { .. }
        | ReflectType::CowSlice { .. }
        | ReflectType::Opaque { .. } => true,
        ReflectType::Option { inner, .. } => type_owns_handles(schema, *inner, d),
        ReflectType::Result { ok, err, .. } => {
            type_owns_handles(schema, *ok, d) || type_owns_handles(schema, *err, d)
        }
        ReflectType::Array { elem, .. } => type_owns_handles(schema, *elem, d),
        ReflectType::Tuple { elems, .. } => {
            elems.iter().any(|&(e, _)| type_owns_handles(schema, e, d))
        }
        ReflectType::Struct { fields, .. } => {
            fields.iter().any(|f| type_owns_handles(schema, f.ty, d))
        }
        ReflectType::Enum { variants, .. } => variants
            .iter()
            .flat_map(|v| &v.fields)
            .any(|f| type_owns_handles(schema, f.ty, d)),
        _ => false,
    }
}

fn encode_scalar_for_type(ty: &ReflectType, input: ScalarInput) -> Result<Vec<Val>, VmError> {
    match (ty, input) {
        (ReflectType::Bool, ScalarInput::Bool(b)) => Ok(alloc::vec![Val::bool(b)]),
        (ReflectType::Char, ScalarInput::Char(c)) => Ok(alloc::vec![Val::u32(c as u32)]),
        (ReflectType::Char, ScalarInput::Unsigned(u)) => {
            let c = u32::try_from(u)
                .ok()
                .and_then(char::from_u32)
                .ok_or(VmError::TypeMismatch)?;
            Ok(alloc::vec![Val::u32(c as u32)])
        }
        (ReflectType::I8, ScalarInput::Signed(v)) => {
            let v = i8::try_from(v).map_err(|_| VmError::TypeMismatch)?;
            Ok(alloc::vec![Val::i32(i32::from(v))])
        }
        (ReflectType::I16, ScalarInput::Signed(v)) => {
            let v = i16::try_from(v).map_err(|_| VmError::TypeMismatch)?;
            Ok(alloc::vec![Val::i32(i32::from(v))])
        }
        (ReflectType::I32 | ReflectType::Isize, ScalarInput::Signed(v)) => {
            let v = i32::try_from(v).map_err(|_| VmError::TypeMismatch)?;
            Ok(alloc::vec![Val::i32(v)])
        }
        (ReflectType::I64, ScalarInput::Signed(v)) => {
            let bits = v as u64;
            Ok(alloc::vec![
                Val::word(bits as u32),
                Val::word((bits >> 32) as u32)
            ])
        }
        (ReflectType::U8, ScalarInput::Unsigned(v)) => {
            let v = u8::try_from(v).map_err(|_| VmError::TypeMismatch)?;
            Ok(alloc::vec![Val::u32(u32::from(v))])
        }
        (ReflectType::U16, ScalarInput::Unsigned(v)) => {
            let v = u16::try_from(v).map_err(|_| VmError::TypeMismatch)?;
            Ok(alloc::vec![Val::u32(u32::from(v))])
        }
        (ReflectType::U32 | ReflectType::Usize, ScalarInput::Unsigned(v)) => {
            let v = u32::try_from(v).map_err(|_| VmError::TypeMismatch)?;
            Ok(alloc::vec![Val::u32(v)])
        }
        (ReflectType::U64, ScalarInput::Unsigned(v)) => Ok(alloc::vec![
            Val::word(v as u32),
            Val::word((v >> 32) as u32)
        ]),
        (ReflectType::F32, ScalarInput::Float(f)) => {
            if !f.is_finite() {
                return Err(VmError::TypeMismatch);
            }
            let f32_val = f as f32;
            if !f32_val.is_finite() {
                return Err(VmError::TypeMismatch);
            }
            Ok(alloc::vec![Val::f32(f32_val)])
        }
        (ReflectType::F64, ScalarInput::Float(f)) => {
            if !f.is_finite() {
                return Err(VmError::TypeMismatch);
            }
            let bits = f.to_bits();
            Ok(alloc::vec![
                Val::word(bits as u32),
                Val::word((bits >> 32) as u32)
            ])
        }
        (ReflectType::Fixed, ScalarInput::FixedBits(bits)) => {
            Ok(alloc::vec![Val::fixed(Fixed::from_bits(bits))])
        }
        (ReflectType::Fixed, ScalarInput::FixedFloat(f)) => {
            if !f.is_finite() {
                return Err(VmError::TypeMismatch);
            }
            let scaled = f * 256.0;
            if !(scaled >= f64::from(i32::MIN) && scaled <= f64::from(i32::MAX)) {
                return Err(VmError::TypeMismatch);
            }
            let rounded = if scaled >= 0.0 {
                (scaled + 0.5) as i32
            } else {
                (scaled - 0.5) as i32
            };
            Ok(alloc::vec![Val::fixed(Fixed::from_bits(rounded))])
        }
        (ReflectType::Color, ScalarInput::Color { r, g, b, a }) => {
            Ok(alloc::vec![Val::color(Color::rgba(r, g, b, a))])
        }
        (ReflectType::ColorToken { slots }, ScalarInput::ColorToken(disc)) => {
            if disc >= 14 {
                return Err(VmError::TypeMismatch);
            }
            if *slots >= 2 {
                let mut out = alloc::vec![Val::UNIT; usize::from(*slots)];
                out[0] = Val::u32(disc);
                Ok(out)
            } else {
                let token = ColorTokenId::from_u16(disc as u16).ok_or(VmError::TypeMismatch)?;
                Ok(alloc::vec![Val::builtin_color_token(token)])
            }
        }
        (ReflectType::Dimension { slots }, ScalarInput::Dimension { kind, raw_bits }) => {
            if *slots >= 2 {
                let (disc, payload) = match kind {
                    DimensionKind::Px => (0u32, Val::fixed(Fixed::from_bits(raw_bits))),
                    DimensionKind::Percent => (1u32, Val::fixed(Fixed::from_bits(raw_bits))),
                    DimensionKind::Auto => (2u32, Val::UNIT),
                    DimensionKind::Content => (3u32, Val::UNIT),
                };
                let mut out = alloc::vec![Val::UNIT; usize::from(*slots)];
                out[0] = Val::u32(disc);
                out[1] = payload;
                Ok(out)
            } else {
                let val = match kind {
                    DimensionKind::Px => Val::dimension_px_fixed(Fixed::from_bits(raw_bits)),
                    DimensionKind::Percent => Val::dimension_percent(Fixed::from_bits(raw_bits)),
                    DimensionKind::Auto => Val::dimension_auto(),
                    DimensionKind::Content => Val::dimension_content(),
                };
                Ok(alloc::vec![val])
            }
        }
        _ => Err(VmError::TypeMismatch),
    }
}

fn apply_stripped_field_edit(
    rt: &mut VmRuntime,
    module_id: ModuleId,
    view: &ModuleView<'_>,
    slot_id: ModelSlotId,
    model_idx: u16,
    field_idx: u16,
    op: ModelEditOp,
) -> Result<(bool, PostCommit), VmError> {
    let cur = rt
        .get_model_slot(slot_id)
        .ok_or(VmError::ModelSlotNotFound)?
        .load_untracked(field_idx)?;

    let changed = match op {
        ModelEditOp::SetString(new_text) => {
            if let Ok(str_slot) = cur.as_string_slot() {
                let c = rt.string_assign_in_place(module_id, str_slot, &new_text)?;
                if c && let Some(slot) = rt.get_model_slot_mut(slot_id) {
                    slot.mark_dirty(field_idx)?;
                }
                c
            } else {
                return Err(VmError::TypeMismatch);
            }
        }
        ModelEditOp::SetScalar(input) => {
            let next = match (cur.tag_enum(), input) {
                (Some(ValTag::Bool), ScalarInput::Bool(b)) => Val::bool(b),
                (Some(ValTag::I32), ScalarInput::Signed(v)) => {
                    Val::i32(i32::try_from(v).map_err(|_| VmError::TypeMismatch)?)
                }
                (Some(ValTag::U32), ScalarInput::Unsigned(v)) => {
                    Val::u32(u32::try_from(v).map_err(|_| VmError::TypeMismatch)?)
                }
                (Some(ValTag::F32), ScalarInput::Float(f)) if f.is_finite() => Val::f32(f as f32),
                (Some(ValTag::Fixed), ScalarInput::FixedBits(b)) => Val::fixed(Fixed::from_bits(b)),
                (Some(ValTag::Fixed), ScalarInput::FixedFloat(f)) if f.is_finite() => {
                    Val::fixed(Fixed::from_bits((f * 256.0) as i32))
                }
                (Some(ValTag::Color), ScalarInput::Color { r, g, b, a }) => {
                    Val::color(Color::rgba(r, g, b, a))
                }
                _ => return Err(VmError::TypeMismatch),
            };
            rt.get_model_slot_mut(slot_id)
                .ok_or(VmError::ModelSlotNotFound)?
                .store(field_idx, next)?
        }
        ModelEditOp::SetEnumVariant { disc } if matches!(cur.tag_enum(), Some(ValTag::Enum)) => {
            let mut next = cur;
            next.data = disc;
            rt.get_model_slot_mut(slot_id)
                .ok_or(VmError::ModelSlotNotFound)?
                .store(field_idx, next)?
        }
        _ => return Err(VmError::TypeMismatch),
    };
    if !changed {
        return Ok((false, PostCommit::None));
    }
    rt.bump_revisions(view, slot_id, model_idx, u32::MAX)?;
    let (dyn_model, fallback_signals) = {
        let slot = rt
            .get_model_slot_mut(slot_id)
            .ok_or(VmError::ModelSlotNotFound)?;
        if let Some(dm) = slot.model.clone() {
            (Some(dm), Vec::new())
        } else {
            let sig = slot
                .fields
                .get(usize::from(field_idx))
                .and_then(|f| f.signal.clone())
                .into_iter()
                .collect();
            slot.clear_dirty();
            (None, sig)
        }
    };
    Ok((
        true,
        PostCommit::ModelUpdate {
            dyn_model,
            fallback_signals,
        },
    ))
}

#[allow(clippy::too_many_arguments)]
fn synthesize_default_slots(
    rt: &mut VmRuntime,
    world: &mut World,
    module_id: ModuleId,
    view: &ModuleView<'_>,
    schema: &ModelTypesSchema,
    ty_id: u16,
    out: &mut Vec<Val>,
    depth: usize,
) -> Result<(), VmError> {
    if depth > MAX_REFLECT_DEPTH {
        return Err(VmError::ResourceLimitExceeded);
    }
    let ty = schema
        .types
        .get(usize::from(ty_id))
        .ok_or(VmError::TypeMismatch)?;
    let d = depth + 1;
    match ty {
        ReflectType::Unit => {}
        ReflectType::Bool => out.push(Val::bool(false)),
        ReflectType::Char => out.push(Val::u32('a' as u32)),
        ReflectType::I8 | ReflectType::I16 | ReflectType::I32 | ReflectType::Isize => {
            out.push(Val::i32(0));
        }
        ReflectType::I64 | ReflectType::U64 | ReflectType::F64 => {
            out.push(Val::word(0));
            out.push(Val::word(0));
        }
        ReflectType::U8 | ReflectType::U16 | ReflectType::U32 | ReflectType::Usize => {
            out.push(Val::u32(0));
        }
        ReflectType::F32 => out.push(Val::f32(0.0)),
        ReflectType::Fixed => out.push(Val::fixed(Fixed::ZERO)),
        ReflectType::Color => out.push(Val::color(Color::rgba(0, 0, 0, 255))),
        ReflectType::ColorToken { slots } => {
            if *slots >= 2 {
                out.push(Val::u32(0));
                for _ in 1..*slots {
                    out.push(Val::UNIT);
                }
            } else {
                out.push(Val::builtin_color_token(ColorTokenId::Primary));
            }
        }
        ReflectType::Dimension { slots } => {
            if *slots >= 2 {
                out.push(Val::u32(2));
                for _ in 1..*slots {
                    out.push(Val::UNIT);
                }
            } else {
                out.push(Val::dimension_auto());
            }
        }
        ReflectType::Transition { inner_ty, .. } => {
            synthesize_default_slots(rt, world, module_id, view, schema, *inner_ty, out, d)?;
        }
        ReflectType::Entity => out.push(Val::UNIT),
        ReflectType::String => {
            let s = rt.alloc_string_slot(module_id, "")?;
            out.push(Val::string_slot(s));
        }
        ReflectType::StaticStr => {
            let empty_idx = (0..view.string_count())
                .find(|&i| view.get_str(i) == Some(""))
                .unwrap_or(0);
            out.push(Val::const_str(empty_idx));
        }
        ReflectType::Option { boxed, slots, .. } => {
            if *boxed {
                out.push(Val::NONE);
            } else {
                out.push(Val::u32(0));
                for _ in 1..*slots {
                    out.push(Val::UNIT);
                }
            }
        }
        ReflectType::Result {
            ok, boxed, slots, ..
        } => {
            if *boxed {
                synthesize_default_slots(rt, world, module_id, view, schema, *ok, out, d)?;
            } else {
                let start = out.len();
                out.push(Val::u32(0));
                synthesize_default_slots(rt, world, module_id, view, schema, *ok, out, d)?;
                while out.len() - start < usize::from(*slots) {
                    out.push(Val::UNIT);
                }
            }
        }
        ReflectType::Array {
            elem,
            len,
            elem_slots,
        } => {
            out.reserve((*len as usize).saturating_mul(usize::from(*elem_slots)));
            for _ in 0..*len {
                synthesize_default_slots(rt, world, module_id, view, schema, *elem, out, d)?;
            }
        }
        ReflectType::Vec {
            elem_slots,
            elem_owns,
            ..
        } => {
            let budget = rt.vm_limits.heap_bytes;
            let h = rt
                .heap
                .alloc(module_id, *elem_slots, *elem_owns, budget)
                .map_err(|t| trap_err(module_id, t))?;
            out.push(h);
        }
        ReflectType::CowSlice { elem, elem_slots } => {
            let elem_owns = type_owns_handles(schema, *elem, d);
            let budget = rt.vm_limits.heap_bytes;
            let h = rt
                .heap
                .alloc(module_id, *elem_slots, elem_owns, budget)
                .map_err(|t| trap_err(module_id, t))?;
            out.push(Val::u32(1));
            out.push(h);
            out.push(Val::UNIT);
        }
        ReflectType::Tuple { elems, .. } => {
            for &(e_ty, _) in elems {
                synthesize_default_slots(rt, world, module_id, view, schema, e_ty, out, d)?;
            }
        }
        ReflectType::Struct { fields, .. } => {
            for f in fields {
                synthesize_default_slots(rt, world, module_id, view, schema, f.ty, out, d)?;
            }
        }
        ReflectType::Enum {
            boxed,
            enum_type_id,
            slots,
            variants,
            ..
        } => {
            let Some(v0) = variants.first() else {
                for _ in 0..*slots {
                    out.push(Val::UNIT);
                }
                return Ok(());
            };
            if *boxed {
                let any_payload = variants.iter().any(|v| !v.fields.is_empty());
                if let Some(f) = v0.fields.first() {
                    let mut p = Vec::with_capacity(1);
                    synthesize_default_slots(rt, world, module_id, view, schema, f.ty, &mut p, d)?;
                    let inner = *p.first().ok_or(VmError::TypeMismatch)?;
                    let disc_u16 = u16::try_from(v0.disc).map_err(|_| VmError::TypeMismatch)?;
                    let packed = Val::enum_payload(disc_u16, inner).inspect_err(|_| {
                        rt.drop_value(module_id, inner);
                    })?;
                    out.push(packed);
                } else if any_payload {
                    let disc_u16 = u16::try_from(v0.disc).map_err(|_| VmError::TypeMismatch)?;
                    out.push(Val::enum_payload(disc_u16, Val::UNIT)?);
                } else {
                    let tid = if *enum_type_id == u16::MAX {
                        0
                    } else {
                        *enum_type_id
                    };
                    out.push(Val::enum_val(tid, v0.disc));
                }
            } else {
                let start = out.len();
                out.resize(start + usize::from(*slots), Val::UNIT);
                out[start] = Val::u32(v0.disc);
                for f in &v0.fields {
                    let mut fv = Vec::new();
                    synthesize_default_slots(rt, world, module_id, view, schema, f.ty, &mut fv, d)?;
                    let dst_start = start + usize::from(f.slot_offset);
                    out[dst_start..dst_start + fv.len()].copy_from_slice(&fv);
                }
            }
        }
        ReflectType::Opaque { name_str, slots } => {
            if view.get_str(*name_str) == Some("TextDocument") && *slots == 1 {
                let handle = <() as ModelRegistration<TextDocument>>::register(
                    world,
                    TextDocument::new(),
                    None,
                );
                let val = rt.put_native_value(module_id, handle)?;
                out.push(val);
            } else {
                for _ in 0..*slots {
                    out.push(Val::UNIT);
                }
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn synthesize_item_tree_defaults(
    rt: &mut VmRuntime,
    world: &mut World,
    module_id: ModuleId,
    view: &ModuleView<'_>,
    schema: Option<&ModelTypesSchema>,
    model_idx: u16,
    out: &mut Vec<Val>,
    depth: usize,
) -> Result<(), VmError> {
    if depth > mirui::core::model::DYN_MAX_DEPTH {
        return Err(VmError::ResourceLimitExceeded);
    }
    let model_view = view
        .iter_models()
        .nth(usize::from(model_idx))
        .flatten()
        .ok_or(bad_field(0))?;

    if let (Some(schema), Some(entry)) = (
        schema,
        schema.and_then(|s| s.models.get(usize::from(model_idx))),
    ) {
        let base = out.len();
        out.resize(base + usize::from(model_view.field_count), Val::UNIT);
        for i in 0..model_view.field_count {
            if let Some(f) = model_view.get_field(i) {
                out[base + usize::from(i)] = f.default_val;
            }
        }
        for lf in &entry.fields {
            if lf.is_synthetic() {
                continue;
            }
            let mut vals = Vec::with_capacity(usize::from(lf.slot_count));
            synthesize_default_slots(rt, world, module_id, view, schema, lf.ty, &mut vals, 0)?;
            let start = base + usize::from(lf.slot_offset);
            if vals.len() == usize::from(lf.slot_count)
                && let Some(dst) = out.get_mut(start..start + vals.len())
            {
                dst.copy_from_slice(&vals);
            } else {
                for v in vals {
                    rt.drop_value(module_id, v);
                }
            }
        }
    } else {
        for i in 0..model_view.field_count {
            let f = model_view.get_field(i).ok_or(bad_field(0))?;
            out.push(f.default_val);
        }
    }

    for child_entry in model_view.children() {
        if let (ModelChildKind::Model, child_model_idx) = ModelSchema::child_kind(child_entry) {
            synthesize_item_tree_defaults(
                rt,
                world,
                module_id,
                view,
                schema,
                child_model_idx,
                out,
                depth + 1,
            )?;
        }
    }
    Ok(())
}

// ------------------------------------------------ Reactive Model Collections

fn collection_push_default(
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
    if let Err(e) = synthesize_item_tree_defaults(
        rt,
        world,
        module_id,
        view,
        reflect,
        item_model_idx,
        &mut default_vals,
        0,
    ) {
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

fn collection_remove_index(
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

fn collection_remove_key(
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

fn collection_clear(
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
