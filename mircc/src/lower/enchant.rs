//! Normalize Rust component syntax into schema-ordered enchant arguments.

use mirui::types::{Fixed, Transform3D};
use mirui_schema::enchant::{EnchantArgDesc, EnchantId, enchant_by_name};
use mirui_schema::prop::PropValueKind;
use mirvm::format::{BlueprintOp, FunctionFlags, Inst, Op};
use mirvm::val::Val;
use syn::{Expr, Member, Path, parse_quote};

use super::Lowerer;
use super::types::{ComposeEnv, ConstValue, ExprTy, path_tail, unwrap_expr_wrappers};
use crate::error::CompileError;

impl Lowerer {
    pub(super) fn lower_enchant(
        &mut self,
        expr: &Expr,
        env: &ComposeEnv,
    ) -> Result<(bool, BlueprintOp), CompileError> {
        let invalid = || CompileError::Unsupported {
            detail: format!("invalid component enchant `{}`", quote::quote!(#expr)),
        };
        let (path, constructor) = enchant_path(expr).ok_or_else(invalid)?;
        let name = path
            .segments
            .iter()
            .rev()
            .nth(usize::from(constructor))
            .ok_or_else(invalid)?
            .ident
            .to_string();
        let (id, schema, id_ref, early) = if let Some(desc) = enchant_by_name(&name) {
            (
                desc.id,
                desc.args,
                desc.supports_id_ref,
                desc.run_before_props,
            )
        } else {
            let (id, desc) = self.find_ext_enchant(&name).ok_or_else(invalid)?;
            (id, desc.args, desc.supports_id_ref, desc.run_before_props)
        };
        if (id_ref && early) || schema.len() > 6 {
            return Err(invalid());
        }

        let mut args = normalize(expr, &name, schema).ok_or_else(invalid)?;
        let mut constants = [None; 6];
        for ((expr, desc), constant) in args.iter_mut().zip(schema).zip(&mut constants) {
            if id_ref
                && desc.kind == PropValueKind::Entity
                && let Some(inner) = wrapped_call(expr, "id")
            {
                *expr = inner.clone();
            }
            if desc.optional
                && let Some(inner) = wrapped_call(expr, "Some")
            {
                *expr = inner.clone();
            }
            if desc.optional && path_tail(expr).as_deref() == Some("None") {
                *constant = Some(Val::NONE);
            } else {
                *constant = self.enchant_const(expr, env, desc.kind);
            }
        }
        if id == EnchantId::OffscreenRender as u16
            && constants[0]
                .and_then(|val| val.as_fixed().ok())
                .is_some_and(|scale| scale <= Fixed::ZERO)
        {
            return Err(invalid());
        }

        let mut indices = [0; 6];
        let arg_count = schema.len() as u8;
        let op = if constants[..schema.len()].iter().all(Option::is_some) {
            for (index, value) in indices.iter_mut().zip(constants).take(schema.len()) {
                *index = self.builder.add_const(value.unwrap());
            }
            BlueprintOp::AttachEnchant {
                enchant_id: id,
                arg_count,
                const_args: indices,
            }
        } else {
            for (((expr, desc), value), index) in
                args.iter().zip(schema).zip(constants).zip(&mut indices)
            {
                *index = if let Some(value) = value {
                    let name = self.next_synth_name("enchant_arg");
                    let pool_index = self.builder.add_const(value);
                    self.add_function_checked(
                        &name,
                        FunctionFlags::EFFECT,
                        0,
                        0,
                        1,
                        vec![
                            Inst::new(Op::PushConst, 0, pool_index),
                            Inst::op(Op::ReturnVal),
                        ],
                    )
                } else {
                    let expected = match desc.kind {
                        PropValueKind::Fixed => ExprTy::Fixed,
                        PropValueKind::Transform3D => ExprTy::Transform3D,
                        _ => ExprTy::Unknown,
                    };
                    self.compile_expr_fn("enchant_arg", expr, env, expected, None)?
                };
            }
            BlueprintOp::AttachEnchantDynamic {
                enchant_id: id,
                arg_count,
                arg_fns: indices,
            }
        };
        Ok((early, op))
    }

    fn enchant_const(&mut self, expr: &Expr, env: &ComposeEnv, kind: PropValueKind) -> Option<Val> {
        match kind {
            PropValueKind::Fixed => return self.eval_fixed(expr, env).ok().map(Val::fixed),
            PropValueKind::Transition => return self.eval_transition(expr).ok(),
            PropValueKind::Transform3D => {
                let value = self.eval_transform_3d(expr, env).ok()?;
                return Some(self.builder.add_const_blob(Val::encode_transform_3d(value)));
            }
            PropValueKind::Transform => {
                let value = Transform3D::from_affine(self.eval_enchant_transform(expr, env).ok()?);
                return Some(self.builder.add_const_blob(Val::encode_transform_3d(value)));
            }
            PropValueKind::Enum => {
                if let Some(value) = enchant_enum(expr) {
                    return Some(Val::u32(value));
                }
            }
            _ => {}
        }
        match self.eval_const_with_env(expr, env).ok()? {
            ConstValue::Scalar(val, _) => Some(val),
            ConstValue::Str(text) => Some(Val::const_str(self.builder.add_str(&text))),
            _ => None,
        }
    }
}

fn wrapped_call<'a>(expr: &'a Expr, name: &str) -> Option<&'a Expr> {
    if let Expr::Call(call) = unwrap_expr_wrappers(expr)
        && path_tail(&call.func).as_deref() == Some(name)
        && call.args.len() == 1
    {
        return call.args.first();
    }
    None
}

