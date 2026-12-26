//! Reflected `ReflectType` value decoder (scalars, enums, structs, arrays, `Vec`, `TextDocument`).

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use mirui::types::Fixed;
use mirui::ui::theme::ColorTokenKey;
use mirui::ui::widgets::TextDocument;
use mirui::ui::widgets::text_document::TextDocumentHandle;

use super::ReadCx;
use super::raw::{decode_1slot_color_token, decode_1slot_dimension, format_f32, format_f64};
use crate::inspect::types::{
    DimensionKind, FloatWidth, InspectedEnumVariant, InspectedNamedValue, InspectedValue, IntWidth,
    builtin_color_token_decl_names,
};
use crate::reflect::{
    MAX_REFLECT_DEPTH, ModelTypesSchema, NO_REFLECT_STR, ReflectType, ReflectVariantStyle,
};
use crate::val::{HandleKind, RefRegion, Val, ValTag};

impl<'a> ReadCx<'a> {
    pub(super) fn decode_value(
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
                        4 => (
                            DimensionKind::Em,
                            payload,
                            format!("{}em", Fixed::from_bits(payload)),
                        ),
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

    pub(super) fn read_str_val(&self, v: Val) -> String {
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
}
