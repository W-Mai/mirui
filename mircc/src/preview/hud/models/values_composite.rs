//! Algebraic & composite [`InspectedValue`] recursive flattener (`Option`,
//! `Result`, `Enum` with payload, `Struct`, `Tuple`, `[T; N]`, `Vec<T>`, `CowSlice`).

use mirvm::inspect::{FieldPathSeg, InspectedValue, ModelEditOp, ModelEditTarget};
use mirvm::reflect::ReflectVariantStyle;

use super::tree::{FlattenCx, ModelTreeController, NodeOwner};
use super::values_scalar::{format_readonly, try_build_scalar_row};
use super::{ModelRowItem, RowKindTag, RowTapOp};

/// Per-row metadata passed down [`ModelTreeController::flatten_value`].
pub(super) struct ValueRowMeta<'a> {
    pub(super) owner: NodeOwner,
    pub(super) row_key: &'a str,
    pub(super) depth: i32,
    pub(super) label: &'a str,
    pub(super) type_name: &'a str,
    pub(super) editable: bool,
    pub(super) vec_remove: Option<(ModelEditTarget, u32)>,
}

/// Compact context passed to [`try_build_scalar_row`].
pub(super) struct ScalarRowCtx<'a> {
    pub(super) row_key: &'a str,
    pub(super) indent_px: i32,
    pub(super) label: &'a str,
    pub(super) type_name: &'a str,
    pub(super) editable: bool,
    pub(super) has_remove: bool,
    pub(super) remove_op: &'a RowTapOp,
    pub(super) is_editing: bool,
    pub(super) color_tokens: &'a [(u32, &'static str)],
}

