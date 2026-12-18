//! Zero-dependency JSON encoder and path-edit dispatcher bridging
//! `mirvm::inspect` to the Web Playground (`MirvmPlayground.vue`) and tests.

mod edit;
mod encode;

use mirvm::ModelSlotId;
use mirvm::inspect::{InspectedChild, InspectedValue, ModelNodeSnapshot};

pub(crate) use edit::parse_and_apply_edit;
pub(crate) use encode::encode_model_tree_json;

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
