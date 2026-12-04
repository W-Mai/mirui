//! `ui!(compose Name ..)` declarations and their `@@slot` / `@slot` forms.
//!
//! A declaration produces no function of its own: each instance expands into
//! a `View` holding the template, with every `@@name` replaced by the call
//! site's `@name` content or the declared default.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use miril::niche::{NicheDeclIr, NicheParam};
use miril::ui::{NicheNodeIr, UiNodeIr, UiWidgetKind, WidgetAttrIr, WidgetNodeIr};
use mirui_schema::widget::{WidgetId, widget_by_name};
use mirvm::format::{BlueprintOp, Inst};
use syn::{Expr, Ident};

use super::Lowerer;
use super::expr::FnCompiler;
use super::types::{
    ComposeEnv, ConstValue, ExprTy, NicheBinding, NicheSource, default_val_for_ty, path_to_string,
};
use crate::error::CompileError;

/// The slots of the declaration being expanded.
pub(super) struct TemplateSlots {
    fills: BTreeMap<String, SlotFill>,
    emitted: RefCell<BTreeSet<String>>,
}

struct SlotFill {
    name: Ident,
    body: Vec<UiNodeIr>,
    env: ComposeEnv,
}

/// A declaration together with the module that wrote it.
#[derive(Clone)]
pub(super) struct NicheMeta {
    module_path: String,
    decl: Rc<NicheDeclIr>,
}

fn unsupported(detail: impl Into<String>) -> CompileError {
    CompileError::Unsupported {
        detail: detail.into(),
    }
}

/// The parameter name of an expression that only forwards it.
pub(super) fn direct_name(expr: &Expr) -> Option<&Ident> {
    let expr = match expr {
        Expr::Block(block) => match block.block.stmts.as_slice() {
            [syn::Stmt::Expr(expr, None)] => expr,
            _ => return None,
        },
        other => other,
    };
    match expr {
        Expr::Path(path) => path.path.get_ident(),
        _ => None,
    }
}

