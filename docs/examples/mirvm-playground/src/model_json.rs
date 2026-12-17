//! Zero-dependency JSON encoder and path-edit dispatcher bridging
//! `mirvm::inspect` to the Web Playground (`MirvmPlayground.vue`) and tests.

use std::fmt::Write as _;

use mirui::app::{App, RendererFactory};
use mirui::surface::Surface;
use mirui::types::Fixed;
use mirvm::inspect::{
    DimensionKind, FieldPathSeg, InspectedChild, InspectedField, InspectedValue, ModelEditOp,
    ModelEditTarget, ModelNodeSnapshot, ScalarInput, builtin_color_token_decl_names,
};
use mirvm::reflect::ReflectVariantStyle;
use mirvm::{MirvmAppExt, ModelSlotId, ModuleId};

use crate::push_json_str;

/// Format a concise `(kind, display_value, editable)` summary for flat legacy views
/// (`layout_tree_json` VM component inspector and `model_state_json`).
pub(crate) fn summarize_value(
    val: &InspectedValue,
    editable: bool,
) -> (&'static str, String, bool) {
    match val {
        InspectedValue::Unit => ("()", String::from("()"), false),
        InspectedValue::Bool(b) => ("bool", format!("{b}"), editable),
        InspectedValue::Char(c) => ("char", c.to_string(), editable),
        InspectedValue::Signed { width, value } => {
            (width.type_name(), format!("{value}"), editable)
        }
        InspectedValue::Unsigned { width, value } => {
            (width.type_name(), format!("{value}"), editable)
        }
        InspectedValue::Float {
            width, formatted, ..
        } => (width.type_name(), formatted.clone(), editable),
        InspectedValue::Fixed { formatted, .. } => ("Fixed", formatted.clone(), editable),
        InspectedValue::Color { r, g, b, a } => {
            ("Color", format!("#{r:02x}{g:02x}{b:02x}{a:02x}"), editable)
        }
        InspectedValue::ColorToken { name, .. } => ("ColorToken", name.clone(), editable),
        InspectedValue::Dimension { formatted, .. } => ("Dimension", formatted.clone(), editable),
        InspectedValue::Entity { formatted, .. } => ("Entity", formatted.clone(), false),
        InspectedValue::String(s) => ("String", s.clone(), editable),
        InspectedValue::StaticStr(s) => ("&str", s.clone(), false),
        InspectedValue::TextDocument { text, .. } => ("TextDocument", text.clone(), editable),
        InspectedValue::Option { is_some, value, .. } => {
            if *is_some && let Some(inner) = value.as_deref() {
                let (_, inner_str, _) = summarize_value(inner, false);
                ("Option", format!("Some({inner_str})"), editable)
            } else {
                ("Option", String::from("None"), editable)
            }
        }
        InspectedValue::Result { is_ok, value, .. } => {
            let (_, inner_str, _) = summarize_value(value, false);
            let tag = if *is_ok { "Ok" } else { "Err" };
            ("Result", format!("{tag}({inner_str})"), editable)
        }
        InspectedValue::Enum {
            variant_name,
            disc,
            fields,
            ..
        } => {
            if fields.is_empty() {
                let s = if variant_name.is_empty() {
                    format!("#{disc}")
                } else {
                    variant_name.clone()
                };
                ("enum", s, editable)
            } else {
                ("enum", format!("{variant_name}(…)"), editable)
            }
        }
        InspectedValue::Struct {
            type_name, fields, ..
        } => (
            "struct",
            format!("{type_name} {{{}}}", fields.len()),
            editable,
        ),
        InspectedValue::Tuple { elements } => {
            ("tuple", format!("({} elems)", elements.len()), editable)
        }
        InspectedValue::Array { elements, .. } => {
            ("array", format!("[{}]", elements.len()), editable)
        }
        InspectedValue::Vec { elements, .. } => {
            ("Vec", format!("len {}", elements.len()), editable)
        }
        InspectedValue::CowSlice { elements, .. } => {
            ("Cow", format!("len {}", elements.len()), false)
        }
        InspectedValue::Opaque {
            type_name, summary, ..
        } => {
            let label = if summary.is_empty() {
                type_name.clone()
            } else {
                summary.clone()
            };
            ("Opaque", label, false)
        }
    }
}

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

fn decode_hex_bytes(hex: &str) -> Option<Vec<u8>> {
    let s = hex.trim();
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let pair = core::str::from_utf8(&bytes[i..i + 2]).ok()?;
        out.push(u8::from_str_radix(pair, 16).ok()?);
        i += 2;
    }
    Some(out)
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
                "{{\"tag\":\"text_document\",\"len\":{len},\"capacity\":{capacity},\"value\":"
            );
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

pub(crate) fn parse_hex_color(raw: &str) -> Option<(u8, u8, u8, u8)> {
    let hex = raw.trim().strip_prefix('#')?;
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some((r, g, b, 255))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some((r, g, b, a))
        }
        _ => None,
    }
}

