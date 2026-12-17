//! Algebraic & composite [`InspectedValue`] recursive flattener (`Option`,
//! `Result`, `Enum` with payload, `Struct`, `Tuple`, `[T; N]`, `Vec<T>`, `CowSlice`).

use mirvm::ModelSlotId;
use mirvm::inspect::{FieldPathSeg, InspectedValue, ModelEditOp, ModelEditTarget};
use mirvm::reflect::ReflectVariantStyle;

use super::tree::ModelTreeController;
use super::values_scalar::{format_readonly, try_build_scalar_row};
use super::{ModelRowItem, RowKindTag, RowTapOp};

impl ModelTreeController {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn flatten_value(
        &self,
        slot: ModelSlotId,
        generation: u32,
        row_key: &str,
        depth: i32,
        label: &str,
        type_name: &str,
        editable: bool,
        path: Vec<FieldPathSeg>,
        val: &InspectedValue,
        vec_remove: Option<(ModelEditTarget, u32)>,
        editing_key: Option<&str>,
        color_tokens: &[(u32, &'static str)],
        out: &mut Vec<ModelRowItem>,
    ) {
        let indent_px = depth * 10;
        let is_editing = editing_key == Some(row_key);
        let (has_remove, remove_op) = match vec_remove {
            Some((vec_target, index)) => (
                true,
                RowTapOp::Edit {
                    target: vec_target,
                    op: ModelEditOp::VecRemove { index },
                },
            ),
            None => (false, RowTapOp::None),
        };
        let target = ModelEditTarget {
            slot,
            generation: Some(generation),
            path: path.clone(),
        };

        if let Some(scalar_row) = try_build_scalar_row(
            row_key,
            indent_px,
            label,
            type_name,
            editable,
            &target,
            val,
            has_remove,
            &remove_op,
            is_editing,
            color_tokens,
        ) {
            out.push(scalar_row);
            return;
        }

        match val {
            InspectedValue::Option {
                is_some,
                inner_type,
                value,
            } if editable => {
                let expanded = !self.collapsed_keys.contains(row_key);
                out.push(ModelRowItem {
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
                    self.flatten_value(
                        slot,
                        generation,
                        &sub_key,
                        depth + 1,
                        "Some",
                        inner_type,
                        editable,
                        sub_path,
                        inner,
                        None,
                        editing_key,
                        color_tokens,
                        out,
                    );
                }
            }
            InspectedValue::Result {
                is_ok,
                ok_type,
                err_type,
                value,
            } if editable => {
                let expanded = !self.collapsed_keys.contains(row_key);
                out.push(ModelRowItem {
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
                    let sub_label = if *is_ok { "Ok" } else { "Err" };
                    let sub_ty = if *is_ok { ok_type } else { err_type };
                    self.flatten_value(
                        slot,
                        generation,
                        &sub_key,
                        depth + 1,
                        sub_label,
                        sub_ty,
                        editable,
                        sub_path,
                        value,
                        None,
                        editing_key,
                        color_tokens,
                        out,
                    );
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
                out.push(ModelRowItem {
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
                        self.flatten_value(
                            slot,
                            generation,
                            &sub_key,
                            depth + 1,
                            &sub_label,
                            &sub.type_name,
                            editable && sub.editable,
                            sub_path,
                            &sub.value,
                            None,
                            editing_key,
                            color_tokens,
                            out,
                        );
                    }
                }
            }
            InspectedValue::Struct {
                type_name: st_name,
                fields,
            } => {
                let expanded = !self.collapsed_keys.contains(row_key);
                out.push(ModelRowItem {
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
                        self.flatten_value(
                            slot,
                            generation,
                            &sub_key,
                            depth + 1,
                            &sub.name,
                            &sub.type_name,
                            editable && sub.editable,
                            sub_path,
                            &sub.value,
                            None,
                            editing_key,
                            color_tokens,
                            out,
                        );
                    }
                }
            }
            InspectedValue::Tuple { elements } => {
                let expanded = !self.collapsed_keys.contains(row_key);
                out.push(ModelRowItem {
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
                        self.flatten_value(
                            slot,
                            generation,
                            &sub_key,
                            depth + 1,
                            &sub_label,
                            &sub.type_name,
                            editable && sub.editable,
                            sub_path,
                            &sub.value,
                            None,
                            editing_key,
                            color_tokens,
                            out,
                        );
                    }
                }
            }
            InspectedValue::Array {
                elem_type,
                elements,
            } => {
                let expanded = !self.collapsed_keys.contains(row_key);
                out.push(ModelRowItem {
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
                        self.flatten_value(
                            slot,
                            generation,
                            &sub_key,
                            depth + 1,
                            &sub_label,
                            elem_type,
                            editable,
                            sub_path,
                            elem,
                            None,
                            editing_key,
                            color_tokens,
                            out,
                        );
                    }
                }
            }
            InspectedValue::Vec {
                elem_type,
                elements,
            } => {
                let expanded = !self.collapsed_keys.contains(row_key);
                out.push(ModelRowItem {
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
                        let rem = if editable {
                            Some((target.clone(), idx as u32))
                        } else {
                            None
                        };
                        self.flatten_value(
                            slot,
                            generation,
                            &sub_key,
                            depth + 1,
                            &sub_label,
                            elem_type,
                            editable,
                            sub_path,
                            elem,
                            rem,
                            editing_key,
                            color_tokens,
                            out,
                        );
                    }
                }
            }
            InspectedValue::CowSlice {
                elem_type,
                elements,
                ..
            } => {
                let expanded = !self.collapsed_keys.contains(row_key);
                out.push(ModelRowItem {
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
                        self.flatten_value(
                            slot,
                            generation,
                            &sub_key,
                            depth + 1,
                            &sub_label,
                            elem_type,
                            false,
                            sub_path,
                            elem,
                            None,
                            editing_key,
                            color_tokens,
                            out,
                        );
                    }
                }
            }
            other => {
                let (disp, sr, sg, sb, sa, has_swatch) = format_readonly(other);
                out.push(ModelRowItem {
                    key: row_key.to_string(),
                    indent_px,
                    kind_tag: RowKindTag::ReadOnly,
                    name: label.to_string(),
                    type_badge: type_name.to_string(),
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