fn enchant_path(expr: &Expr) -> Option<(&Path, bool)> {
    match unwrap_expr_wrappers(expr) {
        Expr::MethodCall(call) => enchant_path(&call.receiver),
        Expr::Struct(value) => Some((&value.path, false)),
        Expr::Call(call) if let Expr::Path(path) = call.func.as_ref() => {
            let tail = path.path.segments.last()?.ident.to_string();
            Some((
                &path.path,
                matches!(tail.as_str(), "new" | "default" | "with_scale" | "label"),
            ))
        }
        Expr::Path(path) => {
            let tail = path.path.segments.last()?.ident.to_string();
            let qualifier = path
                .path
                .segments
                .iter()
                .rev()
                .nth(1)
                .map(|seg| seg.ident.to_string());
            let associated = matches!(
                qualifier.as_deref(),
                Some("PointerFocus" | "UserState" | "TouchAction" | "TransformOrigin")
            ) && enchant_by_name(&tail).is_none();
            Some((&path.path, associated))
        }
        _ => None,
    }
}

fn enchant_enum(expr: &Expr) -> Option<u32> {
    let Expr::Path(path) = unwrap_expr_wrappers(expr) else {
        return None;
    };
    let mut segments = path.path.segments.iter().rev();
    let variant = segments.next()?.ident.to_string();
    let ty = segments.next()?.ident.to_string();
    let variants: &[&str] = match ty.as_str() {
        "PointerFocus" => &["Automatic", "Preserve"],
        "UserState" => &["Disabled", "Errored"],
        "TouchAction" => &["Auto", "None", "PanX", "PanY"],
        "ScrollAxis" => &["Vertical", "Horizontal", "Both"],
        _ => return None,
    };
    variants
        .iter()
        .position(|name| *name == variant)
        .map(|index| index as u32)
}

