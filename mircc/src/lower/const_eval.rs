//! Compile-time constant, style preset, dimension, and widget-spec evaluation.

use std::collections::BTreeMap;

use miril::style::parse_style;
use mirui::anim::{BOUNCY, INTERACTIVE, Presence, SMOOTH, SNAPPY, Transition};
use mirui::types::{Color, Fixed, Transform, Transform3D};
use mirui::ui::widgets::TextDocument;
use mirui_schema::color::color_token_by_name;
use mirui_schema::{
    anim::{AnimTransitionSpec, PresenceSpec, ease_by_short_name},
    ease::{BUILTIN_EASES, EaseId, ease_by_name},
    icon::IconId,
    key::PhysicalKey,
    layout::FlexDirection,
    render::CompositeMode,
    text::{
        PAGE_TRANSITION_EASE, PAGE_TRANSITION_MS, PageDirection, PageTransitionKind, ParagraphBase,
        ParagraphKey, TextAlign, TextDirection, TextOverflow, TextVerticalAlign, TextWrap,
    },
};
use mirvm::val::{Transform3DConstructor, Val};
use syn::{
    Block, Expr, ExprCall, ExprLit, ExprMacro, ExprPath, ExprUnary, FieldValue, Lit, Stmt, UnOp,
};

use super::Lowerer;
use super::types::{
    ComposeEnv, ConstValue, ExprTy, ident_name, path_tail, path_to_string, unwrap_expr_wrappers,
};
use crate::error::CompileError;