impl ModelTreeController {
    pub(super) fn flatten_value(
        &self,
        meta: &ValueRowMeta<'_>,
        path: Vec<FieldPathSeg>,
        val: &InspectedValue,
        cx: &mut FlattenCx<'_>,
    ) {
        let indent_px = meta.depth * 10;
        let is_editing = cx.editing_key == Some(meta.row_key);
        let (has_remove, remove_op) = match &meta.vec_remove {
            Some((vec_target, index)) => (
                true,
                RowTapOp::Edit {
                    target: vec_target.clone(),
                    op: ModelEditOp::VecRemove { index: *index },
                },
            ),
            None => (false, RowTapOp::None),
        };
        let target = ModelEditTarget {
            slot: meta.owner.slot,
            generation: Some(meta.owner.generation),
            path: path.clone(),
        };

        let scalar_ctx = ScalarRowCtx {
            row_key: meta.row_key,
            indent_px,
            label: meta.label,
            type_name: meta.type_name,
            editable: meta.editable,
            has_remove,
            remove_op: &remove_op,
            is_editing,
            color_tokens: cx.color_tokens,
        };
        if let Some(scalar_row) = try_build_scalar_row(&scalar_ctx, &target, val) {
            cx.out.push(scalar_row);
            return;
        }

        let row_key = meta.row_key;
        let label = meta.label;
        let editable = meta.editable;

        match val {
            InspectedValue::Option {
                is_some,
                inner_type,
                value,
            } if editable => {
                let expanded = !self.collapsed_keys.contains(row_key);
                cx.out.push(ModelRowItem {
                    key: row_key.to_string(),
                    indent_px,
                    kind_tag: RowKindTag::Toggle2,
                    has_caret: *is_some,
                    expanded,
                    name: label.to_string(),
                    type_badge: format!("Option<{inner_type}>"),
                    left_label: "None",
                    right_label: "Some",
                    bool_on: *is_some,
                    has_remove,
                    remove_op,
                    primary_op: if *is_some {
                        RowTapOp::ToggleCollapse(row_key.to_string())
                    } else {
                        RowTapOp::None
                    },
                    dec_op: RowTapOp::Edit {
                        target: target.clone(),
                        op: ModelEditOp::SetOptionSome(false),
                    },
                    inc_op: RowTapOp::Edit {
                        target,
                        op: ModelEditOp::SetOptionSome(true),
                    },
                    ..ModelRowItem::default()
                });
                if *is_some
                    && expanded
                    && let Some(inner) = value.as_deref()
                {
                    let mut sub_path = path;
                    sub_path.push(FieldPathSeg::OptionPayload);
                    let sub_key = format!("{row_key}/opt");
                    let sub_meta = ValueRowMeta {
                        owner: meta.owner,
                        row_key: &sub_key,
                        depth: meta.depth + 1,
                        label: "Some",
                        type_name: inner_type,
                        editable,
                        vec_remove: None,
                    };
                    self.flatten_value(&sub_meta, sub_path, inner, cx);
                }
            }
            InspectedValue::Result {
                is_ok,
                ok_type,
                err_type,
                value,
            } if editable => {
                let expanded = !self.collapsed_keys.contains(row_key);
                cx.out.push(ModelRowItem {
                    key: row_key.to_string(),
                    indent_px,
                    kind_tag: RowKindTag::Toggle2,
                    has_caret: true,
                    expanded,
                    name: label.to_string(),
                    type_badge: "Result".to_string(),
                    left_label: "Err",
                    right_label: "Ok",
                    bool_on: *is_ok,
                    warn_left: true,
                    has_remove,
                    remove_op,
                    primary_op: RowTapOp::ToggleCollapse(row_key.to_string()),
                    dec_op: RowTapOp::Edit {
                        target: target.clone(),
                        op: ModelEditOp::SetResultOk(false),
                    },
                    inc_op: RowTapOp::Edit {
                        target,
                        op: ModelEditOp::SetResultOk(true),
                    },
                    ..ModelRowItem::default()
                });
                if expanded {
                    let mut sub_path = path;
                    sub_path.push(FieldPathSeg::ResultPayload);
                    let sub_key = format!("{row_key}/res");
                    let sub_meta = ValueRowMeta {
                        owner: meta.owner,
                        row_key: &sub_key,
                        depth: meta.depth + 1,
                        label: if *is_ok { "Ok" } else { "Err" },
                        type_name: if *is_ok { ok_type } else { err_type },
                        editable,
                        vec_remove: None,
                    };
                    self.flatten_value(&sub_meta, sub_path, value, cx);
                }
            }
            InspectedValue::Enum {
                type_name: enum_ty,
                disc,
                variant_name,
                style,
                variants,
                fields,
            } if editable => {
                let expanded = !self.collapsed_keys.contains(row_key);
                let (prev_disc, next_disc) = if !variants.is_empty() {
                    let pos = variants.iter().position(|v| v.disc == *disc).unwrap_or(0);
                    let prev = variants[(pos + variants.len() - 1) % variants.len()].disc;
                    let next = variants[(pos + 1) % variants.len()].disc;
                    (prev, next)
                } else {
                    (disc.saturating_sub(1), disc.saturating_add(1))
                };
                let disp = if variant_name.is_empty() {
                    format!("#{disc}")
                } else {
                    variant_name.clone()
                };
                let has_payload = !fields.is_empty();
                cx.out.push(ModelRowItem {
                    key: row_key.to_string(),
                    indent_px,
                    kind_tag: RowKindTag::Cycle,
                    has_caret: has_payload,
                    expanded,
                    name: label.to_string(),
                    type_badge: enum_ty.clone(),
                    display: disp,
                    has_remove,
                    remove_op,
                    dec_op: RowTapOp::Edit {
                        target: target.clone(),
                        op: ModelEditOp::SetEnumVariant { disc: prev_disc },
                    },
                    inc_op: RowTapOp::Edit {
                        target: target.clone(),
                        op: ModelEditOp::SetEnumVariant { disc: next_disc },
                    },
                    primary_op: if has_payload {
                        RowTapOp::ToggleCollapse(row_key.to_string())
                    } else {
                        RowTapOp::Edit {
                            target,
                            op: ModelEditOp::SetEnumVariant { disc: next_disc },
                        }
                    },
                    ..ModelRowItem::default()
                });
                if has_payload && expanded {
                    for (idx, sub) in fields.iter().enumerate() {
                        let mut sub_path = path.clone();
                        sub_path.push(FieldPathSeg::VariantField(idx as u16));
                        let sub_key = format!("{row_key}/var:{idx}");
                        let sub_label = if *style == ReflectVariantStyle::Tuple {
                            format!(".{}", sub.name)
                        } else {
                            sub.name.clone()
                        };
                        let sub_meta = ValueRowMeta {
                            owner: meta.owner,
                            row_key: &sub_key,
                            depth: meta.depth + 1,
                            label: &sub_label,
                            type_name: &sub.type_name,
                            editable: editable && sub.editable,
                            vec_remove: None,
                        };
                        self.flatten_value(&sub_meta, sub_path, &sub.value, cx);
                    }
                }
            }
            InspectedValue::Struct {
                type_name: st_name,
                fields,
            } => {
                let expanded = !self.collapsed_keys.contains(row_key);
                cx.out.push(ModelRowItem {
                    key: row_key.to_string(),
                    indent_px,
                    kind_tag: RowKindTag::Composite,
                    has_caret: !fields.is_empty(),
                    expanded,
                    name: label.to_string(),
                    type_badge: st_name.clone(),
                    aux_badge: format!("[{}]", fields.len()),
                    has_remove,
                    remove_op,
                    primary_op: RowTapOp::ToggleCollapse(row_key.to_string()),
                    ..ModelRowItem::default()
                });
                if expanded {
                    for (idx, sub) in fields.iter().enumerate() {
                        let mut sub_path = path.clone();
                        sub_path.push(FieldPathSeg::StructField(idx as u16));
                        let sub_key = format!("{row_key}/s:{idx}");
                        let sub_meta = ValueRowMeta {
                            owner: meta.owner,
                            row_key: &sub_key,
                            depth: meta.depth + 1,
                            label: &sub.name,
                            type_name: &sub.type_name,
                            editable: editable && sub.editable,
                            vec_remove: None,
                        };
                        self.flatten_value(&sub_meta, sub_path, &sub.value, cx);
                    }
                }
            }
            InspectedValue::Tuple { elements } => {
                let expanded = !self.collapsed_keys.contains(row_key);
                cx.out.push(ModelRowItem {
                    key: row_key.to_string(),
                    indent_px,
                    kind_tag: RowKindTag::Composite,
                    has_caret: !elements.is_empty(),
                    expanded,
                    name: label.to_string(),
                    type_badge: "tuple".to_string(),
                    aux_badge: format!("({})", elements.len()),
                    has_remove,
                    remove_op,
                    primary_op: RowTapOp::ToggleCollapse(row_key.to_string()),
                    ..ModelRowItem::default()
                });
                if expanded {
                    for (idx, sub) in elements.iter().enumerate() {
                        let mut sub_path = path.clone();
                        sub_path.push(FieldPathSeg::TupleIndex(idx as u16));
                        let sub_key = format!("{row_key}/t:{idx}");
                        let sub_label = format!(".{}", sub.name);
                        let sub_meta = ValueRowMeta {
                            owner: meta.owner,
                            row_key: &sub_key,
                            depth: meta.depth + 1,
                            label: &sub_label,
                            type_name: &sub.type_name,
                            editable: editable && sub.editable,
                            vec_remove: None,
                        };
                        self.flatten_value(&sub_meta, sub_path, &sub.value, cx);
                    }
                }
            }
            InspectedValue::Array {
                elem_type,
                elements,
            } => {
                let expanded = !self.collapsed_keys.contains(row_key);
                cx.out.push(ModelRowItem {
                    key: row_key.to_string(),
                    indent_px,
                    kind_tag: RowKindTag::Composite,
                    has_caret: !elements.is_empty(),
                    expanded,
                    name: label.to_string(),
                    type_badge: format!("[{elem_type};{}]", elements.len()),
                    aux_badge: format!("[{}]", elements.len()),
                    has_remove,
                    remove_op,
                    primary_op: RowTapOp::ToggleCollapse(row_key.to_string()),
                    ..ModelRowItem::default()
                });
                if expanded {
                    for (idx, elem) in elements.iter().enumerate() {
                        let mut sub_path = path.clone();
                        sub_path.push(FieldPathSeg::ArrayIndex(idx as u32));
                        let sub_key = format!("{row_key}/a:{idx}");
                        let sub_label = format!("[{idx}]");
                        let sub_meta = ValueRowMeta {
                            owner: meta.owner,
                            row_key: &sub_key,
                            depth: meta.depth + 1,
                            label: &sub_label,
                            type_name: elem_type,
                            editable,
                            vec_remove: None,
                        };
                        self.flatten_value(&sub_meta, sub_path, elem, cx);
                    }
                }
            }
            InspectedValue::Vec {
                elem_type,
                elements,
            } => {
                let expanded = !self.collapsed_keys.contains(row_key);
                cx.out.push(ModelRowItem {
                    key: row_key.to_string(),
                    indent_px,
                    kind_tag: RowKindTag::Composite,
                    has_caret: !elements.is_empty(),
                    expanded,
                    name: label.to_string(),
                    type_badge: format!("Vec<{elem_type}>"),
                    aux_badge: format!("[{}]", elements.len()),
                    can_add: editable,
                    can_clear: editable && !elements.is_empty(),
                    has_remove,
                    remove_op,
                    primary_op: RowTapOp::ToggleCollapse(row_key.to_string()),
                    add_op: RowTapOp::Edit {
                        target: target.clone(),
                        op: ModelEditOp::VecPushDefault,
                    },
                    clear_op: RowTapOp::Edit {
                        target: target.clone(),
                        op: ModelEditOp::VecClear,
                    },
                    ..ModelRowItem::default()
                });
                if expanded {
                    for (idx, elem) in elements.iter().enumerate() {
                        let mut sub_path = path.clone();
                        sub_path.push(FieldPathSeg::VecIndex(idx as u32));
                        let sub_key = format!("{row_key}/v:{idx}");
                        let sub_label = format!("[{idx}]");
                        let sub_meta = ValueRowMeta {
                            owner: meta.owner,
                            row_key: &sub_key,
                            depth: meta.depth + 1,
                            label: &sub_label,
                            type_name: elem_type,
                            editable,
                            vec_remove: editable.then(|| (target.clone(), idx as u32)),
                        };
                        self.flatten_value(&sub_meta, sub_path, elem, cx);
                    }
                }
            }
            InspectedValue::CowSlice {
                elem_type,
                elements,
                ..
            } => {
                let expanded = !self.collapsed_keys.contains(row_key);
                cx.out.push(ModelRowItem {
                    key: row_key.to_string(),
                    indent_px,
                    kind_tag: RowKindTag::Composite,
                    has_caret: !elements.is_empty(),
                    expanded,
                    name: label.to_string(),
                    type_badge: format!("Cow<[{elem_type}]>"),
                    aux_badge: format!("[{}]", elements.len()),
                    has_remove,
                    remove_op,
                    primary_op: RowTapOp::ToggleCollapse(row_key.to_string()),
                    ..ModelRowItem::default()
                });
                if expanded {
                    for (idx, elem) in elements.iter().enumerate() {
                        let mut sub_path = path.clone();
                        sub_path.push(FieldPathSeg::VecIndex(idx as u32));
                        let sub_key = format!("{row_key}/cw:{idx}");
                        let sub_label = format!("[{idx}]");
                        let sub_meta = ValueRowMeta {
                            owner: meta.owner,
                            row_key: &sub_key,
                            depth: meta.depth + 1,
                            label: &sub_label,
                            type_name: elem_type,
                            editable: false,
                            vec_remove: None,
                        };
                        self.flatten_value(&sub_meta, sub_path, elem, cx);
                    }
                }
            }
            other => {
                let (disp, sr, sg, sb, sa, has_swatch) = format_readonly(other);
                cx.out.push(ModelRowItem {
                    key: row_key.to_string(),
                    indent_px,
                    kind_tag: RowKindTag::ReadOnly,
                    name: label.to_string(),
                    type_badge: meta.type_name.to_string(),
                    display: disp,
                    bool_on: has_swatch,
                    swatch_r: sr,
                    swatch_g: sg,
                    swatch_b: sb,
                    swatch_a: sa,
                    has_remove,
                    remove_op,
                    ..ModelRowItem::default()
                });
            }
        }
    }
}
