//! Compile-time constant, style preset, dimension, and widget-spec evaluation.

use std::collections::BTreeMap;

use miril::style::parse_style;
use mirui::anim::{BOUNCY, INTERACTIVE, Presence, SMOOTH, SNAPPY, Transition};
use mirui::types::{Color, Fixed, Transform, Transform3D};
use mirui_schema::color::color_token_by_name;
use mirui_schema::{
    anim::{AnimTransitionSpec, PresenceSpec},
    ease::{EaseId, ease_by_name},
};
use mirvm::val::{Transform3DConstructor, Val};
use syn::{
    Block, Expr, ExprCall, ExprLit, ExprMacro, ExprPath, ExprUnary, FieldValue, Lit, Stmt, UnOp,
};

use super::Lowerer;
use super::types::{
    ComposeEnv, ConstValue, ExprTy, path_tail, path_to_string, unwrap_expr_wrappers,
};
use crate::error::CompileError;

impl Lowerer {
    pub(super) fn extract_struct_lit_defaults(
        &mut self,
        block: &Block,
        skip_fields: Option<&std::collections::BTreeSet<String>>,
    ) -> Result<Option<BTreeMap<String, Val>>, CompileError> {
        let Some(last) = block.stmts.last() else {
            return Ok(None);
        };
        let expr = match last {
            Stmt::Expr(e, _) => e,
            _ => return Ok(None),
        };
        let Expr::Struct(struct_expr) = expr else {
            return Ok(None);
        };
        let mut map = BTreeMap::new();
        for FieldValue { member, expr, .. } in &struct_expr.fields {
            let syn::Member::Named(ident) = member else {
                continue;
            };
            let fname = ident.to_string();
            if skip_fields.is_some_and(|skip| skip.contains(&fname)) {
                continue;
            }
            let val = self
                .eval_model_default_val(expr)
                .ok_or_else(|| CompileError::Unsupported {
                    detail: format!(
                        "model `new()` field `{ident}` initializer `{}` must be a compile-time constant",
                        quote::quote!(#expr)
                    ),
                })?;
            map.insert(fname, val);
        }
        Ok(Some(map))
    }

    pub(super) fn eval_model_default_val(&mut self, expr: &Expr) -> Option<Val> {
        let e = unwrap_expr_wrappers(expr);
        if let Ok(c) = self.eval_const_expr(e) {
            return match c {
                ConstValue::Scalar(val, _) => Some(val),
                ConstValue::Str(s) => {
                    let sidx = self.builder.add_str(&s);
                    Some(Val::const_str(sidx))
                }
                _ => None,
            };
        }
        // Handle `String::new()`, `String::from("...")`, `"..." .to_string()` / `.into()` / `.to_owned()`,
        // `Some(...)`, `Ok(...)`, `Err(...)`, and payload enum `MyEnum::Var(...)` in `Model::new()`!
        match e {
            Expr::Call(call) => {
                let Expr::Path(p) = call.func.as_ref() else {
                    return None;
                };
                let name = path_to_string(&p.path);
                if (name == "String::new" || name.ends_with("::String::new"))
                    && call.args.is_empty()
                {
                    let sidx = self.builder.add_str("");
                    return Some(Val::const_str(sidx));
                }
                if (name == "String::from" || name.ends_with("::String::from"))
                    && call.args.len() == 1
                {
                    return self.eval_model_default_val(&call.args[0]);
                }
                if (name == "Some"
                    || name == "Option::Some"
                    || name == "Ok"
                    || name == "Result::Ok")
                    && call.args.len() == 1
                {
                    return self.eval_model_default_val(&call.args[0]);
                }
                if (name == "Err" || name == "Result::Err") && call.args.len() == 1 {
                    return self
                        .eval_model_default_val(&call.args[0])
                        .map(Val::wrap_err);
                }
                if let Some((ty, var)) = name.rsplit_once("::")
                    && let Some(&(disc, Some(_))) =
                        self.enums.get(ty).and_then(|m| m.variants.get(var))
                    && call.args.len() == 1
                {
                    let inner = self.eval_model_default_val(&call.args[0])?;
                    return Val::enum_payload(disc as u16, inner).ok();
                }
                None
            }
            Expr::MethodCall(mc)
                if mc.args.is_empty()
                    && matches!(
                        mc.method.to_string().as_str(),
                        "to_string" | "to_owned" | "into"
                    ) =>
            {
                self.eval_model_default_val(&mc.receiver)
            }
            _ => None,
        }
    }

    pub(super) fn eval_const_expr(&self, expr: &Expr) -> Result<ConstValue, CompileError> {
        match expr {
            Expr::Lit(ExprLit { lit, .. }) => match lit {
                Lit::Int(i) => {
                    let v = i
                        .base10_parse::<i32>()
                        .map_err(|e| CompileError::Unsupported {
                            detail: e.to_string(),
                        })?;
                    Ok(ConstValue::Scalar(Val::i32(v), ExprTy::I32))
                }
                Lit::Float(f) => {
                    let v = f
                        .base10_parse::<f32>()
                        .map_err(|e| CompileError::Unsupported {
                            detail: e.to_string(),
                        })?;
                    Ok(ConstValue::Scalar(
                        Val::fixed(Fixed::from_f32(v)),
                        ExprTy::Fixed,
                    ))
                }
                Lit::Bool(b) => Ok(ConstValue::Scalar(Val::bool(b.value), ExprTy::Bool)),
                Lit::Str(s) => Ok(ConstValue::Str(s.value())),
                _ => Err(CompileError::Unsupported {
                    detail: "unsupported literal in const".into(),
                }),
            },
            Expr::Unary(ExprUnary {
                op: UnOp::Neg(_),
                expr,
                ..
            }) => match self.eval_const_expr(expr)? {
                ConstValue::Scalar(v, ExprTy::I32) => {
                    let n = v.as_i32().unwrap_or(0);
                    Ok(ConstValue::Scalar(Val::i32(-n), ExprTy::I32))
                }
                ConstValue::Scalar(v, ExprTy::Fixed) => {
                    let n = v.as_fixed().unwrap_or(Fixed::ZERO);
                    Ok(ConstValue::Scalar(Val::fixed(-n), ExprTy::Fixed))
                }
                _ => Err(CompileError::Unsupported {
                    detail: "unsupported unary negation in const".into(),
                }),
            },
            Expr::Path(p) => self.eval_const_path(p),
            Expr::Call(_) if transition_parts(expr).is_some() => self
                .eval_transition(expr)
                .map(|v| ConstValue::Scalar(v, ExprTy::Transition)),
            Expr::Struct(_) if transition_parts(expr).is_some() => self
                .eval_transition(expr)
                .map(|v| ConstValue::Scalar(v, ExprTy::Transition)),
            Expr::Call(call) => self.eval_const_call(call),
            Expr::Array(arr) => {
                let mut items = Vec::with_capacity(arr.elems.len());
                for elem in &arr.elems {
                    items.push(self.eval_const_expr(elem)?);
                }
                Ok(ConstValue::Array(items))
            }
            Expr::Macro(ExprMacro { mac, .. }) => {
                if mac.path.is_ident("style") {
                    let ir = parse_style(mac.tokens.clone()).map_err(|e| CompileError::Parse {
                        file: "style!".into(),
                        message: e.to_string(),
                    })?;
                    Ok(ConstValue::StylePreset(Box::new(ir)))
                } else {
                    Err(CompileError::Unsupported {
                        detail: "unsupported macro in const".into(),
                    })
                }
            }
            Expr::Paren(p) => self.eval_const_expr(&p.expr),
            Expr::Group(g) => self.eval_const_expr(&g.expr),
            _ => Err(CompileError::Unsupported {
                detail: "non-constant expression".into(),
            }),
        }
    }

    pub(super) fn eval_presence_expr(&self, expr: &Expr) -> Result<PresenceSpec, CompileError> {
        let invalid = || CompileError::Unsupported {
            detail: format!(
                "invalid constant presence expression `{}`",
                quote::quote!(#expr)
            ),
        };
        let to_presence = |spec| Presence::try_from(spec).map_err(|_| invalid());
        let transition = |expr| {
            let spec = self
                .eval_transition(expr)?
                .transition_spec()
                .ok_or_else(invalid)?;
            Transition::try_from(spec).map_err(|_| invalid())
        };
        let presence = match unwrap_expr_wrappers(expr) {
            Expr::Path(p) => match self.eval_const_path(p)? {
                ConstValue::Presence(spec) => return Ok(spec),
                _ => return Err(invalid()),
            },
            Expr::Call(call)
                if matches!(call.func.as_ref(), Expr::Path(p) if path_to_string(&p.path).ends_with("Presence::new"))
                    && call.args.len() == 1 =>
            {
                Presence::new(transition(&call.args[0])?)
            }
            Expr::MethodCall(call) => {
                let receiver = match self.eval_transition(&call.receiver) {
                    Ok(value) => Presence::new(
                        Transition::try_from(value.transition_spec().ok_or_else(invalid)?)
                            .map_err(|_| invalid())?,
                    ),
                    Err(_) => to_presence(self.eval_presence_expr(&call.receiver)?)?,
                };
                let fixed = |idx: usize| self.eval_fixed(&call.args[idx], &ComposeEnv::default());
                let int = |idx: usize| self.eval_int(&call.args[idx], &ComposeEnv::default());
                match (call.method.to_string().as_str(), call.args.len()) {
                    ("fade", 0) => receiver.fade(),
                    ("opacity", 1) => {
                        receiver.opacity(u8::try_from(int(0)?).map_err(|_| invalid())?)
                    }
                    ("scale", 1) => receiver.scale(fixed(0)?),
                    ("scale_xy", 2) => receiver.scale_xy(fixed(0)?, fixed(1)?),
                    ("slide", 2) => receiver.slide(fixed(0)?, fixed(1)?),
                    ("slide_px", 2) => receiver.slide_px(int(0)?, int(1)?),
                    ("rotate", 1) => receiver.rotate(fixed(0)?),
                    ("rotate_deg", 1) => receiver.rotate_deg(int(0)?),
                    _ => return Err(invalid()),
                }
            }
            _ => return Err(invalid()),
        };
        presence.try_into().map_err(|_| invalid())
    }

    pub(super) fn eval_transform_3d(
        &self,
        expr: &Expr,
        env: &ComposeEnv,
    ) -> Result<Transform3D, CompileError> {
        match unwrap_expr_wrappers(expr) {
            Expr::Path(path) if path_to_string(&path.path).ends_with("Transform3D::IDENTITY") => {
                Ok(Transform3D::IDENTITY)
            }
            Expr::Call(call) if let Expr::Path(path) = call.func.as_ref() => {
                let kind = transform_3d_constructor(&path_to_string(&path.path))
                    .ok_or_else(invalid_transform)?;
                if call.args.len() != usize::from(kind.arity()) {
                    return Err(invalid_transform());
                }
                let a = self.eval_fixed(&call.args[0], env)?;
                let b = call
                    .args
                    .get(1)
                    .map(|arg| self.eval_fixed(arg, env))
                    .transpose()?
                    .unwrap_or(Fixed::ZERO);
                Ok(kind.apply(a, b))
            }
            Expr::MethodCall(call) if call.method == "compose" && call.args.len() == 1 => {
                let lhs = self.eval_transform_3d(&call.receiver, env)?;
                let rhs = self.eval_transform_3d(&call.args[0], env)?;
                Ok(lhs.compose(&rhs))
            }
            Expr::Reference(reference) => self.eval_transform_3d(&reference.expr, env),
            _ => Err(invalid_transform()),
        }
    }

    pub(super) fn eval_enchant_transform(
        &self,
        expr: &Expr,
        env: &ComposeEnv,
    ) -> Result<Transform, CompileError> {
        match unwrap_expr_wrappers(expr) {
            Expr::Path(path) if path_to_string(&path.path).ends_with("Transform::IDENTITY") => {
                Ok(Transform::IDENTITY)
            }
            Expr::Call(call) if let Expr::Path(path) = call.func.as_ref() => {
                let name = path_to_string(&path.path);
                let mut parts = name.rsplit("::");
                let method = parts.next().ok_or_else(invalid_transform)?;
                if parts.next() != Some("Transform") {
                    return Err(invalid_transform());
                }
                let fixed = |index| self.eval_fixed(&call.args[index], env);
                match (method, call.args.len()) {
                    ("translate", 2) => Ok(Transform::translate(fixed(0)?, fixed(1)?)),
                    ("scale", 2) => Ok(Transform::scale(fixed(0)?, fixed(1)?)),
                    ("skew_deg", 2) => Ok(Transform::skew_deg(fixed(0)?, fixed(1)?)),
                    ("rotate_deg", 1) => Ok(Transform::rotate_deg(fixed(0)?)),
                    _ => Err(invalid_transform()),
                }
            }
            Expr::MethodCall(call) if call.method == "compose" && call.args.len() == 1 => {
                let lhs = self.eval_enchant_transform(&call.receiver, env)?;
                let rhs = self.eval_enchant_transform(&call.args[0], env)?;
                Ok(lhs.compose(&rhs))
            }
            Expr::Reference(reference) => self.eval_enchant_transform(&reference.expr, env),
            _ => Err(invalid_transform()),
        }
    }

    pub(super) fn eval_int(&self, expr: &Expr, env: &ComposeEnv) -> Result<i32, CompileError> {
        if let ConstValue::Scalar(value, _) = self.eval_const_with_env(expr, env)?
            && let Ok(number) = value.as_i32()
        {
            return Ok(number);
        }
        Err(CompileError::TypeMismatch {
            detail: "expected a constant integer".into(),
        })
    }

    pub(super) fn eval_fixed(&self, expr: &Expr, env: &ComposeEnv) -> Result<Fixed, CompileError> {
        if let ConstValue::Scalar(value, _) = self.eval_const_with_env(expr, env)?
            && let Ok(number) = value.as_fixed()
        {
            return Ok(number);
        }
        Err(CompileError::TypeMismatch {
            detail: "expected a constant Fixed value".into(),
        })
    }

    pub(super) fn eval_transition(&self, expr: &Expr) -> Result<Val, CompileError> {
        let expr = unwrap_expr_wrappers(expr);
        let Some(parts) = transition_parts(expr) else {
            return match self.eval_const_expr(expr)? {
                ConstValue::Scalar(val, ExprTy::Transition) => Ok(val),
                _ => Err(invalid_transition()),
            };
        };
        let ConstValue::Scalar(duration, _) = self.eval_const_expr(parts.duration)? else {
            return Err(invalid_transition());
        };
        let duration_ms = duration
            .as_u32()
            .ok()
            .and_then(|n| u16::try_from(n).ok())
            .ok_or_else(invalid_transition)?;
        let param_raw = if let Some(bounce) = parts.bounce {
            let ConstValue::Scalar(bounce, _) = self.eval_const_expr(bounce)? else {
                return Err(invalid_transition());
            };
            bounce
                .as_fixed()
                .map_err(|_| invalid_transition())?
                .to_bits()
        } else {
            0
        };
        Ok(Val::transition(AnimTransitionSpec {
            kind_or_ease: parts.kind,
            pad: 0,
            duration_ms,
            param_raw,
        }))
    }

    pub(super) fn eval_const_path(&self, path: &ExprPath) -> Result<ConstValue, CompileError> {
        let joined = path_to_string(&path.path);
        if joined == "None" || joined == "Option::None" || joined.ends_with("::Option::None") {
            return Ok(ConstValue::Scalar(Val::NONE, ExprTy::Option));
        }
        if let Some(c) = self.consts.get(&joined) {
            return Ok(c.clone());
        }
        let preset = match joined.rsplit("::").next() {
            Some("SMOOTH") => Some(SMOOTH),
            Some("SNAPPY") => Some(SNAPPY),
            Some("BOUNCY") => Some(BOUNCY),
            Some("INTERACTIVE") => Some(INTERACTIVE),
            _ => None,
        };
        if let Some(transition) = preset {
            return Ok(ConstValue::Scalar(
                transition_val(transition),
                ExprTy::Transition,
            ));
        }
        if let Some((ty, var)) = joined.rsplit_once("::") {
            if ty.ends_with("ColorToken")
                && let Some(tok) = color_token_by_name(var)
            {
                return Ok(ConstValue::Scalar(
                    Val::builtin_color_token(tok),
                    ExprTy::ColorToken,
                ));
            }
            if ty == "FlexDirection" || ty.ends_with("::FlexDirection") {
                let value = match var {
                    "Row" => 0,
                    "Column" => 1,
                    "Stack" => 2,
                    _ => return Err(CompileError::UndefinedSymbol { name: joined }),
                };
                return Ok(ConstValue::Scalar(Val::u32(value), ExprTy::U32));
            }
            if ty.ends_with("Fixed") {
                match var {
                    "ZERO" => {
                        return Ok(ConstValue::Scalar(Val::fixed(Fixed::ZERO), ExprTy::Fixed));
                    }
                    "ONE" => return Ok(ConstValue::Scalar(Val::fixed(Fixed::ONE), ExprTy::Fixed)),
                    "HALF" => {
                        return Ok(ConstValue::Scalar(Val::fixed(Fixed::HALF), ExprTy::Fixed));
                    }
                    _ => {}
                }
            }
            if ty.ends_with("Dimension") {
                match var {
                    "AUTO" => {
                        return Ok(ConstValue::Scalar(Val::dimension_auto(), ExprTy::Dimension));
                    }
                    "FULL" => {
                        return Ok(ConstValue::Scalar(
                            Val::dimension_percent(Fixed::from_int(100)),
                            ExprTy::Dimension,
                        ));
                    }
                    "ZERO" => {
                        return Ok(ConstValue::Scalar(
                            Val::dimension_px_fixed(Fixed::ZERO),
                            ExprTy::Dimension,
                        ));
                    }
                    _ => {}
                }
            }
            if ty.ends_with("CompositeMode") {
                let raw = match var {
                    "SourceOver" => Some(0u32),
                    "Add" => Some(1),
                    "Screen" => Some(2),
                    "Multiply" => Some(3),
                    "Darken" => Some(4),
                    "Lighten" => Some(5),
                    "Difference" => Some(6),
                    _ => None,
                };
                if let Some(raw) = raw {
                    return Ok(ConstValue::Scalar(Val::u32(raw), ExprTy::U32));
                }
            }
            if ty.ends_with("PhysicalKey")
                && let Some(key) = parse_physical_key(var)
            {
                return Ok(ConstValue::Scalar(
                    Val::enum_val(0, key as u32),
                    ExprTy::Enum(0),
                ));
            }
            if let Some(meta) = self.enums.get(ty)
                && let Some(&(disc, None)) = meta.variants.get(var)
            {
                let val = if meta.has_payloads {
                    Val::enum_payload(disc as u16, Val::UNIT).expect("unit payload")
                } else {
                    Val::enum_val(meta.type_id, disc)
                };
                return Ok(ConstValue::Scalar(val, ExprTy::Enum(meta.type_id)));
            }
        }
        let short = joined.rsplit("::").next().unwrap_or(&joined);
        if matches!(
            short,
            "ICON_HOME"
                | "ICON_CHECK"
                | "ICON_CROSS"
                | "ICON_PLUS"
                | "ICON_MINUS"
                | "ICON_ARROW_RIGHT"
                | "ICON_ARROW_LEFT"
                | "ICON_ARROW_UP"
                | "ICON_ARROW_DOWN"
                | "ICON_CHEVRON_RIGHT"
                | "ICON_CHEVRON_LEFT"
                | "ICON_CHEVRON_UP"
                | "ICON_CHEVRON_DOWN"
                | "ICON_STAR"
                | "ICON_HEART"
                | "ICON_PLAY"
                | "ICON_PAUSE"
                | "ICON_STOP"
                | "ICON_CIRCLE"
                | "ICON_SQUARE"
        ) {
            return Ok(ConstValue::Str(short.into()));
        }
        Err(CompileError::UndefinedSymbol { name: joined })
    }

    pub(super) fn eval_const_call(&self, call: &ExprCall) -> Result<ConstValue, CompileError> {
        let Expr::Path(func_path) = call.func.as_ref() else {
            return Err(CompileError::Unsupported {
                detail: "non-path call in const".into(),
            });
        };
        let name = path_to_string(&func_path.path);
        if name.ends_with("Transition::immediate") && call.args.is_empty() {
            return Ok(ConstValue::Scalar(
                transition_val(Transition::immediate()),
                ExprTy::Transition,
            ));
        }
        let args: Vec<ConstValue> = call
            .args
            .iter()
            .map(|a| self.eval_const_expr(a))
            .collect::<Result<_, _>>()?;
        let as_i32 = |c: &ConstValue| -> Result<i32, CompileError> {
            match c {
                ConstValue::Scalar(v, ExprTy::I32) => {
                    v.as_i32().map_err(|_| CompileError::TypeMismatch {
                        detail: "expected i32".into(),
                    })
                }
                ConstValue::Scalar(v, ExprTy::U32) => Ok(v.as_u32().unwrap_or(0) as i32),
                _ => Err(CompileError::TypeMismatch {
                    detail: "expected integer".into(),
                }),
            }
        };
        let as_fixed = |c: &ConstValue| -> Result<Fixed, CompileError> {
            match c {
                ConstValue::Scalar(v, ExprTy::Fixed) => Ok(v.as_fixed().unwrap_or(Fixed::ZERO)),
                ConstValue::Scalar(v, ExprTy::I32) => Ok(Fixed::from_int(v.as_i32().unwrap_or(0))),
                _ => Err(CompileError::TypeMismatch {
                    detail: "expected Fixed".into(),
                }),
            }
        };

        if name.ends_with("Fixed::from_int") && args.len() == 1 {
            return Ok(ConstValue::Scalar(
                Val::fixed(Fixed::from_int(as_i32(&args[0])?)),
                ExprTy::Fixed,
            ));
        }
        if name.ends_with("Fixed::sin_deg") && args.len() == 1 {
            return Ok(ConstValue::Scalar(
                Val::fixed(Fixed::sin_deg(as_fixed(&args[0])?)),
                ExprTy::Fixed,
            ));
        }
        if name.ends_with("Fixed::cos_deg") && args.len() == 1 {
            return Ok(ConstValue::Scalar(
                Val::fixed(Fixed::cos_deg(as_fixed(&args[0])?)),
                ExprTy::Fixed,
            ));
        }
        if name.ends_with("Fixed::from_bits") && args.len() == 1 {
            return Ok(ConstValue::Scalar(
                Val::fixed(Fixed::from_bits(as_i32(&args[0])?)),
                ExprTy::Fixed,
            ));
        }
        if name.ends_with("Fixed::from_ratio") && args.len() == 2 && as_i32(&args[1])? != 0 {
            return Ok(ConstValue::Scalar(
                Val::fixed(Fixed::from_ratio(as_i32(&args[0])?, as_i32(&args[1])?)),
                ExprTy::Fixed,
            ));
        }
        if name.ends_with("Fixed::from_f32") && args.len() == 1 {
            return Ok(ConstValue::Scalar(
                Val::fixed(as_fixed(&args[0])?),
                ExprTy::Fixed,
            ));
        }
        if name.ends_with("Dimension::px") && args.len() == 1 {
            return Ok(ConstValue::Scalar(
                Val::dimension_px_fixed(as_fixed(&args[0])?),
                ExprTy::Dimension,
            ));
        }
        if name.ends_with("Dimension::percent") && args.len() == 1 {
            return Ok(ConstValue::Scalar(
                Val::dimension_percent(as_fixed(&args[0])?),
                ExprTy::Dimension,
            ));
        }
        if name.ends_with("Color::rgba") && args.len() == 4 {
            let c = Color::rgba(
                as_i32(&args[0])? as u8,
                as_i32(&args[1])? as u8,
                as_i32(&args[2])? as u8,
                as_i32(&args[3])? as u8,
            );
            return Ok(ConstValue::Scalar(Val::color(c), ExprTy::Color));
        }
        if name.ends_with("Color::rgb") && args.len() == 3 {
            let c = Color::rgb(
                as_i32(&args[0])? as u8,
                as_i32(&args[1])? as u8,
                as_i32(&args[2])? as u8,
            );
            return Ok(ConstValue::Scalar(Val::color(c), ExprTy::Color));
        }
        if name.ends_with("Color::hex") && args.len() == 1 {
            let h = as_i32(&args[0])? as u32;
            let c = Color::rgb(
                ((h >> 16) & 0xff) as u8,
                ((h >> 8) & 0xff) as u8,
                (h & 0xff) as u8,
            );
            return Ok(ConstValue::Scalar(Val::color(c), ExprTy::Color));
        }
        Err(CompileError::Unsupported {
            detail: format!("unsupported const call `{name}`"),
        })
    }

    pub(super) fn eval_walk_iterable(&self, expr: &Expr) -> Result<Vec<ConstValue>, CompileError> {
        match unwrap_expr_wrappers(expr) {
            Expr::Range(range) => {
                let start = range
                    .start
                    .as_ref()
                    .map(|e| self.eval_const_expr(e))
                    .transpose()?
                    .and_then(|c| match c {
                        ConstValue::Scalar(v, _) => v.as_i32().ok(),
                        _ => None,
                    })
                    .unwrap_or(0);
                let end = range
                    .end
                    .as_ref()
                    .map(|e| self.eval_const_expr(e))
                    .transpose()?
                    .and_then(|c| match c {
                        ConstValue::Scalar(v, _) => v.as_i32().ok(),
                        _ => None,
                    })
                    .ok_or_else(|| CompileError::Unsupported {
                        detail: "walk range requires constant upper bound".into(),
                    })?;
                let iter_end = match range.limits {
                    syn::RangeLimits::Closed(_) => end + 1,
                    syn::RangeLimits::HalfOpen(_) => end,
                };
                Ok((start..iter_end)
                    .map(|i| ConstValue::Scalar(Val::i32(i), ExprTy::I32))
                    .collect())
            }
            _ => match self.eval_const_expr(expr)? {
                ConstValue::Array(items) => Ok(items),
                _ => Err(CompileError::Unsupported {
                    detail: "walk iterable must be a constant range or const array".into(),
                }),
            },
        }
    }

    pub(super) fn eval_const_with_env(
        &self,
        expr: &Expr,
        env: &ComposeEnv,
    ) -> Result<ConstValue, CompileError> {
        if let Expr::Path(p) = expr
            && let Some(val) = env.const_overrides.get(&path_to_string(&p.path))
        {
            return Ok(val.clone());
        }
        self.eval_const_expr(expr)
    }

    pub(super) fn eval_dimension_val(&self, expr: &Expr) -> Result<Val, CompileError> {
        match self.eval_const_expr(expr)? {
            ConstValue::Scalar(v, ExprTy::Dimension) => Ok(v),
            ConstValue::Scalar(v, ExprTy::Fixed) => {
                Ok(Val::dimension_px_fixed(v.as_fixed().unwrap_or(Fixed::ZERO)))
            }
            ConstValue::Scalar(v, ExprTy::I32) => Ok(Val::dimension_px_fixed(Fixed::from_int(
                v.as_i32().unwrap_or(0),
            ))),
            _ => Err(CompileError::TypeMismatch {
                detail: "expected Dimension or numeric pixel value".into(),
            }),
        }
    }

    pub(super) fn eval_i16(&self, expr: &Expr) -> Result<i16, CompileError> {
        match self.eval_const_expr(expr)? {
            ConstValue::Scalar(v, ExprTy::I32) => {
                Ok(v.as_i32()
                    .unwrap_or(0)
                    .clamp(i16::MIN as i32, i16::MAX as i32) as i16)
            }
            ConstValue::Scalar(v, ExprTy::Fixed) => {
                Ok(v.as_fixed()
                    .unwrap_or(Fixed::ZERO)
                    .to_int()
                    .clamp(i16::MIN as i32, i16::MAX as i32) as i16)
            }
            _ => Err(CompileError::TypeMismatch {
                detail: "expected integer".into(),
            }),
        }
    }

    pub(super) fn try_eval_str(&self, expr: &Expr, env: &ComposeEnv) -> Option<String> {
        match self.eval_const_with_env(expr, env) {
            Ok(ConstValue::Str(s)) => Some(s),
            _ => None,
        }
    }

    pub(super) fn eval_class_list_str(&self, expr: &Expr, env: &ComposeEnv) -> Option<String> {
        if let Some(s) = self.try_eval_str(expr, env) {
            return Some(s);
        }
        if let Expr::Array(arr) = expr {
            let mut parts = Vec::with_capacity(arr.elems.len());
            for elem in &arr.elems {
                if let Some(s) = self.try_eval_str(elem, env) {
                    parts.push(s);
                }
            }
            if !parts.is_empty() {
                return Some(parts.join(" "));
            }
        }
        None
    }

    pub(super) fn extract_paragraph_style_spec(
        &self,
        expr: &Expr,
    ) -> Result<Option<String>, CompileError> {
        let mut chain: Vec<(&str, Vec<&Expr>)> = Vec::new();
        let mut cur = unwrap_expr_wrappers(expr);
        loop {
            match cur {
                Expr::MethodCall(mc) => {
                    let mname = mc.method.to_string();
                    let static_mname = match mname.as_str() {
                        "with_wrap" => "with_wrap",
                        "with_align" => "with_align",
                        "with_vertical_align" => "with_vertical_align",
                        "with_overflow" => "with_overflow",
                        "with_max_lines" => "with_max_lines",
                        "with_line_height" => "with_line_height",
                        "with_direction" => "with_direction",
                        other => {
                            return Err(CompileError::Unsupported {
                                detail: format!(
                                    "unsupported `ParagraphStyle::{other}` modifier in dynamic module"
                                ),
                            });
                        }
                    };
                    chain.push((static_mname, mc.args.iter().collect()));
                    cur = unwrap_expr_wrappers(&mc.receiver);
                }
                Expr::Call(call) => {
                    let Expr::Path(p) = call.func.as_ref() else {
                        return Ok(None);
                    };
                    let name = path_to_string(&p.path);
                    let base = if name.ends_with("ParagraphStyle::label") {
                        "label"
                    } else if name.ends_with("ParagraphStyle::label_start") {
                        "label_start"
                    } else if name.ends_with("ParagraphStyle::label_end") {
                        "label_end"
                    } else if name.ends_with("ParagraphStyle::default")
                        || name.ends_with("ParagraphStyle::new")
                    {
                        "default"
                    } else {
                        return Ok(None);
                    };
                    let mut spec = String::from(base);
                    for (method, args) in chain.into_iter().rev() {
                        let Some(arg0) = args.first().copied() else {
                            return Err(CompileError::Unsupported {
                                detail: format!("`ParagraphStyle::{method}` requires 1 argument"),
                            });
                        };
                        match method {
                            "with_wrap" => {
                                let v = match path_tail(arg0).as_deref() {
                                    Some("NoWrap") => "nowrap",
                                    Some("Word") => "word",
                                    Some("Grapheme") => "grapheme",
                                    _ => {
                                        return Err(CompileError::Unsupported {
                                            detail: "unsupported `TextWrap` variant in `with_wrap`"
                                                .into(),
                                        });
                                    }
                                };
                                spec.push_str(";wrap=");
                                spec.push_str(v);
                            }
                            "with_align" => {
                                let v = match path_tail(arg0).as_deref() {
                                    Some("Start") => "start",
                                    Some("Center") => "center",
                                    Some("End") => "end",
                                    Some("Justify") => "justify",
                                    _ => {
                                        return Err(CompileError::Unsupported {
                                            detail:
                                                "unsupported `TextAlign` variant in `with_align`"
                                                    .into(),
                                        });
                                    }
                                };
                                spec.push_str(";align=");
                                spec.push_str(v);
                            }
                            "with_vertical_align" => {
                                let v = match path_tail(arg0).as_deref() {
                                    Some("Start") => "start",
                                    Some("Center") => "center",
                                    Some("End") => "end",
                                    _ => {
                                        return Err(CompileError::Unsupported {
                                            detail: "unsupported `TextVerticalAlign` variant in `with_vertical_align`"
                                                .into(),
                                        });
                                    }
                                };
                                spec.push_str(";valign=");
                                spec.push_str(v);
                            }
                            "with_overflow" => {
                                let v = match path_tail(arg0).as_deref() {
                                    Some("Clip") => "clip",
                                    Some("Ellipsis") => "ellipsis",
                                    _ => {
                                        return Err(CompileError::Unsupported {
                                            detail: "unsupported `TextOverflow` variant in `with_overflow`"
                                                .into(),
                                        });
                                    }
                                };
                                spec.push_str(";overflow=");
                                spec.push_str(v);
                            }
                            "with_max_lines" => {
                                let Ok(ConstValue::Scalar(val, _)) = self.eval_const_expr(arg0)
                                else {
                                    return Err(CompileError::Unsupported {
                                        detail: "`with_max_lines` requires a constant integer"
                                            .into(),
                                    });
                                };
                                let lines = val.as_i32().unwrap_or(0).clamp(0, u16::MAX as i32);
                                spec.push_str(&format!(";max_lines={lines}"));
                            }
                            "with_line_height" => {
                                let Ok(ConstValue::Scalar(val, ty)) = self.eval_const_expr(arg0)
                                else {
                                    return Err(CompileError::Unsupported {
                                        detail: "`with_line_height` requires a constant number"
                                            .into(),
                                    });
                                };
                                let fixed = match ty {
                                    ExprTy::Fixed => val.as_fixed().unwrap_or(Fixed::ZERO),
                                    _ => Fixed::from_int(val.as_i32().unwrap_or(0)),
                                };
                                spec.push_str(&format!(";line_height={}", fixed.to_bits()));
                            }
                            "with_direction" => {
                                let v = match path_tail(arg0).as_deref() {
                                    Some("Auto") => "auto",
                                    Some("LeftToRight") => "ltr",
                                    Some("RightToLeft") => "rtl",
                                    _ => {
                                        return Err(CompileError::Unsupported {
                                            detail: "unsupported `TextDirection` variant in `with_direction`"
                                                .into(),
                                        });
                                    }
                                };
                                spec.push_str(";dir=");
                                spec.push_str(v);
                            }
                            _ => {}
                        }
                    }
                    return Ok(Some(spec));
                }
                _ => return Ok(None),
            }
        }
    }

    pub(super) fn extract_page_transition_spec(
        &self,
        expr: &Expr,
    ) -> Result<Option<String>, CompileError> {
        let mut dir_override: Option<&str> = None;
        let mut cur = unwrap_expr_wrappers(expr);
        if let Expr::MethodCall(mc) = cur
            && mc.method == "with_direction"
            && let Some(arg0) = mc.args.first()
        {
            dir_override = Some(match path_tail(arg0).as_deref() {
                Some("Forward") => "forward",
                Some("Backward") => "backward",
                _ => {
                    return Err(CompileError::Unsupported {
                        detail: "unsupported `PageDirection` variant in `with_direction`".into(),
                    });
                }
            });
            cur = unwrap_expr_wrappers(&mc.receiver);
        }
        match cur {
            Expr::Path(p) if path_to_string(&p.path).ends_with("PageTransition::None") => {
                Ok(Some(String::from("none")))
            }
            Expr::Call(call) => {
                let Expr::Path(p) = call.func.as_ref() else {
                    return Ok(None);
                };
                let name = path_to_string(&p.path);
                if name.ends_with("PageTransition::custom") && call.args.len() == 2 {
                    let enter = self.eval_presence_expr(&call.args[0])?;
                    let exit = self.eval_presence_expr(&call.args[1])?;
                    return Ok(Some(format!(
                        "custom:{}:{}",
                        encode_presence(enter),
                        encode_presence(exit)
                    )));
                }
                let kind = if name.ends_with("PageTransition::slide") {
                    "slide"
                } else if name.ends_with("PageTransition::fade") {
                    "fade"
                } else {
                    return Ok(None);
                };
                if call.args.len() != 1 {
                    return Err(invalid_transition());
                }
                let arg = &call.args[0];
                let mut spec = if let Ok(value) = self.eval_transition(arg) {
                    format!(
                        "{kind}:{}",
                        encode_transition(value.transition_spec().ok_or_else(invalid_transition)?)
                    )
                } else {
                    let (ms, ease) = self.extract_tween_ms_and_ease(arg)?;
                    format!("{kind}:{ms}:{ease}")
                };
                if let Some(dir) = dir_override {
                    spec.push(':');
                    spec.push_str(dir);
                }
                Ok(Some(spec))
            }
            _ => Ok(None),
        }
    }

    pub(super) fn extract_tween_ms_and_ease(
        &self,
        expr: &Expr,
    ) -> Result<(u16, &'static str), CompileError> {
        let e = unwrap_expr_wrappers(expr);
        if let Expr::Call(call) = e
            && let Expr::Path(p) = call.func.as_ref()
            && path_to_string(&p.path).ends_with("TweenConfig::new")
            && call.args.len() == 2
        {
            let ms = match self.eval_const_expr(&call.args[0]) {
                Ok(ConstValue::Scalar(v, _)) => {
                    v.as_i32().unwrap_or(200).clamp(0, u16::MAX as i32) as u16
                }
                _ => {
                    return Err(CompileError::Unsupported {
                        detail: "`TweenConfig::new` duration must be a constant integer".into(),
                    });
                }
            };
            let ease_expr = match unwrap_expr_wrappers(&call.args[1]) {
                Expr::Reference(r) => &r.expr,
                other => other,
            };
            let ease = match path_tail(ease_expr).as_deref() {
                Some("LINEAR") => "linear",
                Some("IN_QUAD") => "in_quad",
                Some("OUT_QUAD") => "out_quad",
                Some("IN_OUT_QUAD") => "in_out_quad",
                Some("IN_CUBIC") => "in_cubic",
                Some("OUT_CUBIC") => "out_cubic",
                Some("IN_OUT_CUBIC") => "in_out_cubic",
                _ => {
                    return Err(CompileError::Unsupported {
                        detail: "unsupported easing constant in `TweenConfig::new`".into(),
                    });
                }
            };
            return Ok((ms, ease));
        }
        if let Ok(ConstValue::Scalar(v, _)) = self.eval_const_expr(e) {
            return Ok((
                v.as_i32().unwrap_or(200).clamp(0, u16::MAX as i32) as u16,
                "out_cubic",
            ));
        }
        Err(CompileError::Unsupported {
            detail: "unsupported transition argument; expected `TweenConfig::new(ms, &ease::...)`"
                .into(),
        })
    }
}

fn encode_transition(spec: AnimTransitionSpec) -> String {
    format!(
        "{},{},{}",
        spec.kind_or_ease, spec.duration_ms, spec.param_raw
    )
}

fn encode_presence(spec: PresenceSpec) -> String {
    format!(
        "{},{},{},{},{},{},{},{}",
        encode_transition(spec.transition),
        spec.mask,
        spec.translate_x_raw,
        spec.translate_y_raw,
        spec.scale_x_raw,
        spec.scale_y_raw,
        spec.rotate_deg_raw,
        spec.opacity,
    )
}

fn transition_val(transition: Transition) -> Val {
    Val::transition(transition.try_into().expect("built-in transition"))
}

pub(super) fn invalid_transition() -> CompileError {
    CompileError::TypeMismatch {
        detail: "expected a Transition using a built-in easing".into(),
    }
}

pub(super) struct TransitionParts<'a> {
    pub kind: u8,
    pub duration: &'a Expr,
    pub bounce: Option<&'a Expr>,
}

pub(super) fn transition_parts(expr: &Expr) -> Option<TransitionParts<'_>> {
    match unwrap_expr_wrappers(expr) {
        Expr::Struct(config)
            if config
                .path
                .segments
                .last()
                .is_some_and(|s| s.ident == "SpringConfig")
                && config.fields.len() == 2
                && config.rest.is_none() =>
        {
            let field = |name: &str| {
                config.fields.iter().find_map(|field| {
                    matches!(&field.member, syn::Member::Named(ident) if ident == name)
                        .then_some(&field.expr)
                })
            };
            Some(TransitionParts {
                kind: AnimTransitionSpec::SPRING,
                duration: field("duration_ms")?,
                bounce: Some(field("bounce")?),
            })
        }
        Expr::Call(call) if call.args.len() == 2 => {
            let Expr::Path(path) = call.func.as_ref() else {
                return None;
            };
            let name = path_to_string(&path.path);
            let duration = &call.args[0];
            let second = &call.args[1];
            if name.ends_with("Transition::spring") {
                return Some(TransitionParts {
                    kind: AnimTransitionSpec::SPRING,
                    duration,
                    bounce: Some(second),
                });
            }
            if name.ends_with("Transition::tween") || name.ends_with("TweenConfig::new") {
                let second = if let Expr::Reference(r) = second {
                    &r.expr
                } else {
                    second
                };
                let Expr::Path(path) = unwrap_expr_wrappers(second) else {
                    return None;
                };
                let name = path.path.segments.last()?.ident.to_string();
                let ease = ease_by_name(&name).or_else(|| {
                    let lower = name.to_ascii_lowercase();
                    match lower.as_str() {
                        "linear" => Some(EaseId::Linear),
                        "in" => Some(EaseId::EaseIn),
                        "out" => Some(EaseId::EaseOut),
                        "in_out" => Some(EaseId::EaseInOut),
                        _ => ease_by_name(&format!("ease_{lower}")),
                    }
                })?;
                return Some(TransitionParts {
                    kind: ease as u8,
                    duration,
                    bounce: None,
                });
            }
            None
        }
        _ => None,
    }
}