fn parse_path_segments(spec: &str) -> Option<Vec<FieldPathSeg>> {
    if spec.is_empty() {
        return Some(Vec::new());
    }
    let mut segs = Vec::new();
    for part in spec.split('/') {
        let seg = if part == "opt" {
            FieldPathSeg::OptionPayload
        } else if part == "res" {
            FieldPathSeg::ResultPayload
        } else if let Some(rest) = part.strip_prefix("f:") {
            FieldPathSeg::Field(rest.parse::<u16>().ok()?)
        } else if let Some(rest) = part.strip_prefix("off:") {
            FieldPathSeg::SlotOffset(rest.parse::<u16>().ok()?)
        } else if let Some(rest) = part.strip_prefix("s:") {
            FieldPathSeg::StructField(rest.parse::<u16>().ok()?)
        } else if let Some(rest) = part.strip_prefix("t:") {
            FieldPathSeg::TupleIndex(rest.parse::<u16>().ok()?)
        } else if let Some(rest) = part.strip_prefix("a:") {
            FieldPathSeg::ArrayIndex(rest.parse::<u32>().ok()?)
        } else if let Some(rest) = part.strip_prefix("v:") {
            FieldPathSeg::VecIndex(rest.parse::<u32>().ok()?)
        } else {
            let rest = part.strip_prefix("var:")?;
            FieldPathSeg::VariantField(rest.parse::<u16>().ok()?)
        };
        segs.push(seg);
    }
    Some(segs)
}

fn parse_dimension_input(raw: &str) -> Option<ScalarInput> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("auto") {
        return Some(ScalarInput::Dimension {
            kind: DimensionKind::Auto,
            raw_bits: 0,
        });
    }
    if s.eq_ignore_ascii_case("content") {
        return Some(ScalarInput::Dimension {
            kind: DimensionKind::Content,
            raw_bits: 0,
        });
    }
    if let Some((kind_part, val_part)) = s.split_once(':') {
        let f = val_part
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())?;
        let raw_bits = Fixed::from_f32(f).to_bits();
        let kind = if kind_part.trim().eq_ignore_ascii_case("px") {
            DimensionKind::Px
        } else if kind_part.trim().eq_ignore_ascii_case("percent") || kind_part.trim() == "%" {
            DimensionKind::Percent
        } else {
            return None;
        };
        return Some(ScalarInput::Dimension { kind, raw_bits });
    }
    if let Some(num) = s.strip_suffix('%') {
        let f = num.trim().parse::<f32>().ok().filter(|v| v.is_finite())?;
        return Some(ScalarInput::Dimension {
            kind: DimensionKind::Percent,
            raw_bits: Fixed::from_f32(f).to_bits(),
        });
    }
    let num = s.strip_suffix("px").unwrap_or(s).trim();
    let f = num.parse::<f32>().ok().filter(|v| v.is_finite())?;
    Some(ScalarInput::Dimension {
        kind: DimensionKind::Px,
        raw_bits: Fixed::from_f32(f).to_bits(),
    })
}

