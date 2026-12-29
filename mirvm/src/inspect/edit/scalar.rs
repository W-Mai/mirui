//! Width-checked scalar encoder and `--strip-reflection` fallback field editor.

use alloc::vec::Vec;

use mirui::types::{Color, Fixed};
use mirui_schema::color::ColorTokenId;

use super::PostCommit;
use crate::error::VmError;
use crate::format::ModuleView;
use crate::inspect::types::{DimensionKind, ModelEditOp, ScalarInput};
use crate::model::ModelSlotId;
use crate::reflect::ReflectType;
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::{Val, ValTag};

/// Width- and finiteness-checked encoder for single-slot scalar values shared
/// by both VM bytecode `DynamicModelSlot` editing and native host-singleton editing.
pub(in crate::inspect) fn encode_single_slot_scalar(
    ty: &ReflectType,
    input: ScalarInput,
) -> Result<Val, VmError> {
    match (ty, input) {
        (ReflectType::Bool, ScalarInput::Bool(b)) => Ok(Val::bool(b)),
        (ReflectType::Char, ScalarInput::Char(c)) => Ok(Val::u32(c as u32)),
        (ReflectType::Char, ScalarInput::Unsigned(u)) => {
            let c = u32::try_from(u)
                .ok()
                .and_then(char::from_u32)
                .ok_or(VmError::TypeMismatch)?;
            Ok(Val::u32(c as u32))
        }
        (ReflectType::I8, ScalarInput::Signed(v)) => {
            let v = i8::try_from(v).map_err(|_| VmError::TypeMismatch)?;
            Ok(Val::i32(i32::from(v)))
        }
        (ReflectType::I16, ScalarInput::Signed(v)) => {
            let v = i16::try_from(v).map_err(|_| VmError::TypeMismatch)?;
            Ok(Val::i32(i32::from(v)))
        }
        (ReflectType::I32 | ReflectType::Isize, ScalarInput::Signed(v)) => {
            let v = i32::try_from(v).map_err(|_| VmError::TypeMismatch)?;
            Ok(Val::i32(v))
        }
        (ReflectType::U8, ScalarInput::Unsigned(v)) => {
            let v = u8::try_from(v).map_err(|_| VmError::TypeMismatch)?;
            Ok(Val::u32(u32::from(v)))
        }
        (ReflectType::U16, ScalarInput::Unsigned(v)) => {
            let v = u16::try_from(v).map_err(|_| VmError::TypeMismatch)?;
            Ok(Val::u32(u32::from(v)))
        }
        (ReflectType::U32 | ReflectType::Usize, ScalarInput::Unsigned(v)) => {
            let v = u32::try_from(v).map_err(|_| VmError::TypeMismatch)?;
            Ok(Val::u32(v))
        }
        (ReflectType::F32, ScalarInput::Float(f)) => {
            if !f.is_finite() {
                return Err(VmError::TypeMismatch);
            }
            let f32_val = f as f32;
            if !f32_val.is_finite() {
                return Err(VmError::TypeMismatch);
            }
            Ok(Val::f32(f32_val))
        }
        (ReflectType::Fixed, ScalarInput::FixedBits(bits)) => {
            Ok(Val::fixed(Fixed::from_bits(bits)))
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
            Ok(Val::fixed(Fixed::from_bits(rounded)))
        }
        (ReflectType::Color, ScalarInput::Color { r, g, b, a }) => {
            Ok(Val::color(Color::rgba(r, g, b, a)))
        }
        _ => Err(VmError::TypeMismatch),
    }
}

pub(super) fn encode_scalar_for_type(
    ty: &ReflectType,
    input: ScalarInput,
) -> Result<Vec<Val>, VmError> {
    if let Ok(val) = encode_single_slot_scalar(ty, input) {
        return Ok(alloc::vec![val]);
    }
    match (ty, input) {
        (ReflectType::I64, ScalarInput::Signed(v)) => {
            let bits = v as u64;
            Ok(alloc::vec![
                Val::word(bits as u32),
                Val::word((bits >> 32) as u32)
            ])
        }
        (ReflectType::U64, ScalarInput::Unsigned(v)) => Ok(alloc::vec![
            Val::word(v as u32),
            Val::word((v >> 32) as u32)
        ]),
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
                    DimensionKind::Em => (4u32, Val::fixed(Fixed::from_bits(raw_bits))),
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
                    DimensionKind::Em => Val::dimension_em(Fixed::from_bits(raw_bits)),
                };
                Ok(alloc::vec![val])
            }
        }
        _ => Err(VmError::TypeMismatch),
    }
}

pub(super) fn apply_stripped_field_edit(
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
            let reflect_ty = match cur.tag_enum() {
                Some(ValTag::Bool) => ReflectType::Bool,
                Some(ValTag::I32) => ReflectType::I32,
                Some(ValTag::U32) => ReflectType::U32,
                Some(ValTag::F32) => ReflectType::F32,
                Some(ValTag::Fixed) => ReflectType::Fixed,
                Some(ValTag::Color) => ReflectType::Color,
                _ => return Err(VmError::TypeMismatch),
            };
            let next = encode_single_slot_scalar(&reflect_ty, input)?;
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
