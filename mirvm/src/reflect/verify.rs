//! Zero-heap-allocation static verifier for `SectionKind::ModelTypes`.

use crate::error::VerifyError;
use crate::format::{ModelChildKind, ModelSchema, ModuleView};

use super::codec::{Cursor, tag};
use super::{NO_REFLECT_STR, NO_REFLECT_TYPE, ReflectVariantStyle, field_flags};

/// Zero-heap-allocation static verifier for `SectionKind::ModelTypes`.
pub(crate) fn verify_model_types(view: &ModuleView<'_>) -> Result<(), VerifyError> {
    let bytes = view.model_types_bytes();
    if bytes.is_empty() {
        return Ok(());
    }
    let err = |index: u16| VerifyError::InvalidModelTypes { index };
    let mut cur = Cursor::new(bytes);
    let type_count = cur.u16().ok_or_else(|| err(0))?;
    let model_count = cur.u16().ok_or_else(|| err(0))?;
    if model_count != view.model_count() {
        return Err(err(0));
    }
    let string_count = view.string_count();
    let check_str = |s: u16, allow_none: bool, idx: u16| -> Result<(), VerifyError> {
        if (allow_none && s == NO_REFLECT_STR) || s < string_count {
            Ok(())
        } else {
            Err(err(idx))
        }
    };

    for idx in 0..type_count {
        let check_inlined = |child: u16| -> Result<(), VerifyError> {
            if child < idx { Ok(()) } else { Err(err(idx)) }
        };
        let check_indirect = |child: u16| -> Result<(), VerifyError> {
            if child < type_count {
                Ok(())
            } else {
                Err(err(idx))
            }
        };
        let t = cur.u8().ok_or_else(|| err(idx))?;
        match t {
            tag::UNIT
            | tag::BOOL
            | tag::CHAR
            | tag::I8
            | tag::I16
            | tag::I32
            | tag::I64
            | tag::ISIZE
            | tag::U8
            | tag::U16
            | tag::U32
            | tag::U64
            | tag::USIZE
            | tag::F32
            | tag::F64
            | tag::FIXED
            | tag::COLOR
            | tag::ENTITY
            | tag::STRING
            | tag::STATIC_STR => {}
            tag::COLOR_TOKEN | tag::DIMENSION => {
                let slots = cur.u16().ok_or_else(|| err(idx))?;
                if slots == 0 || slots > 4 {
                    return Err(err(idx));
                }
            }
            tag::TRANSITION => {
                let inner_ty = cur.u16().ok_or_else(|| err(idx))?;
                let _slots = cur.u16().ok_or_else(|| err(idx))?;
                check_inlined(inner_ty)?;
            }
            tag::OPTION => {
                let _boxed = cur.bool_u8().ok_or_else(|| err(idx))?;
                let inner = cur.u16().ok_or_else(|| err(idx))?;
                let _slots = cur.u16().ok_or_else(|| err(idx))?;
                check_inlined(inner)?;
            }
            tag::RESULT => {
                let _boxed = cur.bool_u8().ok_or_else(|| err(idx))?;
                let ok = cur.u16().ok_or_else(|| err(idx))?;
                let err_ty = cur.u16().ok_or_else(|| err(idx))?;
                let _slots = cur.u16().ok_or_else(|| err(idx))?;
                check_inlined(ok)?;
                check_inlined(err_ty)?;
            }
            tag::ARRAY => {
                let elem = cur.u16().ok_or_else(|| err(idx))?;
                let len = cur.u32().ok_or_else(|| err(idx))?;
                let elem_slots = cur.u16().ok_or_else(|| err(idx))?;
                check_inlined(elem)?;
                let total = u32::from(elem_slots)
                    .checked_mul(len)
                    .ok_or_else(|| err(idx))?;
                if u16::try_from(total).is_err() {
                    return Err(err(idx));
                }
            }
            tag::VEC => {
                let elem = cur.u16().ok_or_else(|| err(idx))?;
                let _elem_slots = cur.u16().ok_or_else(|| err(idx))?;
                let _elem_owns = cur.bool_u8().ok_or_else(|| err(idx))?;
                check_indirect(elem)?;
            }
            tag::COW_SLICE => {
                let elem = cur.u16().ok_or_else(|| err(idx))?;
                let _elem_slots = cur.u16().ok_or_else(|| err(idx))?;
                check_indirect(elem)?;
            }
            tag::TUPLE => {
                let slots = cur.u16().ok_or_else(|| err(idx))?;
                let count = cur.u16().ok_or_else(|| err(idx))?;
                for _ in 0..count {
                    let e_ty = cur.u16().ok_or_else(|| err(idx))?;
                    let off = cur.u16().ok_or_else(|| err(idx))?;
                    check_inlined(e_ty)?;
                    if off > slots {
                        return Err(err(idx));
                    }
                }
            }
            tag::STRUCT => {
                let name_str = cur.u16().ok_or_else(|| err(idx))?;
                let slots = cur.u16().ok_or_else(|| err(idx))?;
                let count = cur.u16().ok_or_else(|| err(idx))?;
                check_str(name_str, false, idx)?;
                for _ in 0..count {
                    let fname = cur.u16().ok_or_else(|| err(idx))?;
                    let fty = cur.u16().ok_or_else(|| err(idx))?;
                    let off = cur.u16().ok_or_else(|| err(idx))?;
                    check_str(fname, true, idx)?;
                    check_inlined(fty)?;
                    if off > slots {
                        return Err(err(idx));
                    }
                }
            }
            tag::ENUM => {
                let name_str = cur.u16().ok_or_else(|| err(idx))?;
                let _boxed = cur.bool_u8().ok_or_else(|| err(idx))?;
                let _enum_type_id = cur.u16().ok_or_else(|| err(idx))?;
                let slots = cur.u16().ok_or_else(|| err(idx))?;
                let vcount = cur.u16().ok_or_else(|| err(idx))?;
                check_str(name_str, false, idx)?;
                for _ in 0..vcount {
                    let vname = cur.u16().ok_or_else(|| err(idx))?;
                    let _disc = cur.u32().ok_or_else(|| err(idx))?;
                    let style = ReflectVariantStyle::from_u8(cur.u8().ok_or_else(|| err(idx))?)
                        .ok_or_else(|| err(idx))?;
                    let fcount = cur.u16().ok_or_else(|| err(idx))?;
                    check_str(vname, false, idx)?;
                    if style == ReflectVariantStyle::Unit && fcount != 0 {
                        return Err(err(idx));
                    }
                    for _ in 0..fcount {
                        let fname = cur.u16().ok_or_else(|| err(idx))?;
                        let fty = cur.u16().ok_or_else(|| err(idx))?;
                        let off = cur.u16().ok_or_else(|| err(idx))?;
                        check_str(fname, style != ReflectVariantStyle::Struct, idx)?;
                        check_inlined(fty)?;
                        if off > slots {
                            return Err(err(idx));
                        }
                    }
                }
            }
            tag::OPAQUE => {
                let name_str = cur.u16().ok_or_else(|| err(idx))?;
                let _slots = cur.u16().ok_or_else(|| err(idx))?;
                check_str(name_str, false, idx)?;
            }
            _ => return Err(err(idx)),
        }
    }

    let mut model_iter = view.iter_models();
    for midx in 0..model_count {
        let model_view = model_iter.next().flatten().ok_or_else(|| err(midx))?;
        let field_count = cur.u16().ok_or_else(|| err(midx))?;
        for _ in 0..field_count {
            let name_str = cur.u16().ok_or_else(|| err(midx))?;
            let flags = cur.u8().ok_or_else(|| err(midx))?;
            let slot_offset = cur.u16().ok_or_else(|| err(midx))?;
            let slot_count = cur.u16().ok_or_else(|| err(midx))?;
            let ty = cur.u16().ok_or_else(|| err(midx))?;
            check_str(name_str, false, midx)?;
            if (flags & !field_flags::ALL) != 0 || ty >= type_count {
                return Err(err(midx));
            }
            let end = slot_offset
                .checked_add(slot_count)
                .ok_or_else(|| err(midx))?;
            if end > model_view.field_count {
                return Err(err(midx));
            }
        }
        let child_count = cur.u16().ok_or_else(|| err(midx))?;
        if child_count != model_view.child_count {
            return Err(err(midx));
        }
        for cidx in 0..child_count {
            let field_name_str = cur.u16().ok_or_else(|| err(midx))?;
            let key_ty = cur.u16().ok_or_else(|| err(midx))?;
            check_str(field_name_str, true, midx)?;
            let entry = model_view.get_child(cidx).ok_or_else(|| err(midx))?;
            let (kind, _) = ModelSchema::child_kind(entry);
            match kind {
                ModelChildKind::Model | ModelChildKind::List => {
                    if key_ty != NO_REFLECT_TYPE {
                        return Err(err(midx));
                    }
                }
                ModelChildKind::Map | ModelChildKind::Set => {
                    if key_ty >= type_count {
                        return Err(err(midx));
                    }
                }
            }
        }
    }

    if !cur.is_eof() {
        return Err(err(model_count));
    }
    Ok(())
}