fn default_args(name: &str) -> Vec<Option<Expr>> {
    let zero = || Some(parse_quote!(Fixed::ZERO));
    let none = || Some(parse_quote!(None));
    match name {
        "OffscreenRender" => vec![Some(parse_quote!(Fixed::ONE)), Some(parse_quote!(255))],
        "DropShadow" => vec![
            None,
            Some(parse_quote!(4)),
            Some(parse_quote!(2)),
            Some(parse_quote!(2)),
            Some(parse_quote!(ColorToken::Shadow)),
            Some(parse_quote!(180)),
        ],
        "DropGlow" => vec![
            None,
            Some(parse_quote!(8)),
            Some(parse_quote!(ColorToken::Primary)),
            Some(parse_quote!(180)),
        ],
        "BackgroundBlur" => vec![None, zero()],
        "FollowBounds" => vec![
            None,
            Some(parse_quote!(false)),
            zero(),
            zero(),
            zero(),
            none(),
        ],
        "MirrorOf" => vec![None, Some(parse_quote!(0))],
        "TemporalMix" => vec![None, Some(parse_quote!(128))],
        "ScrollConfig" => vec![
            Some(parse_quote!(ScrollAxis::Vertical)),
            Some(parse_quote!(true)),
            zero(),
            zero(),
            none(),
        ],
        _ => Vec::new(),
    }
}

fn normalize(expr: &Expr, name: &str, schema: &[EnchantArgDesc]) -> Option<Vec<Expr>> {
    let fields = normalize_fields(expr, name, schema)?;
    fields
        .into_iter()
        .zip(schema)
        .map(|(value, field)| value.or_else(|| field.optional.then(|| parse_quote!(None))))
        .collect()
}

fn normalize_fields(
    expr: &Expr,
    name: &str,
    schema: &[EnchantArgDesc],
) -> Option<Vec<Option<Expr>>> {
    let field_index = |name: &str| schema.iter().position(|desc| desc.name == name);
    let mut fields = default_args(name);
    fields.resize_with(schema.len(), || None);
    match unwrap_expr_wrappers(expr) {
        Expr::MethodCall(call) => {
            fields = normalize_fields(&call.receiver, name, schema)?;
            let method = call.method.to_string();
            let field = method.strip_prefix("with_")?;
            match (field, call.args.len()) {
                ("offset", 2) => {
                    fields[field_index("offset_x")?] = Some(call.args[0].clone());
                    fields[field_index("offset_y")?] = Some(call.args[1].clone());
                }
                (_, 1) => fields[field_index(field)?] = Some(call.args[0].clone()),
                _ => return None,
            }
        }
        Expr::Struct(value) => {
            if let Some(base) = &value.rest {
                fields = normalize_fields(base, name, schema)?;
            } else {
                fields.fill(None);
            }
            for field in &value.fields {
                let Member::Named(ident) = &field.member else {
                    return None;
                };
                let index = field_index(&ident.to_string())?;
                fields[index] = Some(field.expr.clone());
            }
        }
        Expr::Call(call) => {
            let method = path_tail(&call.func)?;
            let count = match (name, method.as_str()) {
                ("OffscreenRender", "new" | "default") | ("ScrollConfig", "default") => 0,
                ("OffscreenRender", "with_scale") => 1,
                ("Text", "new" | "label") => {
                    let label = method == "label";
                    fields[1] = Some(parse_quote!(#label));
                    1
                }
                (
                    "DropShadow" | "DropGlow" | "BackgroundBlur" | "FollowBounds" | "MirrorOf"
                    | "TemporalMix",
                    "new",
                ) => 1,
                (_, "new") => schema.len(),
                _ if method == name => schema.len(),
                _ => return None,
            };
            if call.args.len() != count {
                return None;
            }
            for (field, value) in fields.iter_mut().zip(&call.args) {
                *field = Some(value.clone());
            }
        }
        Expr::Path(_) if schema.is_empty() => {}
        Expr::Path(_) if matches!(name, "PointerFocus" | "UserState" | "TouchAction") => {
            enchant_enum(expr)?;
            fields[0] = Some(expr.clone());
        }
        Expr::Path(_) if name == "TransformOrigin" => {
            let value: Expr = match path_tail(expr)?.as_str() {
                "CENTRE" => parse_quote!(0.5),
                "TOP_LEFT" => parse_quote!(0),
                _ => return None,
            };
            fields[0] = Some(value.clone());
            fields[1] = Some(value);
        }
        _ => return None,
    }
    Some(fields)
}
