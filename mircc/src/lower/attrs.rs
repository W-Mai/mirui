//! `ui!` attribute validation and the lowering rules shared by several attributes.

use miril::anim::transform_fields;
use miril::style::{StyleEntryIr, TransformStyleEntry};
use miril::ui::{WidgetAttrIr, WidgetNodeIr};
use mirui::types::{Dimension, Fixed};
use mirui_schema::prop::PropId;
use mirui_schema::style::{STYLE_FIELDS, StyleConvert, StyleTarget, fields_by_name};
use mirui_schema::widget::WidgetId;
use mirvm::format::BlueprintOp;
use std::collections::BTreeSet;
use syn::Expr;
use syn::spanned::Spanned;

use super::Lowerer;
use super::enchant::float_literal;
use super::types::{
    ComposeEnv, ConstValue, ExprTy, expected_ty_for_prop, path_to_string, unwrap_expr_wrappers,
};
use crate::error::CompileError;

pub(super) fn attr_name(attr: &WidgetAttrIr) -> &str {
    match attr {
        WidgetAttrIr::StyleField { attr_name, .. }
        | WidgetAttrIr::ReactiveProp { attr_name, .. }
        | WidgetAttrIr::ResponsiveProp { attr_name, .. } => attr_name,
        WidgetAttrIr::ComponentField { name, .. } => name,
        WidgetAttrIr::FrameSingle(_) | WidgetAttrIr::FramePair(..) => "frame",
        WidgetAttrIr::Border(..) => "border",
        WidgetAttrIr::Gap(_) => "gap",
        WidgetAttrIr::PrimaryText { .. } => "text",
        WidgetAttrIr::Capacity(_) => "capacity",
        WidgetAttrIr::PreeditCapacity(_) => "preedit_capacity",
    }
}

/// Style values whose native setter has no conversion from a float literal.
/// `grow`, `shrink`, border sizes and the transform channels other than
/// `opacity` and `origin` do accept one.
pub(super) fn reject_float_style(
    name: &str,
    expr: &Expr,
    module: &str,
) -> Result<(), CompileError> {
    let integral = matches!(name, "padding" | "frame" | "gap" | "opacity" | "origin")
        || fields_by_name(name).any(|field| {
            matches!(
                field.convert,
                StyleConvert::Dimension | StyleConvert::FontSize
            )
        });
    match float_literal(expr) {
        Some(span) if integral => Err(CompileError::Unsupported {
            detail: format!(
                "mismatched types: `{name}` does not accept a floating-point literal; \
                 write an integer or a value of its type"
            ),
        }
        .at(span, module)),
        _ => Ok(()),
    }
}

fn reject_float_attr(attr: &WidgetAttrIr, module: &str) -> Result<(), CompileError> {
    let exprs: &[&Expr] = match attr {
        WidgetAttrIr::StyleField { expr, .. } | WidgetAttrIr::ReactiveProp { expr, .. } => &[expr],
        WidgetAttrIr::ComponentField { name, expr, .. }
            if matches!(name.as_str(), "opacity" | "origin") =>
        {
            &[expr]
        }
        WidgetAttrIr::FrameSingle(expr) | WidgetAttrIr::Gap(expr) => &[expr],
        WidgetAttrIr::FramePair(width, height) => &[width, height],
        _ => &[],
    };
    exprs
        .iter()
        .try_for_each(|expr| reject_float_style(attr_name(attr), expr, module))
}

pub(super) fn attr_span(attr: &WidgetAttrIr) -> proc_macro2::Span {
    match attr {
        WidgetAttrIr::StyleField { expr, .. }
        | WidgetAttrIr::ReactiveProp { expr, .. }
        | WidgetAttrIr::ComponentField { expr, .. }
        | WidgetAttrIr::PrimaryText { expr, .. }
        | WidgetAttrIr::FrameSingle(expr)
        | WidgetAttrIr::FramePair(expr, _)
        | WidgetAttrIr::Border(expr, _)
        | WidgetAttrIr::Gap(expr)
        | WidgetAttrIr::Capacity(expr)
        | WidgetAttrIr::PreeditCapacity(expr) => expr.span(),
        WidgetAttrIr::ResponsiveProp { value, .. } => value
            .dependencies
            .first()
            .map_or_else(proc_macro2::Span::call_site, |dep| dep.span),
    }
}

const PARAGRAPH_OVERRIDES: [(&str, &str); 5] = [
    ("text_align", "with_align"),
    ("text_wrap", "with_wrap"),
    ("overflow", "with_overflow"),
    ("max_lines", "with_max_lines"),
    ("line_height", "with_line_height"),
];

pub(super) fn is_paragraph_attr(name: &str) -> bool {
    name == "paragraph" || PARAGRAPH_OVERRIDES.iter().any(|(attr, _)| *attr == name)
}