/// `$name` and `${ name }` read a `prop!` parameter, as in `mirui-macros`.
fn read_direct_prop(expr: &mut Expr, props: &BTreeSet<String>) {
    if let Some(name) = direct_name(expr)
        && props.contains(&name.to_string())
    {
        let name = name.clone();
        *expr = syn::parse_quote!(#name.get());
    }
}

pub(super) fn read_reactive_props(nodes: &mut [UiNodeIr], props: &BTreeSet<String>) {
    for node in nodes {
        match node {
            UiNodeIr::Widget(widget) => {
                for attr in &mut widget.attrs {
                    match attr {
                        WidgetAttrIr::ReactiveProp { expr, .. }
                        | WidgetAttrIr::PrimaryText {
                            expr,
                            reactive: true,
                        }
                        | WidgetAttrIr::ComponentField {
                            expr,
                            reactive: true,
                            ..
                        } => read_direct_prop(expr, props),
                        _ => {}
                    }
                }
                for attr in [&mut widget.style_preset, &mut widget.classes]
                    .into_iter()
                    .flatten()
                {
                    if attr.reactive {
                        read_direct_prop(&mut attr.expr, props);
                    }
                }
                read_reactive_props(&mut widget.children, props);
            }
            UiNodeIr::Compose(call) => read_reactive_props(&mut call.children, props),
            UiNodeIr::If(branches) => {
                for branch in &mut branches.branches {
                    if branches.reactive
                        && let Some(condition) = &mut branch.condition
                    {
                        read_direct_prop(condition, props);
                    }
                    read_reactive_props(&mut branch.body, props);
                }
            }
            UiNodeIr::Match(matched) => {
                if matched.reactive {
                    read_direct_prop(&mut matched.scrutinee, props);
                }
                for arm in &mut matched.arms {
                    read_reactive_props(&mut arm.body, props);
                }
            }
            UiNodeIr::Walk(walk) => {
                let mut props = props.clone();
                props.remove(&walk.variable.to_string());
                read_reactive_props(&mut walk.body, &props);
            }
            UiNodeIr::Niche(slot) => read_reactive_props(&mut slot.body, props),
            UiNodeIr::CodeBlock(_) => {}
        }
    }
}

/// Whether these nodes hold a slot operation that belongs to the current parent.
fn has_direct_fill(nodes: &[UiNodeIr]) -> bool {
    nodes.iter().any(|node| match node {
        UiNodeIr::Niche(slot) => !slot.is_declaration,
        UiNodeIr::If(branches) => branches
            .branches
            .iter()
            .any(|branch| has_direct_fill(&branch.body)),
        UiNodeIr::Match(matched) => matched.arms.iter().any(|arm| has_direct_fill(&arm.body)),
        UiNodeIr::Walk(walk) => has_direct_fill(&walk.body),
        _ => false,
    })
}

fn first_declared_slot(nodes: &[UiNodeIr]) -> Option<&NicheNodeIr> {
    nodes.iter().find_map(|node| match node {
        UiNodeIr::Niche(slot) if slot.is_declaration => Some(slot),
        UiNodeIr::Niche(slot) => first_declared_slot(&slot.body),
        UiNodeIr::Widget(widget) => first_declared_slot(&widget.children),
        UiNodeIr::Compose(call) => first_declared_slot(&call.children),
        UiNodeIr::If(branches) => branches
            .branches
            .iter()
            .find_map(|branch| first_declared_slot(&branch.body)),
        UiNodeIr::Match(matched) => matched
            .arms
            .iter()
            .find_map(|arm| first_declared_slot(&arm.body)),
        UiNodeIr::Walk(walk) => first_declared_slot(&walk.body),
        UiNodeIr::CodeBlock(_) => None,
    })
}

struct InstanceChildren {
    fills: BTreeMap<String, SlotFill>,
    appended: Vec<(UiNodeIr, ComposeEnv)>,
}

impl Lowerer {
    pub(super) fn register_niche(
        &mut self,
        module_path: &str,
        decl: &NicheDeclIr,
    ) -> Result<(), CompileError> {
        let name = decl.name.to_string();
        let at = |error: CompileError| error.at(decl.name.span(), module_path);
        if widget_by_name(&name).is_some() || mirui_schema::widget::is_reserved_layout_name(&name) {
            return Err(at(unsupported(format!(
                "`{name}` is a built-in widget name"
            ))));
        }
        if !name.starts_with(|first: char| first.is_ascii_uppercase()) {
            return Err(at(unsupported(format!(
                "`ui!(compose {name})` needs a capitalized name to be used as a widget"
            ))));
        }
        for param in &decl.params {
            self.niche_param_ty(param).map_err(at)?;
        }
        let mut decl = decl.clone();
        let props = decl
            .params
            .iter()
            .filter(|param| param.prop)
            .map(|param| param.name.to_string())
            .collect();
        read_reactive_props(&mut decl.nodes, &props);
        self.check_slot_positions(&decl.nodes, module_path)?;
        let meta = NicheMeta {
            module_path: module_path.into(),
            decl: Rc::new(decl),
        };
        if self.niches.insert(name.clone(), meta).is_some() {
            return Err(at(unsupported(format!(
                "`ui!(compose {name})` is declared more than once"
            ))));
        }
        Ok(())
    }

    /// A slot is placed once, so it cannot sit below a node that is rebuilt or repeated.
    fn check_slot_positions(
        &self,
        nodes: &[UiNodeIr],
        module_path: &str,
    ) -> Result<(), CompileError> {
        for node in nodes {
            let conditional: Vec<&[UiNodeIr]> = match node {
                UiNodeIr::Widget(widget) => {
                    self.check_slot_positions(&widget.children, module_path)?;
                    continue;
                }
                UiNodeIr::Niche(slot) => {
                    self.check_slot_positions(&slot.body, module_path)?;
                    continue;
                }
                UiNodeIr::If(branches) => {
                    let constant = !branches.reactive
                        && branches.branches.iter().all(|branch| {
                            branch
                                .condition
                                .as_ref()
                                .is_none_or(|condition| self.eval_const_expr(condition).is_ok())
                        });
                    if constant {
                        for branch in &branches.branches {
                            self.check_slot_positions(&branch.body, module_path)?;
                        }
                        continue;
                    }
                    branches
                        .branches
                        .iter()
                        .map(|branch| branch.body.as_slice())
                        .collect()
                }
                UiNodeIr::Match(matched) => {
                    matched.arms.iter().map(|arm| arm.body.as_slice()).collect()
                }
                UiNodeIr::Walk(walk) => vec![&walk.body],
                UiNodeIr::Compose(_) | UiNodeIr::CodeBlock(_) => continue,
            };
            if let Some(slot) = conditional.into_iter().find_map(first_declared_slot) {
                return Err(unsupported(format!(
                    "slot `@@{}` cannot be declared under `if`, `match`, or `walk` in dynamic modules",
                    slot.name
                ))
                .at(slot.name.span(), module_path));
            }
        }
        Ok(())
    }

    fn niche_param_ty(&self, param: &NicheParam) -> Result<ExprTy, CompileError> {
        let ty = match &param.ty {
            syn::Type::Reference(reference) => reference.elem.as_ref(),
            other => other,
        };
        let name = match ty {
            syn::Type::Path(path) => path
                .path
                .segments
                .last()
                .map(|segment| segment.ident.to_string()),
            _ => None,
        };
        let is_reference = matches!(param.ty, syn::Type::Reference(_));
        match (name.as_deref(), is_reference) {
            (Some("str"), true) | (Some("String"), false) => Ok(ExprTy::Str),
            (Some("bool"), false) => Ok(ExprTy::Bool),
            (Some("i32"), false) => Ok(ExprTy::I32),
            (Some("u32"), false) => Ok(ExprTy::U32),
            (Some("Fixed"), false) => Ok(ExprTy::Fixed),
            (Some("Dimension"), false) => Ok(ExprTy::Dimension),
            _ => Err(unsupported(format!(
                "parameter `{}` requires i32, u32, bool, Fixed, Dimension, String, or &'static str",
                param.name
            ))),
        }
    }

    /// Whether `name` is a declaration, and so an instance when used as a widget.
    pub(super) fn is_niche(&self, name: &str) -> bool {
        self.niches.contains_key(name)
    }

    pub(super) fn lower_niche_instance(
        &mut self,
        node: &WidgetNodeIr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        let name = node.name.to_string();
        let at = |error: CompileError| error.at(node.name.span(), &env.module_path);
        let meta = self.niches[&name].clone();
        if !self.registered_niches.contains(&name) {
            return Err(at(unsupported(format!(
                "`{name}` is not registered; add `app.with_widget(ui!(compose {name}));` to an `#[install]` function"
            ))));
        }
        if env.niche_stack.contains(&name) {
            return Err(at(unsupported(format!("`{name}` expands into itself"))));
        }

        let mut view = node.clone();
        view.name = Ident::new("View", node.name.span());
        view.widget_id = Some(WidgetId::View);
        view.kind = UiWidgetKind::Layout;
        view.children = Vec::new();
        view.attrs = Vec::new();
        let params = &meta.decl.params;
        let is_param = |wanted: &str| params.iter().any(|param| param.name == wanted);
        let mut arguments: BTreeMap<String, (&Expr, bool)> = BTreeMap::new();
        for attr in &node.attrs {
            let argument = match attr {
                WidgetAttrIr::ComponentField {
                    name,
                    expr,
                    reactive,
                } if is_param(name) => Some((name.clone(), expr, *reactive)),
                WidgetAttrIr::PrimaryText { expr, reactive } if is_param("text") => {
                    Some(("text".into(), expr, *reactive))
                }
                WidgetAttrIr::ComponentField { name: field, .. }
                    if miril::anim::transform_fields(field).is_empty() =>
                {
                    return Err(unsupported(format!("`{name}` has no parameter `{field}`"))
                        .at(super::attrs::attr_span(attr), &env.module_path));
                }
                WidgetAttrIr::PrimaryText { .. }
                | WidgetAttrIr::Capacity(_)
                | WidgetAttrIr::PreeditCapacity(_) => {
                    return Err(unsupported(format!("`{name}` takes no text content"))
                        .at(super::attrs::attr_span(attr), &env.module_path));
                }
                _ => None,
            };
            let Some((parameter, expr, reactive)) = argument else {
                view.attrs.push(attr.clone());
                continue;
            };
            if arguments
                .insert(parameter.clone(), (expr, reactive))
                .is_some()
            {
                return Err(
                    unsupported(format!("duplicate component property `{parameter}`"))
                        .at(super::attrs::attr_span(attr), &env.module_path),
                );
            }
        }

        let mut template = ComposeEnv {
            module_path: meta.module_path.clone(),
            // Instance argument slots stay in place; their names are not visible.
            plain_params: env
                .plain_params
                .iter()
                .enumerate()
                .map(|(index, (_, ty))| (format!("#{index}"), *ty))
                .collect(),
            niche_stack: env.niche_stack.clone(),
            ..ComposeEnv::default()
        };
        template.niche_stack.push(name.clone());
        for param in params {
            let key = param.name.to_string();
            let ty = self.niche_param_ty(param).map_err(at)?;
            let source = match arguments.get(&key) {
                None => NicheSource::Const(match ty {
                    ExprTy::Str => ConstValue::Str(String::new()),
                    ty => ConstValue::Scalar(default_val_for_ty(ty), ty),
                }),
                Some(&(expr, reactive)) => self
                    .niche_argument(param, ty, expr, reactive, env)
                    .map_err(|error| {
                        error.at(syn::spanned::Spanned::span(expr), &env.module_path)
                    })?,
            };
            match source {
                NicheSource::Const(value) if !param.prop => {
                    template.const_overrides.insert(key, value);
                }
                source => {
                    template.niche_params.insert(
                        key,
                        NicheBinding {
                            prop: param.prop,
                            ty,
                            source,
                        },
                    );
                }
            }
        }

        let mut children = InstanceChildren {
            fills: BTreeMap::new(),
            appended: Vec::new(),
        };
        self.split_instance_children(&node.children, env, &mut children)?;
        let mut declared = BTreeSet::new();
        collect_slot_names(&meta.decl.nodes, &mut declared);
        if let Some(fill) = children
            .fills
            .values()
            .find(|fill| !declared.contains(&fill.name.to_string()))
        {
            return Err(
                unsupported(format!("`{name}` declares no slot `@@{}`", fill.name))
                    .at(fill.name.span(), &env.module_path),
            );
        }
        template.slots = Some(Rc::new(TemplateSlots {
            fills: children.fills,
            emitted: RefCell::default(),
        }));

        self.lower_widget_node_with(&view, env, ops, |lowerer, ops| {
            lowerer.lower_ui_nodes(&meta.decl.nodes, &template, ops)?;
            for (child, env) in &children.appended {
                lowerer.lower_ui_nodes(core::slice::from_ref(child), env, ops)?;
            }
            Ok(())
        })
    }

    fn niche_argument(
        &mut self,
        param: &NicheParam,
        ty: ExprTy,
        expr: &Expr,
        reactive: bool,
        env: &ComposeEnv,
    ) -> Result<NicheSource, CompileError> {
        let captured = |expr: Expr| NicheSource::Expr(Rc::new((expr, env.clone())));
        if let Some(name) = direct_name(expr)
            && env.prop_params.contains(&name.to_string())
        {
            if !param.prop {
                return Err(unsupported(format!(
                    "`{name}` is a `prop!` value and `{}` is a plain parameter",
                    param.name
                )));
            }
            return Ok(captured(syn::parse_quote!(#name.get())));
        }
        let forwarded = direct_name(expr).and_then(|name| {
            let name = name.to_string();
            env.niche_params.get(&name).map(|binding| (name, binding))
        });
        if reactive {
            if !param.prop {
                return Err(unsupported(format!(
                    "`$` needs a `prop!` parameter; `{}` is a plain value",
                    param.name
                )));
            }
            let mut expr = expr.clone();
            if let Some(name) = direct_name(&expr)
                && env
                    .niche_params
                    .get(&name.to_string())
                    .is_some_and(|b| b.prop)
            {
                let name = name.clone();
                expr = syn::parse_quote!(#name.get());
            }
            return Ok(captured(expr));
        }
        if let Some((name, binding)) = forwarded {
            if binding.prop && !param.prop {
                return Err(unsupported(format!(
                    "`{name}` is a `prop!` value and `{}` is a plain parameter",
                    param.name
                )));
            }
            if binding.ty != ty {
                return Err(CompileError::TypeMismatch {
                    detail: format!("`{name}` does not have the type of `{}`", param.name),
                });
            }
            return Ok(binding.source.clone());
        }
        let constant = match self.eval_const_with_env(expr, env) {
            Ok(value) => Some(value),
            Err(_) => self.try_eval_str(expr, env).map(ConstValue::Str),
        };
        if let Some(constant) = constant {
            return self
                .coerce_niche_const(constant, ty)
                .map(NicheSource::Const)
                .ok_or_else(|| CompileError::TypeMismatch {
                    detail: format!("value does not have the type of `{}`", param.name),
                });
        }
        // Composition parameters are fixed for the lifetime of the instance.
        if direct_name(expr)
            .is_some_and(|name| env.plain_params.iter().any(|(param, _)| name == param))
        {
            return Ok(captured(expr.clone()));
        }
        Err(unsupported(format!(
            "parameter `{}` requires a constant, a composition parameter, or `${{ .. }}` on a `prop!` parameter",
            param.name
        )))
    }

    fn coerce_niche_const(&mut self, value: ConstValue, ty: ExprTy) -> Option<ConstValue> {
        use mirvm::val::Val;

        match value {
            ConstValue::Str(text) => (ty == ExprTy::Str).then_some(ConstValue::Str(text)),
            ConstValue::Scalar(value, actual) => {
                let value = match (actual, ty) {
                    (actual, wanted) if actual == wanted => value,
                    (ExprTy::I32, ExprTy::U32) => {
                        Val::u32(u32::try_from(value.as_i32().ok()?).ok()?)
                    }
                    (ExprTy::I32, ExprTy::Fixed) => {
                        Val::fixed(mirui::types::Fixed::from_int(value.as_i32().ok()?))
                    }
                    (ExprTy::I32, ExprTy::Dimension) => {
                        Val::dimension_px_fixed(mirui::types::Fixed::from_int(value.as_i32().ok()?))
                    }
                    (ExprTy::Fixed, ExprTy::Dimension) => {
                        Val::dimension_px_fixed(value.as_fixed().ok()?)
                    }
                    _ => return None,
                };
                Some(ConstValue::Scalar(value, ty))
            }
            _ => None,
        }
    }

    /// Separate `@name` content from the children appended to the instance.
    /// `if` and `walk` around a fill are resolved here, so they must be constant.
    fn split_instance_children(
        &mut self,
        nodes: &[UiNodeIr],
        env: &ComposeEnv,
        out: &mut InstanceChildren,
    ) -> Result<(), CompileError> {
        for node in nodes {
            if !has_direct_fill(core::slice::from_ref(node)) {
                out.appended.push((node.clone(), env.clone()));
                continue;
            }
            match node {
                UiNodeIr::Niche(slot) => {
                    // A later fill replaces an earlier one.
                    out.fills.insert(
                        slot.name.to_string(),
                        SlotFill {
                            name: slot.name.clone(),
                            body: slot.body.clone(),
                            env: env.clone(),
                        },
                    );
                }
                UiNodeIr::If(branches) if !branches.reactive => {
                    for branch in &branches.branches {
                        let taken = match &branch.condition {
                            None => true,
                            Some(condition) => match self.eval_const_with_env(condition, env) {
                                Ok(ConstValue::Scalar(value, ExprTy::Bool)) => {
                                    value.as_bool().unwrap_or(false)
                                }
                                _ => return Err(runtime_fill(&branch.body, &env.module_path)),
                            },
                        };
                        if taken {
                            self.split_instance_children(&branch.body, env, out)?;
                            break;
                        }
                    }
                }
                UiNodeIr::Walk(walk) if !walk.reactive => {
                    let items = self
                        .eval_walk_iterable(&walk.iterable)
                        .map_err(|_| runtime_fill(&walk.body, &env.module_path))?;
                    for item in items {
                        let mut env = env.clone();
                        env.const_overrides.insert(walk.variable.to_string(), item);
                        self.split_instance_children(&walk.body, &env, out)?;
                    }
                }
                _ => {
                    return Err(runtime_fill(core::slice::from_ref(node), &env.module_path));
                }
            }
        }
        Ok(())
    }

    /// Lower `@@name` inside a declaration, or reject a slot operation elsewhere.
    pub(super) fn lower_slot(
        &mut self,
        slot: &NicheNodeIr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        let name = &slot.name;
        let at = |error: CompileError| error.at(name.span(), &env.module_path);
        if !slot.is_declaration {
            return Err(at(unsupported(format!(
                "`@{name}` must be a direct child of a `ui!(compose ...)` instance"
            ))));
        }
        let Some(slots) = env.slots.clone() else {
            return Err(at(unsupported(format!(
                "ui!: `@@{name}` is a slot declaration; use it inside `ui!(compose ...)` declarations — call sites fill slots with the single-`@` form `@{name}` {{ ... }}"
            ))));
        };
        if !slots.emitted.borrow_mut().insert(name.to_string()) {
            return Err(at(unsupported(format!(
                "slot `@@{name}` is declared more than once"
            ))));
        }
        ops.push(BlueprintOp::SpawnWidget {
            widget_id: WidgetId::View as u16,
        });
        match slots.fills.get(&name.to_string()) {
            Some(fill) => self.lower_ui_nodes(&fill.body, &fill.env, ops)?,
            None => self.lower_ui_nodes(&slot.body, env, ops)?,
        }
        ops.push(BlueprintOp::PopWidget);
        Ok(())
    }
}

fn runtime_fill(nodes: &[UiNodeIr], module_path: &str) -> CompileError {
    fn first(nodes: &[UiNodeIr]) -> Option<&Ident> {
        nodes.iter().find_map(|node| match node {
            UiNodeIr::Niche(slot) if !slot.is_declaration => Some(&slot.name),
            UiNodeIr::If(branches) => branches
                .branches
                .iter()
                .find_map(|branch| first(&branch.body)),
            UiNodeIr::Match(matched) => matched.arms.iter().find_map(|arm| first(&arm.body)),
            UiNodeIr::Walk(walk) => first(&walk.body),
            _ => None,
        })
    }
    let error = unsupported(
        "slot fills cannot depend on `match`, a runtime `if`, or a runtime `walk` in dynamic modules",
    );
    match first(nodes) {
        Some(name) => error.at(name.span(), module_path),
        None => error,
    }
}

fn collect_slot_names(nodes: &[UiNodeIr], out: &mut BTreeSet<String>) {
    for node in nodes {
        match node {
            UiNodeIr::Niche(slot) => {
                if slot.is_declaration {
                    out.insert(slot.name.to_string());
                }
                collect_slot_names(&slot.body, out);
            }
            UiNodeIr::Widget(widget) => collect_slot_names(&widget.children, out),
            UiNodeIr::Compose(call) => collect_slot_names(&call.children, out),
            UiNodeIr::If(branches) => {
                for branch in &branches.branches {
                    collect_slot_names(&branch.body, out);
                }
            }
            UiNodeIr::Match(matched) => {
                for arm in &matched.arms {
                    collect_slot_names(&arm.body, out);
                }
            }
            UiNodeIr::Walk(walk) => collect_slot_names(&walk.body, out),
            UiNodeIr::CodeBlock(_) => {}
        }
    }
}

impl FnCompiler<'_> {
    /// Emit a declaration parameter; a captured argument compiles in its caller's scope.
    pub(super) fn compile_niche_source(
        &mut self,
        binding: &NicheBinding,
    ) -> Result<ExprTy, CompileError> {
        let (expr, env) = match &binding.source {
            NicheSource::Const(value) => return self.emit_const_value(value),
            NicheSource::Expr(captured) => (&captured.0, &captured.1),
        };
        let caller = self.compose_env.replace(env.clone());
        let locals = core::mem::take(&mut self.locals);
        let event_param = self.event_param.take();
        let named_event = self.named_event.take();
        let module_path = core::mem::replace(&mut self.module_path, env.module_path.clone());
        let result = self.compile_expr(expr);
        self.compose_env = caller;
        self.locals = locals;
        self.event_param = event_param;
        self.named_event = named_event;
        self.module_path = module_path;
        let ty = result?;
        let ty = match (ty, binding.ty) {
            (ExprTy::Fixed, ExprTy::Dimension) => {
                self.emit(Inst::op(mirvm::format::Op::MakeDimensionPx));
                ExprTy::Dimension
            }
            (ExprTy::I32, ExprTy::Dimension) => {
                self.emit(Inst::op(mirvm::format::Op::FixedFromInt));
                self.emit(Inst::op(mirvm::format::Op::MakeDimensionPx));
                ExprTy::Dimension
            }
            (ExprTy::I32, ExprTy::Fixed) => self.coerce_top_to(ty, binding.ty),
            (ty, wanted) if ty == wanted || ty == ExprTy::Unknown => wanted,
            _ => {
                return Err(CompileError::TypeMismatch {
                    detail: format!(
                        "`{}` does not have the parameter type",
                        quote::quote!(#expr)
                    ),
                });
            }
        };
        Ok(ty)
    }

    /// The `prop!` parameter named by a receiver expression.
    pub(super) fn niche_prop(&self, receiver: &Expr) -> Option<NicheBinding> {
        let Expr::Path(path) = receiver else {
            return None;
        };
        let name = path_to_string(&path.path);
        let env = self.compose_env.as_ref()?;
        if self.locals.contains_key(&name) || env.const_overrides.contains_key(&name) {
            return None;
        }
        env.niche_params
            .get(&name)
            .filter(|binding| binding.prop)
            .cloned()
    }
}
