//! Path segment navigation (`step_path`), slot/heap reads & writes, and
//! owned handle drop accounting.

use alloc::vec::Vec;

use super::{EditCx, Loc, bad_field, trap_err};
use crate::error::{TrapCode, VmError};
use crate::inspect::types::FieldPathSeg;
use crate::model::ModelSlotId;
use crate::reflect::ReflectType;
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::{Val, ValTag};

impl<'a> EditCx<'a> {
    pub(super) fn step_path(
        &mut self,
        slot_id: ModelSlotId,
        loc: Loc,
        ty_id: u16,
        seg: FieldPathSeg,
    ) -> Result<(Loc, u16), VmError> {
        let (module_id, schema) = (self.module_id, self.schema);
        let ty = schema
            .types
            .get(usize::from(ty_id))
            .ok_or(VmError::TypeMismatch)?;
        // Unwrap `Transition` wrapper transparently for struct/variant path steps.
        if let ReflectType::Transition { inner_ty, .. } = ty {
            return self.step_path(slot_id, loc, *inner_ty, seg);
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
                let cur = read_loc(self.rt, module_id, slot_id, loc)?;
                let vec_handle = *cur.first().ok_or(VmError::TypeMismatch)?;
                let (len, _, _) = self
                    .rt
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
                let vec_handle = self.ensure_cow_owned(slot_id, loc, *elem, *elem_slots)?;
                let (len, _, _) = self
                    .rt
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
                let cur = read_loc(self.rt, module_id, slot_id, loc)?;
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
                let cur = read_loc(self.rt, module_id, slot_id, loc)?;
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
                let cur = read_loc(self.rt, module_id, slot_id, loc)?;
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

pub(super) fn read_loc(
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

pub(super) fn write_loc(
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

pub(super) fn drop_replaced_handles(
    rt: &mut VmRuntime,
    module_id: ModuleId,
    old: &[Val],
    new: &[Val],
) {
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