pub(super) fn has_paragraph_override(node: &WidgetNodeIr) -> bool {
    node.attrs.iter().any(|attr| {
        matches!(attr, WidgetAttrIr::StyleField { attr_name, .. }
            if attr_name != "paragraph" && is_paragraph_attr(attr_name))
    })
}

/// `StyleField` bits named by an attribute. Transform channels follow the
/// style table in the order listed here.
fn style_bits(name: &str) -> u64 {
    const TRANSFORMS: [&str; 7] = [
        "translate_x",
        "translate_y",
        "scale_x",
        "scale_y",
        "rotate_deg",
        "origin",
        "opacity",
    ];
    let transforms = transform_fields(name)
        .iter()
        .filter_map(|field| TRANSFORMS.iter().position(|channel| channel == field))
        .fold(0, |mask, index| mask | 1 << (STYLE_FIELDS.len() + index));
    fields_by_name(name).fold(transforms, |mask, field| mask | field.id.raw_bit())
}

/// Apply overrides, ordered like [`PARAGRAPH_OVERRIDES`], to a paragraph expression.
pub(super) fn merge_paragraph(mut base: Expr, overrides: [Option<&Expr>; 5]) -> Expr {
    for ((_, method), value) in PARAGRAPH_OVERRIDES.iter().zip(overrides) {
        if let Some(value) = value {
            let method = syn::Ident::new(method, value.span());
            base = syn::parse_quote!((#base).#method(#value));
        }
    }
    base
}

/// A value computed only from literals, parameters, and operators on them.
fn is_parameter_expr(expr: &Expr, env: &ComposeEnv, uses_parameter: &mut bool) -> bool {
    let mut visit = |expr: &Expr| is_parameter_expr(expr, env, uses_parameter);
    match unwrap_expr_wrappers(expr) {
        Expr::Lit(_) => true,
        Expr::Path(path) => {
            let name = path_to_string(&path.path);
            if env.is_runtime_param(&name) || env.const_overrides.contains_key(&name) {
                *uses_parameter = true;
                true
            } else {
                path.path.segments.len() > 1
            }
        }
        // Constructors, value methods and tuples of such values.
        Expr::Call(call) => {
            matches!(call.func.as_ref(), Expr::Path(_)) && call.args.iter().all(visit)
        }
        Expr::MethodCall(call) => visit(&call.receiver) && call.args.iter().all(visit),
        Expr::Tuple(tuple) => tuple.elems.iter().all(visit),
        Expr::Unary(unary) => visit(&unary.expr),
        Expr::Binary(binary) => visit(&binary.left) && visit(&binary.right),
        Expr::Cast(cast) => visit(&cast.expr),
        Expr::If(branch) => {
            let tail = |block: &syn::Block| match block.stmts.as_slice() {
                [syn::Stmt::Expr(expr, None)] => Some(expr.clone()),
                _ => None,
            };
            visit(&branch.cond)
                && tail(&branch.then_branch).is_some_and(|expr| visit(&expr))
                && branch
                    .else_branch
                    .as_ref()
                    .is_some_and(|(_, other)| visit(other))
        }
        _ => false,
    }
}

impl Lowerer {
    /// Reject attribute combinations and targets that the native `ui!` rejects.
    pub(super) fn check_widget_attrs(
        &self,
        node: &WidgetNodeIr,
        widget: Option<WidgetId>,
        module: &str,
    ) -> Result<(), CompileError> {
        let fail =
            |detail: String, span| Err(CompileError::Unsupported { detail }.at(span, module));
        let is_label = matches!(widget, Some(WidgetId::Text | WidgetId::Button));
        let mut layout_keys = BTreeSet::new();
        let mut single = BTreeSet::new();
        for attr in &node.attrs {
            reject_float_attr(attr, module)?;
            let name = attr_name(attr);
            let span = attr_span(attr);
            let keys: &[&str] = match attr {
                WidgetAttrIr::FrameSingle(_) | WidgetAttrIr::FramePair(..) => &["width", "height"],
                WidgetAttrIr::Gap(_) => &["row_gap", "column_gap"],
                WidgetAttrIr::StyleField { spec, .. } if spec.target == StyleTarget::Layout => {
                    core::slice::from_ref(&spec.key)
                }
                _ => &[],
            };
            if keys.iter().any(|key| !layout_keys.insert(*key)) {
                return fail(format!("duplicate `{name}` attribute"), span);
            }
            if is_paragraph_attr(name) && !single.insert(name) {
                return fail(format!("duplicate `{name}` attribute"), span);
            }
            let supported = match attr {
                WidgetAttrIr::StyleField { .. } => {
                    fields_by_name(name).all(|field| match field.target {
                        StyleTarget::Text => is_label,
                        StyleTarget::Button => widget == Some(WidgetId::Button),
                        _ => true,
                    })
                }
                // Built-in widgets without text storage declare no such property.
                WidgetAttrIr::ComponentField { .. }
                    if matches!(name, "capacity" | "preedit_capacity") =>
                {
                    widget.is_none()
                }
                _ => true,
            };
            if !supported {
                return fail(format!("`{}` has no attribute `{name}`", node.name), span);
            }
        }
        Ok(())
    }

    pub(super) fn lower_widget_preset(
        &mut self,
        widget: Option<WidgetId>,
        expr: &Expr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        let Ok(ConstValue::StylePreset(style)) = self.eval_const_with_env(expr, env) else {
            return Err(CompileError::Unsupported {
                detail: format!(
                    "unresolved or non-preset `style:` expression `{}`",
                    quote::quote!(#expr)
                ),
            });
        };
        let mismatch = if style.paragraph.is_present() && widget != Some(WidgetId::Text) {
            Some("Text")
        } else if !style.button.is_empty() && widget != Some(WidgetId::Button) {
            Some("Button")
        } else {
            None
        };
        if let Some(target) = mismatch {
            return Err(CompileError::TypeMismatch {
                detail: format!("this `style:` preset applies only to `{target}`"),
            });
        }
        self.lower_style_ir(&style, ops)
    }

    /// The style fields the widget declares itself, directly or through its
    /// `style:` preset, as a `StyleField` bit mask.
    pub(super) fn explicit_style_mask(&self, node: &WidgetNodeIr, env: &ComposeEnv) -> u64 {
        let mut names: Vec<&str> = Vec::new();
        for attr in &node.attrs {
            match attr {
                WidgetAttrIr::FrameSingle(_) | WidgetAttrIr::FramePair(..) => {
                    names.extend(["width", "height"]);
                }
                WidgetAttrIr::Border(..) => names.extend(["border_color", "border_width"]),
                WidgetAttrIr::Gap(_) => names.extend(["row_gap", "column_gap"]),
                _ => names.push(attr_name(attr)),
            }
        }
        let mut mask = names
            .into_iter()
            .fold(0, |mask, name| mask | style_bits(name));
        let Some(ConstValue::StylePreset(style)) = node
            .style_preset
            .as_ref()
            .and_then(|preset| self.eval_const_with_env(&preset.expr, env).ok())
        else {
            return mask;
        };
        for entry in &style.common {
            mask |= match entry {
                StyleEntryIr::Field { spec, .. } => spec.id.raw_bit(),
                StyleEntryIr::FrameSingle { .. } | StyleEntryIr::FramePair { .. } => {
                    style_bits("width") | style_bits("height")
                }
                StyleEntryIr::Border { .. } => {
                    style_bits("border_color") | style_bits("border_width")
                }
                StyleEntryIr::Gap { .. } => style_bits("row_gap") | style_bits("column_gap"),
            };
        }
        for (spec, ..) in &style.button {
            mask |= spec.id.raw_bit();
        }
        if style.paragraph.is_present() {
            mask |= style_bits("paragraph");
        }
        for transform in &style.transforms {
            mask |= match transform {
                TransformStyleEntry::Field(name, _) => style_bits(name),
                TransformStyleEntry::UniformScale(_) => style_bits("scale"),
            };
        }
        mask
    }

    pub(super) fn widget_capacity(
        &self,
        node: &WidgetNodeIr,
        env: &ComposeEnv,
        preedit: bool,
    ) -> Result<Option<u16>, CompileError> {
        let Some(expr) = node.attrs.iter().find_map(|attr| match attr {
            WidgetAttrIr::Capacity(expr) if !preedit => Some(expr),
            WidgetAttrIr::PreeditCapacity(expr) if preedit => Some(expr),
            _ => None,
        }) else {
            return Ok(None);
        };
        match self.eval_const_with_env(expr, env) {
            Ok(ConstValue::Scalar(value, ExprTy::I32)) => value
                .as_i32()
                .ok()
                .and_then(|value| u16::try_from(value).ok())
                .filter(|value| *value < u16::MAX),
            _ => None,
        }
        .map(Some)
        .ok_or_else(|| {
            CompileError::Unsupported {
                detail: format!(
                    "`{}` requires a constant integer below {}",
                    if preedit {
                        "preedit_capacity"
                    } else {
                        "capacity"
                    },
                    u16::MAX
                ),
            }
            .at(expr.span(), &env.module_path)
        })
    }

    pub(super) fn lower_paragraph_overrides(
        &mut self,
        node: &WidgetNodeIr,
        widget: Option<WidgetId>,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        if !has_paragraph_override(node) {
            return Ok(());
        }
        let find = |wanted: &str| {
            node.attrs.iter().find_map(|attr| match attr {
                WidgetAttrIr::StyleField {
                    attr_name, expr, ..
                } if attr_name == wanted => Some(expr),
                _ => None,
            })
        };
        let base = find("paragraph").cloned().unwrap_or_else(|| {
            if widget == Some(WidgetId::Button) {
                syn::parse_quote!(ParagraphStyle::label())
            } else {
                syn::parse_quote!(ParagraphStyle::new())
            }
        });
        let overrides = PARAGRAPH_OVERRIDES.map(|(name, _)| find(name));
        let span = overrides
            .iter()
            .flatten()
            .next()
            .map_or_else(proc_macro2::Span::call_site, |expr| expr.span());
        let merged = merge_paragraph(base, overrides);
        self.lower_static_style_attr("paragraph", &merged, env, ops)
            .map_err(|error| error.at(span, &env.module_path))
    }

    /// Lower a non-reactive style value. A value computed from compose
    /// parameters binds to the property when it cannot be folded.
    pub(super) fn lower_widget_style_value(
        &mut self,
        widget: &str,
        name: &str,
        expr: &Expr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        let prop = mirui_schema::prop::reactive_prop(widget, name);
        let direct_parameter = matches!(unwrap_expr_wrappers(expr), Expr::Path(path)
            if env.is_runtime_param(&path_to_string(&path.path)));
        let prop = match prop {
            Some(prop) if direct_parameter => prop.id,
            _ => {
                let Err(error) = self.lower_static_style_attr(name, expr, env, ops) else {
                    return Ok(());
                };
                let mut uses_parameter = false;
                // Padding has no `${ .. }` form but takes a value computed once.
                let id = match prop {
                    _ if name == "padding" => PropId::Padding,
                    Some(prop) if prop.id != PropId::Paragraph => prop.id,
                    _ => return Err(error),
                };
                if !is_parameter_expr(expr, env, &mut uses_parameter) || !uses_parameter {
                    return Err(error);
                }
                id
            }
        };
        let pair = match unwrap_expr_wrappers(expr) {
            Expr::Tuple(tuple) if prop == PropId::Padding && tuple.elems.len() == 2 => {
                let (horizontal, vertical) = (&tuple.elems[0], &tuple.elems[1]);
                Some(syn::parse_quote!(Padding::hv(#horizontal, #vertical)))
            }
            _ => None,
        };
        let expr = pair.as_ref().unwrap_or(expr);
        let fn_idx = self.compile_expr_fn(name, expr, env, expected_ty_for_prop(prop), None)?;
        ops.push(BlueprintOp::BindReactiveProp {
            prop_id: prop as u16,
            fn_idx,
        });
        Ok(())
    }

    pub(super) fn padding_op(&self, expr: &Expr, env: &ComposeEnv) -> Option<BlueprintOp> {
        let px = |expr: &Expr| -> Option<i16> {
            let Ok(ConstValue::Scalar(value, ty)) = self.eval_const_with_env(expr, env) else {
                return None;
            };
            let whole =
                |value: Fixed| (Fixed::from_int(value.to_int()) == value).then(|| value.to_int());
            let px = match ty {
                ExprTy::I32 => value.as_i32().ok(),
                ExprTy::Fixed => value.as_fixed().ok().and_then(whole),
                ExprTy::Dimension => match value.as_dimension() {
                    Ok(Dimension::Px(value)) => whole(value),
                    _ => None,
                },
                _ => None,
            }?;
            i16::try_from(px).ok()
        };
        let hv = |h_px, v_px| BlueprintOp::SetPaddingHvPx { h_px, v_px };
        let all = |all_px| BlueprintOp::SetPaddingPx { all_px };
        match unwrap_expr_wrappers(expr) {
            Expr::Tuple(pair) if pair.elems.len() == 2 => {
                Some(hv(px(&pair.elems[0])?, px(&pair.elems[1])?))
            }
            Expr::Path(path) if path_to_string(&path.path).ends_with("Padding::ZERO") => {
                Some(all(0))
            }
            Expr::Call(call) => {
                let Expr::Path(func) = call.func.as_ref() else {
                    return px(expr).map(all);
                };
                let name = path_to_string(&func.path);
                let Some((owner, method)) = name.rsplit_once("::") else {
                    return px(expr).map(all);
                };
                if !owner.ends_with("Padding") {
                    return px(expr).map(all);
                }
                let args: Vec<_> = call.args.iter().map(px).collect::<Option<_>>()?;
                match (method, args.as_slice()) {
                    ("all" | "px" | "from_dim", [v]) => Some(all(*v)),
                    ("hv" | "hv_px" | "hv_dim", [h, v]) => Some(hv(*h, *v)),
                    ("horizontal", [h]) => Some(hv(*h, 0)),
                    ("vertical", [v]) => Some(hv(0, *v)),
                    _ => None,
                }
            }
            _ => px(expr).map(all),
        }
    }
}
