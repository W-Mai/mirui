//! `ModelMap` / `ModelSet` collection key decoder and formatter.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use mirui::types::Fixed;

use super::ReadCx;
use super::raw::decode_raw_val;
use crate::format::KeyPart;
use crate::inspect::types::{InspectedNamedValue, InspectedValue};
use crate::reflect::{MAX_REFLECT_DEPTH, ModelTypesSchema, NO_REFLECT_STR, ReflectType};
use crate::val::Val;

impl<'a> ReadCx<'a> {
    pub(super) fn decode_collection_key(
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

pub(super) fn format_key_parts_type(key_parts: &[u8]) -> String {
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
