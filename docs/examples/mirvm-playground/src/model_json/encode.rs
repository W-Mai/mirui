//! Recursive `mirvm::inspect` model tree JSON serializer.

use std::fmt::Write as _;

use mirui::types::Fixed;
use mirvm::inspect::{
    InspectedChild, InspectedField, InspectedValue, ModelNodeSnapshot,
    builtin_color_token_decl_names,
};
use mirvm::reflect::ReflectVariantStyle;

use crate::push_json_str;

/// Encode the full recursive `mirvm::inspect` model tree into JSON for `MirvmPlayground.vue`.
pub(crate) fn encode_model_tree_json(roots: &[ModelNodeSnapshot]) -> String {
    let mut out = String::with_capacity(2048);
    out.push_str("{\"color_tokens\":[");
    for (i, (_, name)) in builtin_color_token_decl_names().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_json_str(&mut out, name);
    }
    out.push_str("],\"nodes\":[");
    for (i, node) in roots.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        encode_node(&mut out, node);
    }
    out.push_str("]}");
    out
}

fn encode_node(out: &mut String, node: &ModelNodeSnapshot) {
    let _ = write!(
        out,
        "{{\"slot\":{},\"generation\":{},\"exported\":{},\"name\":",
        node.slot.0, node.generation, node.exported
    );
    push_json_str(out, &node.name);
    out.push_str(",\"fields\":[");
    for (i, field) in node.fields.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        encode_field(out, field);
    }
    out.push_str("],\"children\":[");
    for (i, child) in node.children.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        encode_child(out, child);
    }
    out.push_str("]}");
}

fn encode_field(out: &mut String, field: &InspectedField) {
    let path = format!("f:{}", field.index);
    let _ = write!(
        out,
        "{{\"index\":{},\"slot_offset\":{},\"slot_count\":{},\"observed\":{},\"persisted\":{},\"editable\":{},\"name\":",
        field.index,
        field.slot_offset,
        field.slot_count,
        field.observed,
        field.persisted,
        field.editable
    );
    push_json_str(out, &field.name);
    out.push_str(",\"type_name\":");
    push_json_str(out, &field.type_name);
    out.push_str(",\"path\":");
    push_json_str(out, &path);
    out.push_str(",\"value\":");
    encode_value(out, &field.value, &path);
    out.push('}');
}

fn encode_child(out: &mut String, child: &InspectedChild) {
    match child {
        InspectedChild::Model {
            child_idx,
            field_name,
            node,
        } => {
            let _ = write!(
                out,
                "{{\"kind\":\"model\",\"child_idx\":{child_idx},\"field_name\":"
            );
            push_json_str(out, field_name);
            out.push_str(",\"node\":");
            encode_node(out, node);
            out.push('}');
        }
        InspectedChild::List {
            child_idx,
            field_name,
            item_type,
            items,
        } => {
            let _ = write!(
                out,
                "{{\"kind\":\"list\",\"child_idx\":{child_idx},\"field_name\":"
            );
            push_json_str(out, field_name);
            out.push_str(",\"item_type\":");
            push_json_str(out, item_type);
            out.push_str(",\"items\":[");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                encode_node(out, item);
            }
            out.push_str("]}");
        }
        InspectedChild::Map {
            child_idx,
            field_name,
            key_type,
            item_type,
            entries,
        } => {
            let _ = write!(
                out,
                "{{\"kind\":\"map\",\"child_idx\":{child_idx},\"field_name\":"
            );
            push_json_str(out, field_name);
            out.push_str(",\"key_type\":");
            push_json_str(out, key_type);
            out.push_str(",\"item_type\":");
            push_json_str(out, item_type);
            out.push_str(",\"entries\":[");
            for (i, entry) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str("{\"raw_key_hex\":");
                push_hex_json_str(out, &entry.raw_key);
                out.push_str(",\"key_label\":");
                push_json_str(out, &entry.key_label);
                out.push_str(",\"key\":");
                encode_value(out, &entry.key, "");
                out.push_str(",\"node\":");
                encode_node(out, &entry.node);
                out.push('}');
            }
            out.push_str("]}");
        }
        InspectedChild::Set {
            child_idx,
            field_name,
            key_type,
            entries,
        } => {
            let _ = write!(
                out,
                "{{\"kind\":\"set\",\"child_idx\":{child_idx},\"field_name\":"
            );
            push_json_str(out, field_name);
            out.push_str(",\"key_type\":");
            push_json_str(out, key_type);
            out.push_str(",\"entries\":[");
            for (i, entry) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str("{\"raw_key_hex\":");
                push_hex_json_str(out, &entry.raw_key);
                out.push_str(",\"key_label\":");
                push_json_str(out, &entry.key_label);
                out.push_str(",\"key\":");
                encode_value(out, &entry.key, "");
                out.push('}');
            }
            out.push_str("]}");
        }
    }
}

