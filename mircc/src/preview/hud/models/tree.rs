//! Tree expansion state, FNV-1a snapshot fingerprinting, and `ModelNodeSnapshot`
//! / `InspectedChild` collection flattening.

use std::collections::BTreeSet;

use mirvm::inspect::{
    FieldPathSeg, InspectedChild, InspectedValue, ModelEditOp, ModelEditTarget, ModelNodeSnapshot,
    builtin_color_token_decl_names,
};

use super::{InlineEditKind, InlineEditSession, ModelRowItem, RowKindTag, RowTapOp};

/// Persistent tree expansion & inline edit controller stored inside `SharedHostState`.
#[derive(Default)]
pub(crate) struct ModelTreeController {
    pub(crate) collapsed_keys: BTreeSet<String>,
    pub(crate) inline_edit: Option<InlineEditSession>,
    pub(crate) last_fingerprint: u64,
}

impl ModelTreeController {
    pub(crate) fn editing_row_key(&self) -> Option<&str> {
        self.inline_edit.as_ref().map(|s| s.row_key.as_str())
    }

    pub(crate) fn invalidate(&mut self) {
        self.last_fingerprint = 0;
    }

    pub(crate) fn compute_fingerprint(
        roots: &[ModelNodeSnapshot],
        editing_key: Option<&str>,
    ) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        fn mix_bytes(h: &mut u64, bytes: &[u8]) {
            for &b in bytes {
                *h ^= u64::from(b);
                *h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        fn mix_u64(h: &mut u64, v: u64) {
            mix_bytes(h, &v.to_le_bytes());
        }
        fn hash_val(h: &mut u64, v: &InspectedValue) {
            match v {
                InspectedValue::Unit => mix_u64(h, 1),
                InspectedValue::Bool(b) => mix_u64(h, u64::from(*b) + 2),
                InspectedValue::Char(c) => mix_u64(h, u64::from(*c)),
                InspectedValue::Signed { value, .. } => mix_u64(h, *value as u64),
                InspectedValue::Unsigned { value, .. } => mix_u64(h, *value),
                InspectedValue::Float { bits, .. } => mix_u64(h, *bits),
                InspectedValue::Fixed { raw_bits, .. } => mix_u64(h, *raw_bits as u64),
                InspectedValue::Color { r, g, b, a } => mix_bytes(h, &[*r, *g, *b, *a]),
                InspectedValue::ColorToken { disc, .. } => mix_u64(h, u64::from(*disc)),
                InspectedValue::Dimension { kind, raw_bits, .. } => {
                    mix_bytes(h, kind.as_str().as_bytes());
                    mix_u64(h, *raw_bits as u64);
                }
                InspectedValue::Entity { raw, .. } => mix_u64(h, *raw),
                InspectedValue::String(s) | InspectedValue::StaticStr(s) => {
                    mix_bytes(h, s.as_bytes());
                }
                InspectedValue::TextDocument { text, capacity, .. } => {
                    mix_bytes(h, text.as_bytes());
                    mix_u64(h, *capacity as u64);
                }
                InspectedValue::Option { is_some, value, .. } => {
                    mix_u64(h, u64::from(*is_some));
                    if let Some(inner) = value.as_deref() {
                        hash_val(h, inner);
                    }
                }
                InspectedValue::Result { is_ok, value, .. } => {
                    mix_u64(h, u64::from(*is_ok));
                    hash_val(h, value);
                }
                InspectedValue::Enum { disc, fields, .. } => {
                    mix_u64(h, u64::from(*disc));
                    for f in fields {
                        hash_val(h, &f.value);
                    }
                }
                InspectedValue::Struct { fields, .. } => {
                    for f in fields {
                        hash_val(h, &f.value);
                    }
                }
                InspectedValue::Tuple { elements } => {
                    for e in elements {
                        hash_val(h, &e.value);
                    }
                }
                InspectedValue::Array { elements, .. }
                | InspectedValue::Vec { elements, .. }
                | InspectedValue::CowSlice { elements, .. } => {
                    mix_u64(h, elements.len() as u64);
                    for e in elements {
                        hash_val(h, e);
                    }
                }
                InspectedValue::Opaque { summary, .. } => mix_bytes(h, summary.as_bytes()),
            }
        }
        fn hash_node(h: &mut u64, n: &ModelNodeSnapshot) {
            mix_u64(h, u64::from(n.slot.0));
            mix_u64(h, u64::from(n.generation));
            for f in &n.fields {
                hash_val(h, &f.value);
            }
            for c in &n.children {
                match c {
                    InspectedChild::Model { node, .. } => hash_node(h, node),
                    InspectedChild::List { items, .. } => {
                        mix_u64(h, items.len() as u64);
                        for item in items {
                            hash_node(h, item);
                        }
                    }
                    InspectedChild::Map { entries, .. } => {
                        mix_u64(h, entries.len() as u64);
                        for entry in entries {
                            mix_bytes(h, &entry.raw_key);
                            hash_node(h, &entry.node);
                        }
                    }
                    InspectedChild::Set { entries, .. } => {
                        mix_u64(h, entries.len() as u64);
                        for entry in entries {
                            mix_bytes(h, &entry.raw_key);
                        }
                    }
                }
            }
        }
        for root in roots {
            hash_node(&mut h, root);
        }
        if let Some(ek) = editing_key {
            mix_bytes(&mut h, ek.as_bytes());
        }
        h.max(1)
    }

    pub(crate) fn build_rows(&self, roots: &[ModelNodeSnapshot]) -> (String, Vec<ModelRowItem>) {
        let mut out = Vec::new();
        let editing_key = self.editing_row_key();
        let color_tokens: Vec<(u32, &'static str)> = builtin_color_token_decl_names().collect();

        for root in roots {
            let root_key = format!("m:{}:{}", root.slot.0, root.generation);
            let expanded = !self.collapsed_keys.contains(&root_key);
            out.push(ModelRowItem {
                key: root_key.clone(),
                indent_px: 0,
                kind_tag: RowKindTag::ModelHeader,
                has_caret: true,
                expanded,
                name: root.name.clone(),
                type_badge: if root.exported {
                    "export".to_string()
                } else {
                    String::new()
                },
                aux_badge: format!("#{}", root.slot.0),
                primary_op: RowTapOp::ToggleCollapse(root_key.clone()),
                ..ModelRowItem::default()
            });
            if expanded {
                self.flatten_node_contents(
                    root,
                    &root_key,
                    1,
                    editing_key,
                    &color_tokens,
                    &mut out,
                );
            }
        }

        (format!("{}", roots.len()), out)
    }

    fn flatten_node_contents(
        &self,
        node: &ModelNodeSnapshot,
        prefix_key: &str,
        depth: i32,
        editing_key: Option<&str>,
        color_tokens: &[(u32, &'static str)],
        out: &mut Vec<ModelRowItem>,
    ) {
        for field in &node.fields {
            let field_key = format!("{prefix_key}/f:{}", field.index);
            let path = vec![FieldPathSeg::Field(field.index)];
            self.flatten_value(
                node.slot,
                node.generation,
                &field_key,
                depth,
                &field.name,
                &field.type_name,
                field.editable,
                path,
                &field.value,
                None,
                editing_key,
                color_tokens,
                out,
            );
        }

        for child in &node.children {
            match child {
                InspectedChild::Model {
                    child_idx,
                    field_name,
                    node: sub,
                } => {
                    let sec_key = format!("{prefix_key}/cm:{child_idx}");
                    let expanded = !self.collapsed_keys.contains(&sec_key);
                    out.push(ModelRowItem {
                        key: sec_key.clone(),
                        indent_px: depth * 10,
                        kind_tag: RowKindTag::ChildSection,
                        has_caret: true,
                        expanded,
                        name: field_name.clone(),
                        type_badge: sub.name.clone(),
                        aux_badge: format!("#{}", sub.slot.0),
                        primary_op: RowTapOp::ToggleCollapse(sec_key.clone()),
                        ..ModelRowItem::default()
                    });
                    if expanded {
                        self.flatten_node_contents(
                            sub,
                            &sec_key,
                            depth + 1,
                            editing_key,
                            color_tokens,
                            out,
                        );
                    }
                }
                InspectedChild::List {
                    child_idx,
                    field_name,
                    item_type,
                    items,
                } => {
                    let sec_key = format!("{prefix_key}/cl:{child_idx}");
                    let expanded = !self.collapsed_keys.contains(&sec_key);
                    let target = ModelEditTarget::slot_only(node.slot, Some(node.generation));
                    out.push(ModelRowItem {
                        key: sec_key.clone(),
                        indent_px: depth * 10,
                        kind_tag: RowKindTag::ChildSection,
                        has_caret: true,
                        expanded,
                        name: field_name.clone(),
                        type_badge: format!("List<{item_type}>"),
                        aux_badge: format!("[{}]", items.len()),
                        can_add: true,
                        can_clear: !items.is_empty(),
                        primary_op: RowTapOp::ToggleCollapse(sec_key.clone()),
                        add_op: RowTapOp::Edit {
                            target: target.clone(),
                            op: ModelEditOp::CollectionPushDefault {
                                child_idx: *child_idx,
                                key: None,
                            },
                        },
                        clear_op: RowTapOp::Edit {
                            target: target.clone(),
                            op: ModelEditOp::CollectionClear {
                                child_idx: *child_idx,
                            },
                        },
                        ..ModelRowItem::default()
                    });
                    if expanded {
                        for (idx, item) in items.iter().enumerate() {
                            let item_key =
                                format!("{sec_key}/i:{}:{}", item.slot.0, item.generation);
                            let item_exp = !self.collapsed_keys.contains(&item_key);
                            out.push(ModelRowItem {
                                key: item_key.clone(),
                                indent_px: (depth + 1) * 10,
                                kind_tag: RowKindTag::ItemHeader,
                                has_caret: true,
                                expanded: item_exp,
                                name: format!("[{idx}]"),
                                type_badge: format!("{} #{}", item.name, item.slot.0),
                                has_remove: true,
                                primary_op: RowTapOp::ToggleCollapse(item_key.clone()),
                                remove_op: RowTapOp::Edit {
                                    target: target.clone(),
                                    op: ModelEditOp::CollectionRemoveIndex {
                                        child_idx: *child_idx,
                                        index: idx as u32,
                                    },
                                },
                                ..ModelRowItem::default()
                            });
                            if item_exp {
                                self.flatten_node_contents(
                                    item,
                                    &item_key,
                                    depth + 2,
                                    editing_key,
                                    color_tokens,
                                    out,
                                );
                            }
                        }
                    }
                }
                InspectedChild::Map {
                    child_idx,
                    field_name,
                    key_type,
                    item_type,
                    entries,
                } => {
                    let sec_key = format!("{prefix_key}/cmap:{child_idx}");
                    let expanded = !self.collapsed_keys.contains(&sec_key);
                    let target = ModelEditTarget::slot_only(node.slot, Some(node.generation));
                    out.push(ModelRowItem {
                        key: sec_key.clone(),
                        indent_px: depth * 10,
                        kind_tag: RowKindTag::ChildSection,
                        has_caret: true,
                        expanded,
                        name: field_name.clone(),
                        type_badge: format!("Map<{key_type},{item_type}>"),
                        aux_badge: format!("[{}]", entries.len()),
                        can_add: true,
                        can_clear: !entries.is_empty(),
                        is_editing: editing_key == Some(sec_key.as_str()),
                        primary_op: RowTapOp::ToggleCollapse(sec_key.clone()),
                        add_op: RowTapOp::Inline(InlineEditSession {
                            row_key: sec_key.clone(),
                            title: format!("INSERT {field_name} key ({key_type}, empty=auto)"),
                            placeholder: "key...".to_string(),
                            initial_text: String::new(),
                            kind: InlineEditKind::CollectionInsertKey {
                                target: target.clone(),
                                child_idx: *child_idx,
                            },
                        }),
                        clear_op: RowTapOp::Edit {
                            target: target.clone(),
                            op: ModelEditOp::CollectionClear {
                                child_idx: *child_idx,
                            },
                        },
                        ..ModelRowItem::default()
                    });
                    if expanded {
                        for (idx, entry) in entries.iter().enumerate() {
                            let item_key = format!(
                                "{sec_key}/k:{idx}:{}:{}",
                                entry.node.slot.0, entry.node.generation
                            );
                            let item_exp = !self.collapsed_keys.contains(&item_key);
                            out.push(ModelRowItem {
                                key: item_key.clone(),
                                indent_px: (depth + 1) * 10,
                                kind_tag: RowKindTag::ItemHeader,
                                has_caret: true,
                                expanded: item_exp,
                                name: entry.key_label.clone(),
                                type_badge: format!("-> #{}", entry.node.slot.0),
                                has_remove: true,
                                primary_op: RowTapOp::ToggleCollapse(item_key.clone()),
                                remove_op: RowTapOp::Edit {
                                    target: target.clone(),
                                    op: ModelEditOp::CollectionRemoveKey {
                                        child_idx: *child_idx,
                                        raw_key: entry.raw_key.clone(),
                                    },
                                },
                                ..ModelRowItem::default()
                            });
                            if item_exp {
                                self.flatten_node_contents(
                                    &entry.node,
                                    &item_key,
                                    depth + 2,
                                    editing_key,
                                    color_tokens,
                                    out,
                                );
                            }
                        }
                    }
                }
                InspectedChild::Set {
                    child_idx,
                    field_name,
                    key_type,
                    entries,
                } => {
                    let sec_key = format!("{prefix_key}/cset:{child_idx}");
                    let expanded = !self.collapsed_keys.contains(&sec_key);
                    let target = ModelEditTarget::slot_only(node.slot, Some(node.generation));
                    out.push(ModelRowItem {
                        key: sec_key.clone(),
                        indent_px: depth * 10,
                        kind_tag: RowKindTag::ChildSection,
                        has_caret: true,
                        expanded,
                        name: field_name.clone(),
                        type_badge: format!("Set<{key_type}>"),
                        aux_badge: format!("[{}]", entries.len()),
                        can_add: true,
                        can_clear: !entries.is_empty(),
                        is_editing: editing_key == Some(sec_key.as_str()),
                        primary_op: RowTapOp::ToggleCollapse(sec_key.clone()),
                        add_op: RowTapOp::Inline(InlineEditSession {
                            row_key: sec_key.clone(),
                            title: format!("INSERT {field_name} key ({key_type}, empty=auto)"),
                            placeholder: "key...".to_string(),
                            initial_text: String::new(),
                            kind: InlineEditKind::CollectionInsertKey {
                                target: target.clone(),
                                child_idx: *child_idx,
                            },
                        }),
                        clear_op: RowTapOp::Edit {
                            target: target.clone(),
                            op: ModelEditOp::CollectionClear {
                                child_idx: *child_idx,
                            },
                        },
                        ..ModelRowItem::default()
                    });
                    if expanded {
                        for (idx, entry) in entries.iter().enumerate() {
                            let item_key = format!("{sec_key}/s:{idx}:{}", entry.key_label);
                            out.push(ModelRowItem {
                                key: item_key,
                                indent_px: (depth + 1) * 10,
                                kind_tag: RowKindTag::ItemHeader,
                                has_caret: false,
                                expanded: false,
                                name: entry.key_label.clone(),
                                type_badge: key_type.clone(),
                                has_remove: true,
                                remove_op: RowTapOp::Edit {
                                    target: target.clone(),
                                    op: ModelEditOp::CollectionRemoveKey {
                                        child_idx: *child_idx,
                                        raw_key: entry.raw_key.clone(),
                                    },
                                },
                                ..ModelRowItem::default()
                            });
                        }
                    }
                }
            }
        }
    }
}
