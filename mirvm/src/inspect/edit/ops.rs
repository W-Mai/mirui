//! Reflected mutation operations (`SetScalar`, `SetString`, `SetOptionSome`,
//! `SetResultOk`, `SetEnumVariant`, and `Vec`/`CowSlice` push/remove/clear).

use alloc::vec::Vec;

use super::path::{read_loc, write_loc};
use super::scalar::encode_scalar_for_type;
use super::{EditCx, Loc, bad_field, trap_err};
use crate::error::VmError;
use crate::inspect::types::ModelEditOp;
use crate::model::ModelSlotId;
use crate::reflect::{MAX_REFLECT_DEPTH, ModelTypesSchema, ReflectType};
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::{RefRegion, Val, ValTag};

impl<'a> EditCx<'a> {
    pub(super) fn apply_reflected_op(
        &mut self,
        slot_id: ModelSlotId,
        loc: Loc,
        ty_id: u16,
        op: ModelEditOp,
    ) -> Result<bool, VmError> {
        let (module_id, view, schema) = (self.module_id, self.view, self.schema);
        let ty = schema
            .types
            .get(usize::from(ty_id))
            .ok_or(VmError::TypeMismatch)?;
        if let ReflectType::Transition { inner_ty, .. } = ty {
            return self.apply_reflected_op(slot_id, loc, *inner_ty, op);
        }

        match op {
            ModelEditOp::SetScalar(input) => {
                let vals = encode_scalar_for_type(ty, input)?;
                write_loc(self.rt, module_id, slot_id, loc, &vals)
            }
            ModelEditOp::SetString(new_text) => {
                if !matches!(ty, ReflectType::String) {
                    return Err(VmError::TypeMismatch);
                }
                let cur = read_loc(self.rt, module_id, slot_id, loc)?;
                let v0 = *cur.first().ok_or(VmError::TypeMismatch)?;
                if let Ok(str_slot) = v0.as_string_slot() {
                    return self
                        .rt
                        .string_assign_in_place(module_id, str_slot, &new_text);
                }
                if v0.tag_enum() == Some(ValTag::ConstStr)
                    && view.get_str(v0.flags) == Some(new_text.as_str())
                {
                    return Ok(false);
                }
                let new_slot = self.rt.alloc_string_slot(module_id, &new_text)?;
                match write_loc(
                    self.rt,
                    module_id,
                    slot_id,
                    loc,
                    &[Val::string_slot(new_slot)],
                ) {
                    Ok(changed) => Ok(changed),
                    Err(e) => {
                        self.rt.drop_value(module_id, Val::string_slot(new_slot));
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
                let cur = read_loc(self.rt, module_id, slot_id, loc)?;
                let v0 = *cur.first().ok_or(VmError::TypeMismatch)?;
                if *boxed {
                    let is_some = !v0.is_none();
                    if is_some == want_some {
                        return Ok(false);
                    }
                    if !want_some {
                        return write_loc(self.rt, module_id, slot_id, loc, &[Val::NONE]);
                    }
                    let mut def = Vec::with_capacity(1);
                    self.synthesize_default_slots(*inner, &mut def, 0)?;
                    if def.len() != 1 {
                        return Err(VmError::TypeMismatch);
                    }
                    write_loc(self.rt, module_id, slot_id, loc, &def)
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
                        self.synthesize_default_slots(*inner, &mut next, 0)?;
                        next.resize(usize::from(*slots), Val::UNIT);
                    }
                    write_loc(self.rt, module_id, slot_id, loc, &next)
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
                let cur = read_loc(self.rt, module_id, slot_id, loc)?;
                let v0 = *cur.first().ok_or(VmError::TypeMismatch)?;
                let is_ok = v0.data == 0;
                if is_ok == want_ok {
                    return Ok(false);
                }
                let mut next = Vec::with_capacity(usize::from(*slots));
                next.push(Val::u32(if want_ok { 0 } else { 1 }));
                let payload_ty = if want_ok { *ok } else { *err };
                self.synthesize_default_slots(payload_ty, &mut next, 0)?;
                next.resize(usize::from(*slots), Val::UNIT);
                write_loc(self.rt, module_id, slot_id, loc, &next)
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
                let cur = read_loc(self.rt, module_id, slot_id, loc)?;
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
                        self.synthesize_default_slots(f.ty, &mut p, 0)?;
                        let inner = *p.first().ok_or(VmError::TypeMismatch)?;
                        let disc_u16 = u16::try_from(disc).map_err(|_| VmError::TypeMismatch)?;
                        match Val::enum_payload(disc_u16, inner) {
                            Ok(packed) => packed,
                            Err(e) => {
                                self.rt.drop_value(module_id, inner);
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
                    write_loc(self.rt, module_id, slot_id, loc, &[new_val])
                } else {
                    let mut next = alloc::vec![Val::UNIT; usize::from(*slots)];
                    if let Some(first) = next.first_mut() {
                        *first = Val::u32(disc);
                    }
                    for f in &target_variant.fields {
                        let mut f_vals = Vec::new();
                        self.synthesize_default_slots(f.ty, &mut f_vals, 0)?;
                        let start = usize::from(f.slot_offset);
                        let end = start + f_vals.len();
                        if let Some(dst) = next.get_mut(start..end) {
                            dst.copy_from_slice(&f_vals);
                        } else {
                            for v in f_vals {
                                self.rt.drop_value(module_id, v);
                            }
                            return Err(VmError::TypeMismatch);
                        }
                    }
                    write_loc(self.rt, module_id, slot_id, loc, &next)
                }
            }
            ModelEditOp::VecPushDefault => {
                let (vec_handle, elem_ty, elem_slots, elem_owns) = match ty {
                    ReflectType::Vec {
                        elem,
                        elem_slots,
                        elem_owns,
                    } => {
                        let h = ensure_vec_allocated(
                            self.rt,
                            module_id,
                            slot_id,
                            loc,
                            *elem_slots,
                            *elem_owns,
                        )?;
                        (h, *elem, *elem_slots, *elem_owns)
                    }
                    ReflectType::CowSlice { elem, elem_slots } => {
                        let h = self.ensure_cow_owned(slot_id, loc, *elem, *elem_slots)?;
                        let (_, _, owns) = self
                            .rt
                            .heap
                            .shape(module_id, h)
                            .map_err(|t| trap_err(module_id, t))?;
                        (h, *elem, *elem_slots, owns)
                    }
                    _ => return Err(VmError::TypeMismatch),
                };
                let mut elem_vals = Vec::with_capacity(usize::from(elem_slots));
                self.synthesize_default_slots(elem_ty, &mut elem_vals, 0)?;
                let budget = self.rt.vm_limits.heap_bytes;
                if let Err(trap) = self.rt.heap.push(module_id, vec_handle, &elem_vals, budget) {
                    if elem_owns {
                        for v in elem_vals {
                            self.rt.drop_value(module_id, v);
                        }
                    }
                    return Err(trap_err(module_id, trap));
                }
                Ok(true)
            }
            ModelEditOp::VecRemove { index } => {
                let (vec_handle, elem_slots) = match ty {
                    ReflectType::Vec { elem_slots, .. } => {
                        let cur = read_loc(self.rt, module_id, slot_id, loc)?;
                        (*cur.first().ok_or(VmError::TypeMismatch)?, *elem_slots)
                    }
                    ReflectType::CowSlice { elem, elem_slots } => {
                        let h = self.ensure_cow_owned(slot_id, loc, *elem, *elem_slots)?;
                        (h, *elem_slots)
                    }
                    _ => return Err(VmError::TypeMismatch),
                };
                let mut removed = alloc::vec![Val::UNIT; usize::from(elem_slots)];
                self.rt
                    .heap
                    .remove(module_id, vec_handle, index, &mut removed)
                    .map_err(|t| trap_err(module_id, t))?;
                for v in removed {
                    self.rt.drop_value(module_id, v);
                }
                Ok(true)
            }
            ModelEditOp::VecClear => {
                let vec_handle = match ty {
                    ReflectType::Vec { .. } => {
                        let cur = read_loc(self.rt, module_id, slot_id, loc)?;
                        *cur.first().ok_or(VmError::TypeMismatch)?
                    }
                    ReflectType::CowSlice { elem, elem_slots } => {
                        self.ensure_cow_owned(slot_id, loc, *elem, *elem_slots)?
                    }
                    _ => return Err(VmError::TypeMismatch),
                };
                let Ok((len, _, _)) = self.rt.heap.shape(module_id, vec_handle) else {
                    return Ok(false);
                };
                if len == 0 {
                    return Ok(false);
                }
                let (idx, owns, mut old_data) = self
                    .rt
                    .heap
                    .take_for_clear(module_id, vec_handle)
                    .map_err(|t| trap_err(module_id, t))?;
                if owns {
                    for v in old_data.drain(..) {
                        self.rt.drop_value(module_id, v);
                    }
                } else {
                    old_data.clear();
                }
                self.rt.heap.restore(idx, old_data);
                Ok(true)
            }
            _ => Err(VmError::TypeMismatch),
        }
    }

    pub(super) fn ensure_cow_owned(
        &mut self,
        slot_id: ModelSlotId,
        loc: Loc,
        elem_ty: u16,
        elem_slots: u16,
    ) -> Result<Val, VmError> {
        let (module_id, view, schema) = (self.module_id, self.view, self.schema);
        let cur = read_loc(self.rt, module_id, slot_id, loc)?;
        if cur.len() < 3 {
            return Err(VmError::TypeMismatch);
        }
        if cur[0].data != 0 && self.rt.heap.shape(module_id, cur[1]).is_ok() {
            return Ok(cur[1]);
        }
        let elem_owns = type_owns_handles(schema, elem_ty, 0);
        let budget = self.rt.vm_limits.heap_bytes;
        let handle = self
            .rt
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
                if let Err(trap) = self.rt.heap.push(module_id, handle, &elem_buf, budget) {
                    self.rt.drop_value(module_id, handle);
                    return Err(trap_err(module_id, trap));
                }
            }
        }
        write_loc(
            self.rt,
            module_id,
            slot_id,
            loc,
            &[Val::u32(1), handle, Val::UNIT],
        )?;
        Ok(handle)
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

pub(super) fn type_owns_handles(schema: &ModelTypesSchema, ty_id: u16, depth: usize) -> bool {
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