fn push_hex_json_str(out: &mut String, bytes: &[u8]) {
    out.push('"');
    for &b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out.push('"');
}

fn join_path(prefix: &str, seg: &str) -> String {
    if prefix.is_empty() {
        String::from(seg)
    } else {
        format!("{prefix}/{seg}")
    }
}

fn encode_value(out: &mut String, val: &InspectedValue, path: &str) {
    match val {
        InspectedValue::Unit => out.push_str("{\"tag\":\"unit\"}"),
        InspectedValue::Bool(b) => {
            let _ = write!(out, "{{\"tag\":\"bool\",\"value\":{b}}}");
        }
        InspectedValue::Char(c) => {
            let mut buf = [0u8; 4];
            let s = c.encode_utf8(&mut buf);
            out.push_str("{\"tag\":\"char\",\"value\":");
            push_json_str(out, s);
            out.push('}');
        }
        InspectedValue::Signed { width, value } => {
            let (min, max) = width.signed_bounds().unwrap_or((i64::MIN, i64::MAX));
            out.push_str("{\"tag\":\"signed\",\"width\":");
            push_json_str(out, width.type_name());
            let _ = write!(
                out,
                ",\"value\":\"{value}\",\"min\":\"{min}\",\"max\":\"{max}\"}}"
            );
        }
        InspectedValue::Unsigned { width, value } => {
            let (min, max) = width.unsigned_bounds().unwrap_or((0, u64::MAX));
            out.push_str("{\"tag\":\"unsigned\",\"width\":");
            push_json_str(out, width.type_name());
            let _ = write!(
                out,
                ",\"value\":\"{value}\",\"min\":\"{min}\",\"max\":\"{max}\"}}"
            );
        }
        InspectedValue::Float {
            width, formatted, ..
        } => {
            out.push_str("{\"tag\":\"float\",\"width\":");
            push_json_str(out, width.type_name());
            out.push_str(",\"value\":");
            push_json_str(out, formatted);
            out.push('}');
        }
        InspectedValue::Fixed {
            raw_bits,
            formatted,
        } => {
            let _ = write!(
                out,
                "{{\"tag\":\"fixed\",\"raw_bits\":{raw_bits},\"value\":"
            );
            push_json_str(out, formatted);
            out.push('}');
        }
        InspectedValue::Color { r, g, b, a } => {
            let hex6 = format!("#{r:02x}{g:02x}{b:02x}");
            let hex8 = format!("#{r:02x}{g:02x}{b:02x}{a:02x}");
            let _ = write!(
                out,
                "{{\"tag\":\"color\",\"r\":{r},\"g\":{g},\"b\":{b},\"a\":{a},\"hex6\":"
            );
            push_json_str(out, &hex6);
            out.push_str(",\"hex8\":");
            push_json_str(out, &hex8);
            out.push('}');
        }
        InspectedValue::ColorToken {
            disc,
            name,
            custom_key,
        } => {
            let _ = write!(
                out,
                "{{\"tag\":\"color_token\",\"disc\":{disc},\"custom\":{},\"name\":",
                custom_key.is_some()
            );
            push_json_str(out, name);
            out.push('}');
        }
        InspectedValue::Dimension {
            kind,
            raw_bits,
            formatted,
        } => {
            let num = format!("{:.2}", Fixed::from_bits(*raw_bits).to_f32());
            out.push_str("{\"tag\":\"dimension\",\"kind\":");
            push_json_str(out, kind.as_str());
            let _ = write!(out, ",\"raw_bits\":{raw_bits},\"num\":");
            push_json_str(out, &num);
            out.push_str(",\"formatted\":");
            push_json_str(out, formatted);
            out.push('}');
        }
        InspectedValue::Entity { formatted, .. } => {
            out.push_str("{\"tag\":\"entity\",\"value\":");
            push_json_str(out, formatted);
            out.push('}');
        }
        InspectedValue::String(s) => {
            out.push_str("{\"tag\":\"string\",\"value\":");
            push_json_str(out, s);
            out.push('}');
        }
        InspectedValue::StaticStr(s) => {
            out.push_str("{\"tag\":\"static_str\",\"value\":");
            push_json_str(out, s);
            out.push('}');
        }
        InspectedValue::TextDocument {
            text,
            len,
            capacity,
        } => {
            let _ = write!(
                out,
                "{{\"tag\":\"text_document\",\"len\":{len},\"capacity\":"
            );
            match capacity {
                Some(cap) => {
                    let _ = write!(out, "{cap}");
                }
                None => out.push_str("null"),
            }
            out.push_str(",\"value\":");
            push_json_str(out, text);
            out.push('}');
        }
        InspectedValue::Option {
            is_some,
            inner_type,
            value,
        } => {
            let inner_path = join_path(path, "opt");
            let _ = write!(
                out,
                "{{\"tag\":\"option\",\"is_some\":{is_some},\"inner_type\":"
            );
            push_json_str(out, inner_type);
            out.push_str(",\"inner_path\":");
            push_json_str(out, &inner_path);
            out.push_str(",\"value\":");
            match value.as_deref() {
                Some(inner) if *is_some => encode_value(out, inner, &inner_path),
                _ => out.push_str("null"),
            }
            out.push('}');
        }
        InspectedValue::Result {
            is_ok,
            ok_type,
            err_type,
            value,
        } => {
            let inner_path = join_path(path, "res");
            let _ = write!(out, "{{\"tag\":\"result\",\"is_ok\":{is_ok},\"ok_type\":");
            push_json_str(out, ok_type);
            out.push_str(",\"err_type\":");
            push_json_str(out, err_type);
            out.push_str(",\"inner_path\":");
            push_json_str(out, &inner_path);
            out.push_str(",\"value\":");
            encode_value(out, value, &inner_path);
            out.push('}');
        }
        InspectedValue::Enum {
            type_name,
            disc,
            variant_name,
            style,
            variants,
            fields,
        } => {
            let style_str = match style {
                ReflectVariantStyle::Unit => "unit",
                ReflectVariantStyle::Tuple => "tuple",
                ReflectVariantStyle::Struct => "struct",
            };
            out.push_str("{\"tag\":\"enum\",\"type_name\":");
            push_json_str(out, type_name);
            let _ = write!(out, ",\"disc\":{disc},\"variant_name\":");
            push_json_str(out, variant_name);
            out.push_str(",\"style\":");
            push_json_str(out, style_str);
            out.push_str(",\"variants\":[");
            for (i, v) in variants.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let _ = write!(
                    out,
                    "{{\"disc\":{},\"has_payload\":{},\"name\":",
                    v.disc, v.has_payload
                );
                push_json_str(out, &v.name);
                out.push('}');
            }
            out.push_str("],\"fields\":[");
            for (i, f) in fields.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let sub_path = join_path(path, &format!("var:{i}"));
                let _ = write!(out, "{{\"editable\":{},\"name\":", f.editable);
                push_json_str(out, &f.name);
                out.push_str(",\"type_name\":");
                push_json_str(out, &f.type_name);
                out.push_str(",\"path\":");
                push_json_str(out, &sub_path);
                out.push_str(",\"value\":");
                encode_value(out, &f.value, &sub_path);
                out.push('}');
            }
            out.push_str("]}");
        }
        InspectedValue::Struct { type_name, fields } => {
            out.push_str("{\"tag\":\"struct\",\"type_name\":");
            push_json_str(out, type_name);
            out.push_str(",\"fields\":[");
            for (i, f) in fields.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let sub_path = join_path(path, &format!("s:{i}"));
                let _ = write!(out, "{{\"editable\":{},\"name\":", f.editable);
                push_json_str(out, &f.name);
                out.push_str(",\"type_name\":");
                push_json_str(out, &f.type_name);
                out.push_str(",\"path\":");
                push_json_str(out, &sub_path);
                out.push_str(",\"value\":");
                encode_value(out, &f.value, &sub_path);
                out.push('}');
            }
            out.push_str("]}");
        }
        InspectedValue::Tuple { elements } => {
            out.push_str("{\"tag\":\"tuple\",\"elements\":[");
            for (i, e) in elements.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let sub_path = join_path(path, &format!("t:{i}"));
                let _ = write!(out, "{{\"editable\":{},\"name\":", e.editable);
                push_json_str(out, &e.name);
                out.push_str(",\"type_name\":");
                push_json_str(out, &e.type_name);
                out.push_str(",\"path\":");
                push_json_str(out, &sub_path);
                out.push_str(",\"value\":");
                encode_value(out, &e.value, &sub_path);
                out.push('}');
            }
            out.push_str("]}");
        }
        InspectedValue::Array {
            elem_type,
            elements,
        } => {
            out.push_str("{\"tag\":\"array\",\"elem_type\":");
            push_json_str(out, elem_type);
            out.push_str(",\"elements\":[");
            for (i, elem) in elements.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let sub_path = join_path(path, &format!("a:{i}"));
                let _ = write!(out, "{{\"index\":{i},\"path\":");
                push_json_str(out, &sub_path);
                out.push_str(",\"value\":");
                encode_value(out, elem, &sub_path);
                out.push('}');
            }
            out.push_str("]}");
        }
        InspectedValue::Vec {
            elem_type,
            elements,
        } => {
            out.push_str("{\"tag\":\"vec\",\"elem_type\":");
            push_json_str(out, elem_type);
            out.push_str(",\"elements\":[");
            for (i, elem) in elements.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let sub_path = join_path(path, &format!("v:{i}"));
                let _ = write!(out, "{{\"index\":{i},\"path\":");
                push_json_str(out, &sub_path);
                out.push_str(",\"value\":");
                encode_value(out, elem, &sub_path);
                out.push('}');
            }
            out.push_str("]}");
        }
        InspectedValue::CowSlice {
            elem_type,
            is_owned,
            elements,
        } => {
            let _ = write!(
                out,
                "{{\"tag\":\"cow_slice\",\"is_owned\":{is_owned},\"elem_type\":"
            );
            push_json_str(out, elem_type);
            out.push_str(",\"elements\":[");
            for (i, elem) in elements.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let sub_path = join_path(path, &format!("v:{i}"));
                let _ = write!(out, "{{\"index\":{i},\"path\":");
                push_json_str(out, &sub_path);
                out.push_str(",\"value\":");
                encode_value(out, elem, &sub_path);
                out.push('}');
            }
            out.push_str("]}");
        }
        InspectedValue::Opaque { type_name, summary } => {
            out.push_str("{\"tag\":\"opaque\",\"type_name\":");
            push_json_str(out, type_name);
            out.push_str(",\"summary\":");
            push_json_str(out, summary);
            out.push('}');
        }
    }
}