impl Lowerer {
    pub(super) fn extract_struct_lit_defaults(
        &mut self,
        block: &Block,
        skip_fields: Option<&std::collections::BTreeSet<String>>,
    ) -> Result<BTreeMap<String, Val>, CompileError> {
        let struct_expr = model_literal(block)?;
        let mut map = BTreeMap::new();
        for FieldValue { member, expr, .. } in &struct_expr.fields {
            let syn::Member::Named(ident) = member else {
                continue;
            };
            let fname = ident_name(ident);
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
                }
                .at(syn::spanned::Spanned::span(expr), ""))?;
            map.insert(fname, val);
        }
        Ok(map)
    }

    /// Evaluate the owned documents of a model `new()`: each starts from
    /// `TextDocument::new()`, optionally prepared through `set_capacity` and
    /// `set_text`, and enters the struct literal with `.into()`.
    pub(super) fn document_defaults(
        &mut self,
        block: &Block,
        documents: &[String],
    ) -> Result<BTreeMap<String, Val>, CompileError> {
        let literal = model_literal(block)?;
        let mut defaults = BTreeMap::new();
        let mut locals: BTreeMap<String, TextDocument> = BTreeMap::new();
        for stmt in &block.stmts[..block.stmts.len() - 1] {
            match stmt {
                Stmt::Local(local) => {
                    if let syn::Pat::Ident(pat) = &local.pat
                        && let Some(init) = &local.init
                        && is_new_document(&init.expr)
                    {
                        locals.insert(pat.ident.to_string(), TextDocument::new());
                    } else {
                        return Err(model_new_statement(stmt));
                    }
                }
                Stmt::Expr(expr, _) => {
                    let mut call = expr;
                    if let Expr::MethodCall(outer) = call
                        && (outer.method == "unwrap" || outer.method == "expect")
                    {
                        call = &outer.receiver;
                    }
                    let Expr::MethodCall(call) = call else {
                        return Err(model_new_statement(stmt));
                    };
                    let Expr::Path(receiver) = call.receiver.as_ref() else {
                        return Err(model_new_statement(stmt));
                    };
                    let name = path_to_string(&receiver.path);
                    if !locals.contains_key(&name) {
                        return Err(model_new_statement(stmt));
                    }
                    let argument = match call.args.first() {
                        Some(arg) if call.args.len() == 1 => self.eval_const_expr(arg).ok(),
                        _ => None,
                    };
                    let document = locals.get_mut(&name).expect("checked above");
                    let applied = match (call.method.to_string().as_str(), argument) {
                        ("set_text", Some(ConstValue::Str(text))) => document.set_text(&text),
                        ("set_capacity", Some(ConstValue::Scalar(value, _))) => {
                            let capacity = value
                                .as_i32()
                                .ok()
                                .and_then(|v| usize::try_from(v).ok())
                                .or_else(|| value.as_u32().ok().map(|v| v as usize))
                                .filter(|v| *v <= usize::from(u16::MAX));
                            match capacity {
                                Some(capacity) => document.set_capacity(capacity),
                                None => return Err(document_setup_error(expr)),
                            }
                        }
                        _ => return Err(document_setup_error(expr)),
                    };
                    if let Err(error) = applied {
                        return Err(CompileError::Unsupported {
                            detail: format!("document setup fails: {error:?}"),
                        }
                        .at(syn::spanned::Spanned::span(expr), ""));
                    }
                }
                _ => return Err(model_new_statement(stmt)),
            }
        }
        for FieldValue { member, expr, .. } in &literal.fields {
            let syn::Member::Named(ident) = member else {
                continue;
            };
            let field = ident_name(ident);
            if !documents.contains(&field) {
                continue;
            }
            let document = match expr {
                Expr::MethodCall(into) if into.method == "into" && into.args.is_empty() => {
                    match into.receiver.as_ref() {
                        receiver if is_new_document(receiver) => Some(TextDocument::new()),
                        Expr::Path(p) => locals.remove(&path_to_string(&p.path)),
                        _ => None,
                    }
                }
                _ => None,
            };
            let Some(document) = document else {
                return Err(CompileError::Unsupported {
                    detail: format!(
                        "document field `{field}` takes `TextDocument::new().into()` or a prepared local document"
                    ),
                }
                .at(syn::spanned::Spanned::span(expr), ""));
            };
            let text = document.read(|text| self.builder.add_str(text));
            let mut value = Val::const_str(text);
            value.data = document.capacity() as u32;
            defaults.insert(field, value);
        }
        Ok(defaults)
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
                    let ir = parse_style(mac.tokens.clone()).map_err(|e| {
                        CompileError::Parse {
                            file: "style!".into(),
                            message: e.to_string(),
                        }
                        .at(e.span(), "")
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
                let Some(direction) = FlexDirection::from_name(var) else {
                    return Err(CompileError::UndefinedSymbol { name: joined });
                };
                return Ok(ConstValue::Scalar(Val::u32(direction as u32), ExprTy::U32));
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
                    "Auto" => {
                        return Ok(ConstValue::Scalar(Val::dimension_auto(), ExprTy::Dimension));
                    }
                    "Content" => {
                        return Ok(ConstValue::Scalar(
                            Val::dimension_content(),
                            ExprTy::Dimension,
                        ));
                    }
                    "HALF" => {
                        return Ok(ConstValue::Scalar(
                            Val::dimension_percent(Fixed::from_int(50)),
                            ExprTy::Dimension,
                        ));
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
            if ty.ends_with("CompositeMode")
                && let Some(mode) = CompositeMode::from_name(var)
            {
                return Ok(ConstValue::Scalar(Val::u32(mode as u32), ExprTy::U32));
            }
            if ty.ends_with("PhysicalKey")
                && let Some(key) = PhysicalKey::from_name(var)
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
        if IconId::ALL.iter().any(|icon| icon.const_name() == short) {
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

        if (name.ends_with("FontSize::pixels") || name.ends_with("FontSize::Pixels"))
            && args.len() == 1
        {
            let px = as_i32(&args[0])?.clamp(1, i32::from(u16::MAX));
            return Ok(ConstValue::Scalar(Val::u32(px as u32), ExprTy::U32));
        }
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
            return arr
                .elems
                .iter()
                .map(|elem| self.try_eval_str(elem, env))
                .collect::<Option<Vec<_>>>()
                .map(|parts| parts.join(" "));
        }
        None
    }

    pub(super) fn extract_paragraph_style_spec(
        &self,
        expr: &Expr,
    ) -> Result<Option<String>, CompileError> {
        let mut chain: Vec<(ParagraphKey, Vec<&Expr>)> = Vec::new();
        let mut cur = unwrap_expr_wrappers(expr);
        loop {
            match cur {
                Expr::MethodCall(mc) => {
                    let method = mc.method.to_string();
                    let Some(key) = ParagraphKey::from_method(&method) else {
                        return Err(CompileError::Unsupported {
                            detail: format!(
                                "unsupported `ParagraphStyle::{method}` modifier in dynamic module"
                            ),
                        });
                    };
                    chain.push((key, mc.args.iter().collect()));
                    cur = unwrap_expr_wrappers(&mc.receiver);
                }
                Expr::Call(call) => {
                    let Expr::Path(p) = call.func.as_ref() else {
                        return Ok(None);
                    };
                    let name = path_to_string(&p.path);
                    let Some(base) = associated_name(&name, "ParagraphStyle")
                        .and_then(ParagraphBase::from_constructor)
                    else {
                        return Ok(None);
                    };
                    let mut spec = String::from(base.token());
                    for (key, args) in chain.into_iter().rev() {
                        let Some(arg) = args.first().copied() else {
                            return Err(CompileError::Unsupported {
                                detail: format!(
                                    "`ParagraphStyle::{}` requires 1 argument",
                                    key.method()
                                ),
                            });
                        };
                        let value = self.paragraph_value(key, arg)?;
                        spec.push_str(&format!(";{}={value}", key.token()));
                    }
                    return Ok(Some(spec));
                }
                _ => return Ok(None),
            }
        }
    }

    fn paragraph_value(&self, key: ParagraphKey, arg: &Expr) -> Result<String, CompileError> {
        let variant = path_tail(arg).unwrap_or_default();
        let (ty, token) = match key {
            ParagraphKey::Wrap => (
                "TextWrap",
                TextWrap::from_name(&variant).map(TextWrap::token),
            ),
            ParagraphKey::Align => (
                "TextAlign",
                TextAlign::from_name(&variant).map(TextAlign::token),
            ),
            ParagraphKey::VerticalAlign => (
                "TextVerticalAlign",
                TextVerticalAlign::from_name(&variant).map(TextVerticalAlign::token),
            ),
            ParagraphKey::Overflow => (
                "TextOverflow",
                TextOverflow::from_name(&variant).map(TextOverflow::token),
            ),
            ParagraphKey::Direction => (
                "TextDirection",
                TextDirection::from_name(&variant).map(TextDirection::token),
            ),
            ParagraphKey::MaxLines => {
                let Ok(ConstValue::Scalar(val, _)) = self.eval_const_expr(arg) else {
                    return Err(CompileError::Unsupported {
                        detail: "`with_max_lines` requires a constant integer".into(),
                    });
                };
                let lines = val.as_i32().unwrap_or(0).clamp(0, u16::MAX as i32);
                return Ok(lines.to_string());
            }
            ParagraphKey::LineHeight => {
                let Ok(ConstValue::Scalar(val, ty)) = self.eval_const_expr(arg) else {
                    return Err(CompileError::Unsupported {
                        detail: "`with_line_height` requires a constant number".into(),
                    });
                };
                let fixed = match ty {
                    ExprTy::Fixed => val.as_fixed().unwrap_or(Fixed::ZERO),
                    _ => Fixed::from_int(val.as_i32().unwrap_or(0)),
                };
                return Ok(fixed.to_bits().to_string());
            }
        };
        token
            .map(String::from)
            .ok_or_else(|| CompileError::Unsupported {
                detail: format!("unsupported `{ty}` variant in `{}`", key.method()),
            })
    }

    pub(super) fn extract_page_transition_spec(
        &self,
        expr: &Expr,
    ) -> Result<Option<String>, CompileError> {
        let mut dir_override = None;
        let mut cur = unwrap_expr_wrappers(expr);
        if let Expr::MethodCall(mc) = cur
            && mc.method == "with_direction"
            && let Some(arg0) = mc.args.first()
        {
            let Some(direction) =
                path_tail(arg0).and_then(|variant| PageDirection::from_name(&variant))
            else {
                return Err(CompileError::Unsupported {
                    detail: "unsupported `PageDirection` variant in `with_direction`".into(),
                });
            };
            dir_override = Some(direction.token());
            cur = unwrap_expr_wrappers(&mc.receiver);
        }
        match cur {
            Expr::Path(p)
                if associated_name(&path_to_string(&p.path), "PageTransition")
                    .and_then(PageTransitionKind::from_name)
                    == Some(PageTransitionKind::None) =>
            {
                Ok(Some(String::from(PageTransitionKind::None.token())))
            }
            Expr::Call(call) => {
                let Expr::Path(p) = call.func.as_ref() else {
                    return Ok(None);
                };
                let name = path_to_string(&p.path);
                let Some(kind) = associated_name(&name, "PageTransition")
                    .and_then(PageTransitionKind::from_token)
                else {
                    return Ok(None);
                };
                let prefix = kind.token();
                match kind {
                    PageTransitionKind::None => return Ok(None),
                    PageTransitionKind::Custom => {
                        if call.args.len() != 2 {
                            return Ok(None);
                        }
                        let enter = self.eval_presence_expr(&call.args[0])?;
                        let exit = self.eval_presence_expr(&call.args[1])?;
                        return Ok(Some(format!("{prefix}:{enter}:{exit}")));
                    }
                    PageTransitionKind::Slide | PageTransitionKind::Fade => {}
                }
                if call.args.len() != 1 {
                    return Err(invalid_transition());
                }
                let arg = &call.args[0];
                let mut spec = if let Ok(value) = self.eval_transition(arg) {
                    format!(
                        "{prefix}:{}",
                        value.transition_spec().ok_or_else(invalid_transition)?
                    )
                } else {
                    let (ms, ease) = self.extract_tween_ms_and_ease(arg)?;
                    format!("{prefix}:{ms}:{ease}")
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
                    v.as_i32()
                        .unwrap_or(PAGE_TRANSITION_MS.into())
                        .clamp(0, u16::MAX as i32) as u16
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
            let Some(ease) = path_tail(ease_expr).and_then(|name| ease_constant(&name)) else {
                return Err(CompileError::Unsupported {
                    detail: "unsupported easing constant in `TweenConfig::new`".into(),
                });
            };
            return Ok((ms, ease));
        }
        if let Ok(ConstValue::Scalar(v, _)) = self.eval_const_expr(e) {
            let ms = v.as_i32().unwrap_or(PAGE_TRANSITION_MS.into());
            return Ok((
                ms.clamp(0, u16::MAX as i32) as u16,
                ease_short_name(PAGE_TRANSITION_EASE),
            ));
        }
        Err(CompileError::Unsupported {
            detail: "unsupported transition argument; expected `TweenConfig::new(ms, &ease::...)`"
                .into(),
        })
    }
}

/// Spelling of an easing in a page transition string.
fn ease_short_name(id: EaseId) -> &'static str {
    let name = BUILTIN_EASES[id as usize].1;
    name.strip_prefix("ease_").unwrap_or(name)
}

/// Resolves a `mirui::anim::ease` constant name to its string spelling.
fn ease_constant(constant: &str) -> Option<&'static str> {
    BUILTIN_EASES
        .iter()
        .map(|&(id, _)| ease_short_name(id))
        .find(|short| short.to_ascii_uppercase() == constant)
}

/// Item name of a `Type::item` path ending in `ty`.
fn associated_name<'a>(path: &'a str, ty: &str) -> Option<&'a str> {
    let (owner, name) = path.rsplit_once("::")?;
    owner.ends_with(ty).then_some(name)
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
                let ease = ease_by_name(&name)
                    .or_else(|| ease_by_short_name(&name.to_ascii_lowercase()))?;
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

pub(super) fn invalid_transform() -> CompileError {
    CompileError::Unsupported {
        detail: "invalid transform expression".into(),
    }
}

/// The struct literal a model `new()` ends with. Module builds read field
/// values from it instead of running the function.
fn model_literal(block: &Block) -> Result<&syn::ExprStruct, CompileError> {
    if let Some(Stmt::Expr(Expr::Struct(literal), None)) = block.stmts.last()
        && literal.rest.is_none()
    {
        return Ok(literal);
    }
    let span = block.stmts.last().map_or_else(
        || block.brace_token.span.join(),
        syn::spanned::Spanned::span,
    );
    Err(CompileError::Unsupported {
        detail: "model `new()` in a dynamic module ends with a struct literal naming each field, without `..`"
            .into(),
    }
    .at(span, ""))
}

fn model_new_statement(stmt: &Stmt) -> CompileError {
    CompileError::Unsupported {
        detail: "model `new()` in a dynamic module does not run statements; only an owned `TextDocument` may be prepared before the struct literal"
            .into(),
    }
    .at(syn::spanned::Spanned::span(stmt), "")
}

fn is_new_document(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Call(call)
            if call.args.is_empty()
                && matches!(
                    call.func.as_ref(),
                    Expr::Path(p) if {
                        let name = path_to_string(&p.path);
                        name.ends_with("TextDocument::new")
                            || name.ends_with("TextDocument::default")
                    }
                )
    )
}

fn document_setup_error(expr: &Expr) -> CompileError {
    CompileError::Unsupported {
        detail: "an owned document is prepared with constant `set_capacity` and `set_text` calls"
            .into(),
    }
    .at(syn::spanned::Spanned::span(expr), "")
}