pub(super) fn transform_3d_constructor(path: &str) -> Option<Transform3DConstructor> {
    use Transform3DConstructor::*;
    let mut parts = path.rsplit("::");
    let method = parts.next()?;
    if parts.next()? != "Transform3D" {
        return None;
    }
    Some(match method {
        "translate" => Translate,
        "scale" => Scale,
        "rotate_deg" => RotateZ,
        "rotate_x_deg" => RotateX,
        "rotate_y_deg" => RotateY,
        "perspective" => Perspective,
        "rotate_x_perspective" => RotateXPerspective,
        "rotate_y_perspective" => RotateYPerspective,
        "perspective_xy" => PerspectiveXY,
        _ => return None,
    })
}

pub(super) fn parse_physical_key(name: &str) -> Option<mirui::input::event::input::PhysicalKey> {
    use mirui::input::event::input::PhysicalKey as K;
    Some(match name {
        "KeyA" => K::KeyA,
        "KeyB" => K::KeyB,
        "KeyC" => K::KeyC,
        "KeyD" => K::KeyD,
        "KeyE" => K::KeyE,
        "KeyF" => K::KeyF,
        "KeyG" => K::KeyG,
        "KeyH" => K::KeyH,
        "KeyI" => K::KeyI,
        "KeyJ" => K::KeyJ,
        "KeyK" => K::KeyK,
        "KeyL" => K::KeyL,
        "KeyM" => K::KeyM,
        "KeyN" => K::KeyN,
        "KeyO" => K::KeyO,
        "KeyP" => K::KeyP,
        "KeyQ" => K::KeyQ,
        "KeyR" => K::KeyR,
        "KeyS" => K::KeyS,
        "KeyT" => K::KeyT,
        "KeyU" => K::KeyU,
        "KeyV" => K::KeyV,
        "KeyW" => K::KeyW,
        "KeyX" => K::KeyX,
        "KeyY" => K::KeyY,
        "KeyZ" => K::KeyZ,
        "Digit0" => K::Digit0,
        "Digit1" => K::Digit1,
        "Digit2" => K::Digit2,
        "Digit3" => K::Digit3,
        "Digit4" => K::Digit4,
        "Digit5" => K::Digit5,
        "Digit6" => K::Digit6,
        "Digit7" => K::Digit7,
        "Digit8" => K::Digit8,
        "Digit9" => K::Digit9,
        "Space" => K::Space,
        "Enter" => K::Enter,
        "NumpadEnter" => K::NumpadEnter,
        "Escape" => K::Escape,
        "Tab" => K::Tab,
        "Backspace" => K::Backspace,
        "Delete" => K::Delete,
        "Insert" => K::Insert,
        "Home" => K::Home,
        "End" => K::End,
        "PageUp" => K::PageUp,
        "PageDown" => K::PageDown,
        "ArrowLeft" => K::ArrowLeft,
        "ArrowRight" => K::ArrowRight,
        "ArrowUp" => K::ArrowUp,
        "ArrowDown" => K::ArrowDown,
        "ShiftLeft" => K::ShiftLeft,
        "ShiftRight" => K::ShiftRight,
        "ControlLeft" => K::ControlLeft,
        "ControlRight" => K::ControlRight,
        "AltLeft" => K::AltLeft,
        "AltRight" => K::AltRight,
        "Minus" => K::Minus,
        "Equal" => K::Equal,
        "BracketLeft" => K::BracketLeft,
        "BracketRight" => K::BracketRight,
        "Comma" => K::Comma,
        "Period" => K::Period,
        "Slash" => K::Slash,
        "Backquote" => K::Backquote,
        "F1" => K::F1,
        "F2" => K::F2,
        "F3" => K::F3,
        "F4" => K::F4,
        "F5" => K::F5,
        "F6" => K::F6,
        "F7" => K::F7,
        "F8" => K::F8,
        "F9" => K::F9,
        "F10" => K::F10,
        "F11" => K::F11,
        "F12" => K::F12,
        _ => return None,
    })
}

pub(super) fn invalid_transform() -> CompileError {
    CompileError::Unsupported {
        detail: "invalid transform expression".into(),
    }
}