/// Parse a compact `(path_spec, op_kind, raw_value)` edit request from WASM / tests
/// and apply it through `MirvmAppExt::edit_model`.
pub(crate) fn parse_and_apply_edit<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    module_id: ModuleId,
    slot: u32,
    generation: i64,
    path_spec: &str,
    op_kind: &str,
    raw_value: &str,
) -> bool {
    let slot_id = ModelSlotId(slot);
    let gen_opt = u32::try_from(generation).ok();

    if let Some(child_rest) = path_spec.strip_prefix("c:") {
        let Some(child_idx) = child_rest.parse::<u16>().ok() else {
            return false;
        };
        let target = ModelEditTarget::slot_only(slot_id, gen_opt);
        let op = match op_kind {
            "col_push" => ModelEditOp::CollectionPushDefault {
                child_idx,
                key: None,
            },
            "col_push_key" => ModelEditOp::CollectionPushDefault {
                child_idx,
                key: Some(String::from(raw_value)),
            },
            "col_remove_idx" => {
                let Some(index) = raw_value.trim().parse::<u32>().ok() else {
                    return false;
                };
                ModelEditOp::CollectionRemoveIndex { child_idx, index }
            }
            "col_remove_key" => {
                let Some(raw_key) = decode_hex_bytes(raw_value) else {
                    return false;
                };
                ModelEditOp::CollectionRemoveKey { child_idx, raw_key }
            }
            "col_clear" => ModelEditOp::CollectionClear { child_idx },
            _ => return false,
        };
        return app.edit_model(module_id, &target, op).unwrap_or(false);
    }

    let Some(path) = parse_path_segments(path_spec) else {
        return false;
    };
    let target = ModelEditTarget {
        slot: slot_id,
        generation: gen_opt,
        path,
    };
    let trimmed = raw_value.trim();
    let op = match op_kind {
        "bool" => ModelEditOp::SetScalar(ScalarInput::Bool(trimmed == "true" || trimmed == "1")),
        "char" => {
            let Some(ch) = raw_value.chars().next() else {
                return false;
            };
            ModelEditOp::SetScalar(ScalarInput::Char(ch))
        }
        "signed" => {
            let Some(v) = trimmed.parse::<i64>().ok() else {
                return false;
            };
            ModelEditOp::SetScalar(ScalarInput::Signed(v))
        }
        "unsigned" => {
            let Some(v) = trimmed.parse::<u64>().ok() else {
                return false;
            };
            ModelEditOp::SetScalar(ScalarInput::Unsigned(v))
        }
        "float" => {
            let Some(f) = trimmed.parse::<f64>().ok().filter(|v| v.is_finite()) else {
                return false;
            };
            ModelEditOp::SetScalar(ScalarInput::Float(f))
        }
        "fixed" => {
            let Some(f) = trimmed.parse::<f64>().ok().filter(|v| v.is_finite()) else {
                return false;
            };
            ModelEditOp::SetScalar(ScalarInput::FixedFloat(f))
        }
        "color" => {
            let Some((r, g, b, a)) = parse_hex_color(trimmed) else {
                return false;
            };
            ModelEditOp::SetScalar(ScalarInput::Color { r, g, b, a })
        }
        "color_token" => {
            let disc = trimmed.parse::<u32>().ok().or_else(|| {
                builtin_color_token_decl_names()
                    .find(|(_, name)| name.eq_ignore_ascii_case(trimmed))
                    .map(|(d, _)| d)
            });
            let Some(disc) = disc else {
                return false;
            };
            ModelEditOp::SetScalar(ScalarInput::ColorToken(disc))
        }
        "dimension" => {
            let Some(input) = parse_dimension_input(trimmed) else {
                return false;
            };
            ModelEditOp::SetScalar(input)
        }
        "string" => ModelEditOp::SetString(String::from(raw_value)),
        "option_some" => ModelEditOp::SetOptionSome(trimmed == "true" || trimmed == "1"),
        "result_ok" => ModelEditOp::SetResultOk(trimmed == "true" || trimmed == "1"),
        "enum_variant" => {
            let Some(disc) = trimmed
                .strip_prefix('#')
                .unwrap_or(trimmed)
                .parse::<u32>()
                .ok()
            else {
                return false;
            };
            ModelEditOp::SetEnumVariant { disc }
        }
        "vec_push" => ModelEditOp::VecPushDefault,
        "vec_remove" => {
            let Some(index) = trimmed.parse::<u32>().ok() else {
                return false;
            };
            ModelEditOp::VecRemove { index }
        }
        "vec_clear" => ModelEditOp::VecClear,
        _ => return false,
    };
    app.edit_model(module_id, &target, op).unwrap_or(false)
}

/// Find a node anywhere in the `inspect_models` tree by `ModelSlotId`.
pub(crate) fn find_node_by_slot(
    nodes: &[ModelNodeSnapshot],
    slot: ModelSlotId,
) -> Option<&ModelNodeSnapshot> {
    for node in nodes {
        if node.slot == slot {
            return Some(node);
        }
        for child in &node.children {
            match child {
                InspectedChild::Model { node: sub, .. } => {
                    if let Some(found) = find_node_by_slot(core::slice::from_ref(sub), slot) {
                        return Some(found);
                    }
                }
                InspectedChild::List { items, .. } => {
                    if let Some(found) = find_node_by_slot(items, slot) {
                        return Some(found);
                    }
                }
                InspectedChild::Map { entries, .. } => {
                    for entry in entries {
                        if let Some(found) =
                            find_node_by_slot(core::slice::from_ref(&entry.node), slot)
                        {
                            return Some(found);
                        }
                    }
                }
                InspectedChild::Set { .. } => {}
            }
        }
    }
    None
}

/// Infer the `(op_kind)` for a legacy flat `set_model_field(slot, slot_offset, raw_value)` call.
pub(crate) fn op_kind_for_value(
    val: &InspectedValue,
    raw_value: &str,
) -> Option<(&'static str, String)> {
    match val {
        InspectedValue::Bool(_) => Some(("bool", String::from(raw_value))),
        InspectedValue::Char(_) => Some(("char", String::from(raw_value))),
        InspectedValue::Signed { .. } => Some(("signed", String::from(raw_value))),
        InspectedValue::Unsigned { .. } => Some(("unsigned", String::from(raw_value))),
        InspectedValue::Float { .. } => Some(("float", String::from(raw_value))),
        InspectedValue::Fixed { .. } => Some(("fixed", String::from(raw_value))),
        InspectedValue::Color { .. } => Some(("color", String::from(raw_value))),
        InspectedValue::ColorToken { .. } => Some(("color_token", String::from(raw_value))),
        InspectedValue::Dimension { .. } => Some(("dimension", String::from(raw_value))),
        InspectedValue::String(_) | InspectedValue::TextDocument { .. } => {
            Some(("string", String::from(raw_value)))
        }
        InspectedValue::Enum { variants, .. } => {
            let trimmed = raw_value.trim();
            if let Some(v) = variants.iter().find(|v| v.name == trimmed) {
                Some(("enum_variant", format!("{}", v.disc)))
            } else {
                Some(("enum_variant", String::from(trimmed)))
            }
        }
        _ => None,
    }
}
