//! Path-addressed safe mutation engine (`VmRuntime::edit_model`) with strict
//! width/range checking, handle drop accounting, reactive `DynModel` / `Signal`
//! publication, `ModelWatch` revision bumping, and `#[persist]` dirty marking.

mod collections;
mod defaults;
mod ops;
mod path;
pub(super) mod scalar;

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

use mirui::core::model::DynModel;
use mirui::ecs::World;
use mirui::ui::widgets::text_document::TextDocumentHandle;

use self::collections::{
    collection_clear, collection_push_default, collection_remove_index, collection_remove_key,
};
use self::path::read_loc;
use self::scalar::apply_stripped_field_edit;
use super::types::{FieldPathSeg, ModelEditOp, ModelEditTarget};
use crate::error::{TrapCode, TrapInfo, VmError};
use crate::format::ModuleView;
use crate::reflect::{ModelTypesSchema, ReflectType};
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::Val;

pub(super) struct EditCx<'a> {
    pub(super) rt: &'a mut VmRuntime,
    pub(super) world: &'a mut World,
    pub(super) module_id: ModuleId,
    pub(super) view: &'a ModuleView<'a>,
    pub(super) schema: &'a ModelTypesSchema,
}

pub(super) const fn bad_field(index: u16) -> VmError {
    VmError::InvalidField { index }
}

pub(super) fn trap_err(module_id: ModuleId, code: TrapCode) -> VmError {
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
pub(super) enum Loc {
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

pub(super) enum PostCommit {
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

        let mut cx = EditCx {
            rt,
            world,
            module_id,
            view: &view,
            schema,
        };
        for &seg in &target.path[1..] {
            let (next_loc, next_ty) = cx.step_path(target.slot, loc, cur_ty_id, seg)?;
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
            let cur_vals = read_loc(cx.rt, module_id, target.slot, loc)?;
            let v0 = cur_vals.first().copied().ok_or(VmError::TypeMismatch)?;
            let rc = cx
                .rt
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

        let changed = cx.apply_reflected_op(target.slot, loc, cur_ty_id, op)?;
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
                if handle.capacity().is_some_and(|cap| text.len() > cap) {
                    handle.set_capacity(text.len())?;
                }
                handle.set_text(&text)
            });
            res.map(|()| true)
                .map_err(|_| VmError::ResourceLimitExceeded)
        }
    }
}
