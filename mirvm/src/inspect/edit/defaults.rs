//! Deterministic default slot synthesis for `Option::Some`, `Result`,
//! `Enum` payload variants, `Vec::push`, and reactive collection items.

use alloc::vec::Vec;

use mirui::core::model::ModelRegistration;
use mirui::ecs::World;
use mirui::types::{Color, Fixed};
use mirui::ui::widgets::TextDocument;
use mirui_schema::color::ColorTokenId;

use super::ops::type_owns_handles;
use super::{EditCx, bad_field, trap_err};
use crate::error::VmError;
use crate::format::{ModelChildKind, ModelSchema, ModuleView};
use crate::reflect::{MAX_REFLECT_DEPTH, ModelTypesSchema, ReflectType};
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::Val;

impl<'a> EditCx<'a> {
    pub(super) fn synthesize_default_slots(
        &mut self,
        ty_id: u16,
        out: &mut Vec<Val>,
        depth: usize,
    ) -> Result<(), VmError> {
        let (module_id, view, schema) = (self.module_id, self.view, self.schema);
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
                self.synthesize_default_slots(*inner_ty, out, d)?;
            }
            ReflectType::Entity => out.push(Val::UNIT),
            ReflectType::String => {
                let s = self.rt.alloc_string_slot(module_id, "")?;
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
                    self.synthesize_default_slots(*ok, out, d)?;
                } else {
                    let start = out.len();
                    out.push(Val::u32(0));
                    self.synthesize_default_slots(*ok, out, d)?;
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
                    self.synthesize_default_slots(*elem, out, d)?;
                }
            }
            ReflectType::Vec {
                elem_slots,
                elem_owns,
                ..
            } => {
                let budget = self.rt.vm_limits.heap_bytes;
                let h = self
                    .rt
                    .heap
                    .alloc(module_id, *elem_slots, *elem_owns, budget)
                    .map_err(|t| trap_err(module_id, t))?;
                out.push(h);
            }
            ReflectType::CowSlice { elem, elem_slots } => {
                let elem_owns = type_owns_handles(schema, *elem, d);
                let budget = self.rt.vm_limits.heap_bytes;
                let h = self
                    .rt
                    .heap
                    .alloc(module_id, *elem_slots, elem_owns, budget)
                    .map_err(|t| trap_err(module_id, t))?;
                out.push(Val::u32(1));
                out.push(h);
                out.push(Val::UNIT);
            }
            ReflectType::Tuple { elems, .. } => {
                for &(e_ty, _) in elems {
                    self.synthesize_default_slots(e_ty, out, d)?;
                }
            }
            ReflectType::Struct { fields, .. } => {
                for f in fields {
                    self.synthesize_default_slots(f.ty, out, d)?;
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
                        self.synthesize_default_slots(f.ty, &mut p, d)?;
                        let inner = *p.first().ok_or(VmError::TypeMismatch)?;
                        let disc_u16 = u16::try_from(v0.disc).map_err(|_| VmError::TypeMismatch)?;
                        let packed = Val::enum_payload(disc_u16, inner).inspect_err(|_| {
                            self.rt.drop_value(module_id, inner);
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
                        self.synthesize_default_slots(f.ty, &mut fv, d)?;
                        let dst_start = start + usize::from(f.slot_offset);
                        out[dst_start..dst_start + fv.len()].copy_from_slice(&fv);
                    }
                }
            }
            ReflectType::Opaque { name_str, slots } => {
                if view.get_str(*name_str) == Some("TextDocument") && *slots == 1 {
                    let handle = <() as ModelRegistration<TextDocument>>::register(
                        self.world,
                        TextDocument::new(),
                        None,
                    );
                    let val = self.rt.put_native_value(module_id, handle)?;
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
}

pub(super) struct ItemSynthCx<'a> {
    pub(super) rt: &'a mut VmRuntime,
    pub(super) world: &'a mut World,
    pub(super) module_id: ModuleId,
    pub(super) view: &'a ModuleView<'a>,
    pub(super) schema: Option<&'a ModelTypesSchema>,
}

pub(super) fn synthesize_item_tree_defaults(
    cx: &mut ItemSynthCx<'_>,
    model_idx: u16,
    out: &mut Vec<Val>,
    depth: usize,
) -> Result<(), VmError> {
    let (module_id, view, schema) = (cx.module_id, cx.view, cx.schema);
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
            let mut edit_cx = EditCx {
                rt: cx.rt,
                world: cx.world,
                module_id,
                view,
                schema,
            };
            edit_cx.synthesize_default_slots(lf.ty, &mut vals, 0)?;
            let start = base + usize::from(lf.slot_offset);
            if vals.len() == usize::from(lf.slot_count)
                && let Some(dst) = out.get_mut(start..start + vals.len())
            {
                dst.copy_from_slice(&vals);
            } else {
                for v in vals {
                    cx.rt.drop_value(module_id, v);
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
            synthesize_item_tree_defaults(cx, child_model_idx, out, depth + 1)?;
        }
    }
    Ok(())
}
