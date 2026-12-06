//! UI blueprint, compose, timer, widget, style, and event handler lowering.

use miril::compose::{ComposeFnIr, ComposeParamKind};
use miril::layout::LayoutValue;
use miril::resolve::{Authored, Binding, Class, Inferred, Kind, WidgetDefault, WidgetPlan};
use miril::style::{StyleEntryIr, StyleIr, TransformStyleEntry};
use miril::ui::{ComposeArgIr, EventHandlerIr, UiNodeIr, UiTreeIr, WidgetNodeIr, parse_ui};
use mirui::types::Fixed;
use mirui_schema::event::{EventId, event_by_id};
use mirui_schema::extension::ExtensionWidgetDesc;
use mirui_schema::layout::{AlignItems, FlexWrap, JustifyContent, Position};
use mirui_schema::prop::{PropId, PropValueKind, prop_by_id, style_prop};
use mirui_schema::style::StyleFieldId;
use mirui_schema::text::ParagraphBase;
use mirui_schema::widget::{RESERVED_LAYOUT_NAMES, WidgetDescriptor, WidgetId, widget_by_id};
use mirvm::format::{BlueprintOp, EventCaptures, FunctionFlags, Inst, Op};
use mirvm::val::Val;
use std::collections::BTreeSet;
use std::rc::Rc;
use syn::spanned::Spanned;
use syn::{Block, Expr, ExprClosure, Pat, Stmt};

use super::Lowerer;
use super::attrs;
use super::enchant::float_field_error;
use super::expr::FnCompiler;
use super::niche::{direct_name, read_reactive_props};
use super::types::{
    ComposeEnv, ConstValue, ExprTy, ModelBinding, NicheBinding, NicheSource, coerce_const_for_prop,
    coerce_const_for_value_kind, encode_layout_dep, expected_ty_for_prop,
    expected_ty_for_value_kind, extract_font_token_name, extract_localized_key,
    extract_str_or_ident, path_tail, path_to_string, type_short_name, unwrap_expr_wrappers,
};
use crate::error::CompileError;

/// The widget whose attributes are being lowered.
struct AttrTarget<'a> {
    node: &'a WidgetNodeIr,
    plan: &'a WidgetPlan<'a>,
    builtin: Option<WidgetId>,
    extension: Option<&'static ExtensionWidgetDesc>,
    text_capacity: u16,
}

impl AttrTarget<'_> {
    /// Storage a bound text writes into.
    fn reactive_capacity(&self) -> u16 {
        if self.text_capacity > 0 {
            self.text_capacity
        } else {
            64
        }
    }
}

impl Lowerer {
    pub(super) fn compile_compose_fn(
        &mut self,
        export_name: &str,
        compose: &ComposeFnIr,
    ) -> Result<u16, CompileError> {
        // Bind parameter names -> model/host/plain env
        let mut env = ComposeEnv {
            module_path: export_name
                .rsplit_once("::")
                .map_or("", |(path, _)| path)
                .into(),
            ..ComposeEnv::default()
        };
        for param in &compose.params {
            let pname = param.name.to_string();
            match &param.kind {
                ComposeParamKind::ModelRead(ty) => {
                    let mname = type_short_name(ty);
                    if self.models.contains_key(&mname) {
                        env.model_params.insert(pname, ModelBinding::Local(mname));
                    } else {
                        let imp_idx = self.ensure_host_model_import(&mname);
                        env.model_params
                            .insert(pname, ModelBinding::Host(mname, imp_idx));
                    }
                }
                ComposeParamKind::Plain(syn::Type::Macro(role)) => {
                    return Err(CompileError::Unsupported {
                        detail: format!(
                            "unknown binding role `{}!` in `#[compose]`; expected `model!`, `prop!`",
                            path_to_string(&role.mac.path)
                        ),
                    }
                    .at(param.name.span(), &env.module_path));
                }
                ComposeParamKind::Plain(ty) => {
                    env.plain_params.push((pname, self.resolve_syn_ty(ty)));
                }
                ComposeParamKind::Prop(ty) => {
                    env.prop_params.insert(pname.clone());
                    env.plain_params.push((pname, self.resolve_syn_ty(ty)));
                }
                ComposeParamKind::ModelOptional(_) => {
                    return Err(CompileError::Unsupported {
                        detail: format!(
                            "`model!(optional T)` is not supported in dynamic modules (parameter `{pname}`)"
                        ),
                    }
                    .at(param.name.span(), &env.module_path));
                }
                _ => {
                    return Err(CompileError::Unsupported {
                        detail: format!(
                            "parameter `{pname}` uses a binding role that is not available in `#[compose]`; expected `model!`, `prop!`"
                        ),
                    }
                    .at(param.name.span(), &env.module_path));
                }
            }
        }

        // Collect optional prologue `let name = expr;` bindings (e.g. `let count = Signal::new(0);`)
        // written before `ui! { ... }` inside the compose body.
        let arity = (1 + env.plain_params.len()) as u8;
        let mut prologue_stmts: Vec<(String, Expr)> = Vec::new();
        for stmt in &compose.body.stmts {
            match stmt {
                Stmt::Local(local) => {
                    let Some(init) = &local.init else {
                        return Err(CompileError::Unsupported {
                            detail: "`let` binding in `#[compose]` requires an initializer".into(),
                        });
                    };
                    let ident_name = match &local.pat {
                        Pat::Ident(pi) => pi.ident.to_string(),
                        Pat::Type(pt) => match pt.pat.as_ref() {
                            Pat::Ident(pi) => pi.ident.to_string(),
                            _ => {
                                return Err(CompileError::Unsupported {
                                    detail: "unsupported `let` pattern in `#[compose]` prologue"
                                        .into(),
                                });
                            }
                        },
                        _ => {
                            return Err(CompileError::Unsupported {
                                detail: "unsupported `let` pattern in `#[compose]` prologue".into(),
                            });
                        }
                    };
                    prologue_stmts.push((ident_name, (*init.expr).clone()));
                }
                Stmt::Macro(m) if m.mac.path.is_ident("ui") => break,
                Stmt::Expr(Expr::Macro(m), _) if m.mac.path.is_ident("ui") => break,
                other => return Err(dropped_statement("`#[compose]` body", other)),
            }
        }
        if let Some(position) = compose.body.stmts.iter().position(is_ui_stmt)
            && let Some(after) = compose.body.stmts.get(position + 1)
        {
            return Err(dropped_statement("`#[compose]` body", after));
        }

        // Compile compose prologue in entry function:
        // local 0 = parent Entity, locals 1..arity = plain params, locals arity.. = prologue locals.
        let mut fc = FnCompiler::new(self, None, false, ExprTy::Entity);
        fc.compose_env = Some(env.clone());
        fc.composing = true;
        fc.alloc_local("__parent".into(), ExprTy::Entity)?;
        for (pname, pty) in &env.plain_params {
            fc.alloc_local(pname.clone(), *pty)?;
        }
        let mut new_plain_params = env.plain_params.clone();
        let mut projection_ops = Vec::new();
        for (lname, init_expr) in &prologue_stmts {
            if new_plain_params.len() >= 8 {
                return Err(CompileError::Unsupported {
                    detail: "`#[compose]` supports at most 8 combined plain parameters and prologue bindings".into(),
                });
            }
            // MountBlueprint reads its forwarded arguments from contiguous locals.
            let slot = fc.reserve_local()?;
            let init_ty = if let Expr::Macro(expr) = init_expr
                && expr
                    .mac
                    .path
                    .segments
                    .last()
                    .is_some_and(|s| s.ident == "animated")
            {
                let miril::expr_macro::Animated { transition, value } =
                    miril::expr_macro::parse_animated(&expr.mac).map_err(|error| {
                        CompileError::Unsupported {
                            detail: error.to_string(),
                        }
                        .at(error.span(), &env.module_path)
                    })?;
                env.plain_params = new_plain_params.clone();
                let transition_fn = fc.lowerer.compile_expr_fn(
                    "projection_transition",
                    &transition,
                    &env,
                    ExprTy::Transition,
                    None,
                )?;
                let (value_fn, ty) = fc.lowerer.compile_typed_expr_fn(
                    "projection_value",
                    &value,
                    &env,
                    ExprTy::Unknown,
                    None,
                )?;
                if !matches!(
                    ty,
                    ExprTy::I32
                        | ExprTy::U32
                        | ExprTy::Fixed
                        | ExprTy::Color
                        | ExprTy::Dimension
                        | ExprTy::Unknown
                ) {
                    return Err(CompileError::Unsupported {
                        detail: "animated! requires an i32, u8, Fixed, Color, or Dimension".into(),
                    });
                }
                let arg_idx = new_plain_params.len() as u8;
                projection_ops.push(BlueprintOp::BindAnimatedSignal {
                    arg_idx,
                    transition_fn,
                    value_fn,
                    kind: 0,
                });
                env.animated_params.insert(lname.clone(), (arg_idx, ty));
                fc.emit(Inst::op(Op::PushUnit)); // replaced by the projection owner during mount
                ExprTy::Unknown
            } else {
                fc.compile_expr(init_expr)?
            };
            fc.emit(Inst::new(Op::StoreLocal, slot, 0));
            env.prop_params.remove(lname);
            fc.compose_env = Some(env.clone());
            fc.locals.insert(lname.clone(), (slot, init_ty));
            fc.next_local = slot + 1;
            new_plain_params.push((lname.clone(), init_ty));
        }
        let fwd_count = new_plain_params.len() as u8;
        let prologue_locals = fc.local_count();
        let mut code = fc.finish();
        env.plain_params = new_plain_params;

        // Find `ui! { ... }` inside compose body
        let mut ui_tree =
            find_ui_macro_in_block(&compose.body)?.ok_or_else(|| CompileError::Unsupported {
                detail: format!(
                    "`#[compose] fn {export_name}` must contain a `ui! {{ ... }}` block"
                ),
            })?;
        read_reactive_props(&mut ui_tree.nodes, &env.prop_params);

        let mut ops = Vec::new();
        self.lower_ui_nodes(&ui_tree.nodes, &env, &mut ops)?;
        if !projection_ops.is_empty() {
            if !matches!(ops.first(), Some(BlueprintOp::SpawnWidget { .. })) {
                return Err(CompileError::Unsupported {
                    detail: "animated! requires a widget at the composition root".into(),
                });
            }
            ops.splice(1..1, projection_ops);
        }
        ops.push(BlueprintOp::End);
        let bp_idx = self.add_blueprint_checked(ops);

        code.push(Inst::new(Op::LoadLocal, 0, 0));
        code.push(Inst::new(Op::MountBlueprint, fwd_count, bp_idx));
        code.push(Inst::op(Op::ReturnVal));
        Ok(self.add_function_checked(
            export_name,
            FunctionFlags::COMPOSE,
            arity,
            prologue_locals.max(arity),
            16,
            code,
        ))
    }

    pub(super) fn lower_ui_nodes(
        &mut self,
        nodes: &[UiNodeIr],
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        for node in nodes {
            match node {
                UiNodeIr::Widget(w) => self.lower_widget_node(w, env, ops)?,
                UiNodeIr::Compose(call) => {
                    let fname = call.function.to_string();
                    if !call.children.is_empty() {
                        return Err(CompileError::Unsupported {
                            detail: format!(
                                "compose call `{fname}` takes no children; pass arguments or place them inside `{fname}`"
                            ),
                        }
                        .at(call.function.span(), &env.module_path));
                    }
                    if let Some(target_compose) = self.composes_by_name.get(&fname).cloned() {
                        self.lower_local_compose(&fname, &target_compose, &call.args, env, ops)
                            .map_err(|error| error.at(call.function.span(), &env.module_path))?;
                    } else {
                        if call.args.len() > 4 {
                            return Err(CompileError::Unsupported {
                                detail: format!(
                                    "cross-module compose `{fname}` supports at most 4 arguments"
                                ),
                            });
                        }
                        let imp_idx = if let Some((ns, export_name)) =
                            self.use_compose_aliases.get(&fname).cloned()
                        {
                            self.ensure_module_compose_import(&ns, &export_name)
                        } else {
                            self.ensure_host_compose_import(&fname)
                        };
                        let mut arg_fns = [0u16; 4];
                        for (i, arg) in call.args.iter().enumerate() {
                            if arg.reactive {
                                return Err(CompileError::Unsupported {
                                    detail: format!(
                                        "dynamic modules do not support `$` arguments to the imported composition `{fname}`"
                                    ),
                                }
                                .at(arg.expr.span(), &env.module_path));
                            }
                            // A static `prop!` value forwards as its current value.
                            let mut arg_expr = arg.expr.clone();
                            if let Some(name) = direct_name(&arg_expr)
                                && env.prop_params.contains(&name.to_string())
                            {
                                let name = name.clone();
                                arg_expr = syn::parse_quote!(#name.get());
                            }
                            arg_fns[i] = self.compile_expr_fn(
                                &format!("{fname}_arg_{i}"),
                                &arg_expr,
                                env,
                                ExprTy::Unknown,
                                None,
                            )?;
                        }
                        ops.push(BlueprintOp::MountHostCompose {
                            import_idx: imp_idx,
                            arg_count: call.args.len() as u8,
                            arg_fns,
                        });
                    }
                }
                UiNodeIr::Walk(walk) => {
                    let var_name = walk.variable.to_string();
                    if !walk.reactive
                        && let Ok(items) = self.eval_walk_iterable(&walk.iterable)
                    {
                        for item in items {
                            let mut sub_env = env.clone();
                            sub_env.prop_params.remove(&var_name);
                            sub_env.const_overrides.insert(var_name.clone(), item);
                            self.lower_ui_nodes(&walk.body, &sub_env, ops)?;
                        }
                    } else {
                        self.lower_reactive_walk(walk, !walk.reactive, env, ops)?;
                    }
                }
                UiNodeIr::If(if_node) => {
                    self.lower_if_node(if_node, env, ops)?;
                }
                UiNodeIr::Match(m) => {
                    self.lower_match_node(m, env, ops)?;
                }
                UiNodeIr::Niche(slot) => self.lower_slot(slot, env, ops)?,
                UiNodeIr::CodeBlock(_) => {
                    return Err(CompileError::Unsupported {
                        detail: "raw code blocks inside `ui!` are not supported in dynamic modules"
                            .into(),
                    });
                }
            }
        }
        Ok(())
    }

    /// Lower `walk` over `0..count`; `once` reads the count once instead of
    /// following it.
    pub(super) fn lower_reactive_walk(
        &mut self,
        walk: &miril::ui::WalkNodeIr,
        once: bool,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        if let Some(key) = &walk.key
            && direct_name(key).is_none_or(|name| *name != walk.variable)
        {
            return Err(CompileError::Unsupported {
                detail: "dynamic reactive `walk` rows are identified by index; `by` accepts only the loop variable".into(),
            }
            .at(key.span(), &env.module_path));
        }
        if let Some(nested) = first_direct_reactive_walk(&walk.body) {
            return Err(CompileError::Unsupported {
                detail: "reactive iteration directly inside a walk body needs a widget parent"
                    .into(),
            }
            .at(nested.variable.span(), &env.module_path));
        }
        let Expr::Range(range) = unwrap_expr_wrappers(&walk.iterable) else {
            return Err(CompileError::Unsupported {
                detail: "reactive `walk` requires an integer range `0..count` or `0..=last`".into(),
            });
        };
        if let Some(start) = &range.start {
            let start_val = self
                .eval_const_expr(start)
                .ok()
                .and_then(|c| match c {
                    ConstValue::Scalar(v, _) => v.as_i32().ok(),
                    _ => None,
                })
                .unwrap_or(-1);
            if start_val != 0 {
                return Err(CompileError::Unsupported {
                    detail: "reactive `walk` range must start at `0`".into(),
                });
            }
        }
        let end_expr = range
            .end
            .as_ref()
            .ok_or_else(|| CompileError::Unsupported {
                detail: "reactive `walk` range requires an upper bound".into(),
            })?;
        let count_expr: Expr = match range.limits {
            syn::RangeLimits::HalfOpen(_) => *end_expr.clone(),
            syn::RangeLimits::Closed(_) => syn::parse_quote!((#end_expr) + 1),
        };
        let count_fn_idx = self.reading_once(once, |this| {
            this.compile_expr_fn("walk_count", &count_expr, env, ExprTy::I32, None)
        })?;
        let var_arg_idx = env.plain_params.len();
        if var_arg_idx >= 8 {
            return Err(CompileError::Unsupported {
                detail: "reactive `walk` exceeds 8 compose argument slots".into(),
            });
        }
        let mut item_env = env.clone();
        item_env.prop_params.remove(&walk.variable.to_string());
        item_env
            .plain_params
            .push((walk.variable.to_string(), ExprTy::I32));
        let mut item_ops = Vec::new();
        self.lower_ui_nodes(&walk.body, &item_env, &mut item_ops)?;
        item_ops.push(BlueprintOp::End);
        let item_bp_idx = self.add_blueprint_checked(item_ops);
        ops.push(BlueprintOp::BindReactiveWalk {
            count_fn_idx,
            item_bp_idx,
            var_arg_idx: var_arg_idx as u8,
        });
        Ok(())
    }

    pub(super) fn lower_if_node(
        &mut self,
        if_node: &miril::ui::IfNodeIr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        // Static constant folding when the branch is not marked reactive and every
        // tested condition up to the matching branch is a compile-time constant.
        if !if_node.reactive {
            let mut all_const = true;
            let mut chosen: Option<&[UiNodeIr]> = None;
            for branch in &if_node.branches {
                match &branch.condition {
                    None => {
                        chosen = Some(&branch.body);
                        break;
                    }
                    Some(cond) => {
                        if let Ok(ConstValue::Scalar(v, ExprTy::Bool)) =
                            self.eval_const_with_env(cond, env)
                        {
                            if v.as_bool().unwrap_or(false) {
                                chosen = Some(&branch.body);
                                break;
                            }
                        } else {
                            all_const = false;
                            break;
                        }
                    }
                }
            }
            if all_const {
                if let Some(body) = chosen {
                    self.lower_ui_nodes(body, env, ops)?;
                }
                return Ok(());
            }
        }

        if if_node.reactive
            && let Some(walk) = if_node
                .branches
                .iter()
                .find_map(|branch| first_direct_reactive_walk(&branch.body))
        {
            return Err(CompileError::Unsupported {
                detail: "reactive control flow directly inside a cached `if` branch needs a widget parent".into(),
            }
            .at(walk.variable.span(), &env.module_path));
        }

        // A condition without `$` is tested once: only the chosen branch mounts.
        if !if_node.reactive
            && can_mount_once(env, ops, if_node.branches.iter().map(|b| &b.body[..]))
        {
            for (idx, branch) in if_node.branches.iter().enumerate() {
                if branch.body.is_empty() {
                    continue;
                }
                let count_fn = self.reading_once(true, |this| {
                    this.compile_if_branch_visible_fn(&if_node.branches, idx, env, true)
                })?;
                self.lower_branch_once(&branch.body, count_fn, env, ops)?;
            }
            return Ok(());
        }

        // Lower each reactive branch with its own retained visibility binding.
        for (idx, branch) in if_node.branches.iter().enumerate() {
            if branch.body.is_empty() {
                continue;
            }
            let vis_fn = self.reading_once(!if_node.reactive, |this| {
                this.compile_if_branch_visible_fn(&if_node.branches, idx, env, false)
            })?;
            self.lower_conditional_branch(&branch.body, vis_fn, env, ops)?;
        }
        Ok(())
    }

    pub(super) fn lower_match_node(
        &mut self,
        m: &miril::ui::MatchNodeIr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        if m.reactive
            && let Some(walk) = m
                .arms
                .iter()
                .find_map(|arm| first_direct_reactive_walk(&arm.body))
        {
            return Err(CompileError::Unsupported {
                detail: "reactive control flow directly inside a reactive `match` arm needs a widget parent".into(),
            }
            .at(walk.variable.span(), &env.module_path));
        }
        // A scrutinee without `$` is matched once: only the chosen arm mounts.
        if !m.reactive && can_mount_once(env, ops, m.arms.iter().map(|arm| &arm.body[..])) {
            for (idx, arm) in m.arms.iter().enumerate() {
                if arm.body.is_empty() {
                    continue;
                }
                let count_fn = self.reading_once(true, |this| {
                    this.compile_match_arm_visible_fn(m, idx, env, true)
                })?;
                self.lower_branch_once(&arm.body, count_fn, env, ops)?;
            }
            return Ok(());
        }
        for (idx, arm) in m.arms.iter().enumerate() {
            if arm.body.is_empty() {
                continue;
            }
            let vis_fn = self.reading_once(!m.reactive, |this| {
                this.compile_match_arm_visible_fn(m, idx, env, false)
            })?;
            self.lower_conditional_branch(&arm.body, vis_fn, env, ops)?;
        }
        Ok(())
    }

    /// Mount `body` once when `count_fn` returns 1, as a walk over `0..1`
    /// whose count is read once.
    fn lower_branch_once(
        &mut self,
        body: &[UiNodeIr],
        count_fn_idx: u16,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        let var_arg_idx = env.plain_params.len();
        let mut item_env = env.clone();
        item_env.plain_params.push(("#branch".into(), ExprTy::I32));
        let mut item_ops = Vec::new();
        self.lower_ui_nodes(body, &item_env, &mut item_ops)?;
        item_ops.push(BlueprintOp::End);
        let item_bp_idx = self.add_blueprint_checked(item_ops);
        ops.push(BlueprintOp::BindReactiveWalk {
            count_fn_idx,
            item_bp_idx,
            var_arg_idx: var_arg_idx as u8,
        });
        Ok(())
    }

    pub(super) fn lower_conditional_branch(
        &mut self,
        body: &[UiNodeIr],
        vis_fn_idx: u16,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        let start = ops.len();
        self.lower_ui_nodes(body, env, ops)?;
        let lowered = &ops[start..];
        let mut depth = 0;
        let mut single_root = matches!(lowered.first(), Some(BlueprintOp::SpawnWidget { .. }));
        for (index, op) in lowered.iter().enumerate() {
            match op {
                BlueprintOp::SpawnWidget { .. } => depth += 1,
                BlueprintOp::PopWidget => depth -= 1,
                _ => {}
            }
            if depth == 0 && index + 1 != lowered.len() {
                single_root = false;
            }
        }
        if single_root {
            ops.insert(
                start + 1,
                BlueprintOp::BindBranchVisibility { fn_idx: vis_fn_idx },
            );
        } else {
            ops.splice(
                start..start,
                [
                    BlueprintOp::SpawnWidget {
                        widget_id: WidgetId::Column as u16,
                    },
                    BlueprintOp::BindBranchVisibility { fn_idx: vis_fn_idx },
                ],
            );
            ops.push(BlueprintOp::PopWidget);
        }
        Ok(())
    }

    pub(super) fn compile_if_branch_visible_fn(
        &mut self,
        branches: &[miril::ui::BranchIr],
        target_idx: usize,
        env: &ComposeEnv,
        count: bool,
    ) -> Result<u16, CompileError> {
        let name = self.next_synth_name(&format!("if_vis_{target_idx}"));
        let (shown, hidden) = branch_results(count);
        let mut fc = FnCompiler::new(self, None, false, ExprTy::Bool);
        fc.compose_env = Some(env.clone());
        let mut false_jumps = Vec::new();
        for prev in &branches[..target_idx] {
            if let Some(prev_cond) = &prev.condition {
                fc.compile_expr(prev_cond)?;
                false_jumps.push(fc.emit(Inst::new(Op::JumpIfTrue, 0, 0)));
            } else {
                // An earlier unconditional `else` shadows all later branches.
                false_jumps.push(fc.emit(Inst::new(Op::Jump, 0, 0)));
            }
        }
        if let Some(cond) = &branches[target_idx].condition {
            fc.compile_expr(cond)?;
            if count {
                false_jumps.push(fc.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                fc.emit(shown);
            }
            fc.emit(Inst::op(Op::ReturnVal));
        } else {
            fc.emit(shown);
            fc.emit(Inst::op(Op::ReturnVal));
        }
        let false_pc = fc.code.len();
        for j in false_jumps {
            fc.patch_jump(j, false_pc);
        }
        fc.emit(hidden);
        fc.emit(Inst::op(Op::ReturnVal));
        let locals = fc.local_count();
        let code = fc.finish();
        Ok(self.add_function_checked(&name, FunctionFlags::EFFECT, 0, locals, 32, code))
    }

    pub(super) fn compile_match_arm_visible_fn(
        &mut self,
        m: &miril::ui::MatchNodeIr,
        target_idx: usize,
        env: &ComposeEnv,
        count: bool,
    ) -> Result<u16, CompileError> {
        let name = self.next_synth_name(&format!("match_vis_{target_idx}"));
        let (shown, hidden) = branch_results(count);
        let mut fc = FnCompiler::new(self, None, false, ExprTy::Bool);
        fc.compose_env = Some(env.clone());
        let scrut_ty = fc.compile_expr(&m.scrutinee)?;
        let scrut_slot = fc.alloc_local("__match_vis_scrut".into(), scrut_ty)?;
        fc.emit(Inst::new(Op::StoreLocal, scrut_slot, 0));

        let mut ret_false_jumps = Vec::new();
        for (j, arm) in m.arms.iter().enumerate().take(target_idx + 1) {
            let saved_locals = fc.locals.clone();
            let mut fail_jumps = Vec::new();
            let is_wildcard = fc.emit_pat_check(scrut_slot, scrut_ty, &arm.pat, &mut fail_jumps)?;
            fc.locals = saved_locals;
            if j < target_idx {
                // Earlier arm matched -> target arm must be hidden.
                ret_false_jumps.push(fc.emit(Inst::new(Op::Jump, 0, 0)));
                let next_pc = fc.code.len();
                for fj in fail_jumps {
                    fc.patch_jump(fj, next_pc);
                }
                if is_wildcard {
                    break;
                }
            } else {
                // Target arm matched -> visible!
                fc.emit(shown);
                fc.emit(Inst::op(Op::ReturnVal));
                for fj in fail_jumps {
                    ret_false_jumps.push(fj);
                }
            }
        }

        let false_pc = fc.code.len();
        for j in ret_false_jumps {
            fc.patch_jump(j, false_pc);
        }
        fc.emit(hidden);
        fc.emit(Inst::op(Op::ReturnVal));
        let locals = fc.local_count();
        let code = fc.finish();
        Ok(self.add_function_checked(&name, FunctionFlags::EFFECT, 0, locals, 32, code))
    }

    fn lower_local_compose(
        &mut self,
        name: &str,
        compose: &ComposeFnIr,
        args: &[ComposeArgIr],
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        if args.len() != compose.params.len() {
            return Err(CompileError::Unsupported {
                detail: format!(
                    "compose `{name}` takes {} arguments, got {}",
                    compose.params.len(),
                    args.len()
                ),
            });
        }
        let has_prologue = compose
            .body
            .stmts
            .iter()
            .any(|stmt| matches!(stmt, Stmt::Local(_)));
        let live_prop = |arg: &ComposeArgIr| {
            direct_name(&arg.expr).is_some_and(|name| {
                env.niche_params
                    .get(&name.to_string())
                    .is_some_and(|binding| binding.prop)
            })
        };
        // A live value cannot cross a function boundary, so the body expands here.
        if let Some(arg) = args.iter().find(|arg| arg.reactive || live_prop(arg)) {
            if has_prologue {
                return Err(CompileError::Unsupported {
                    detail: format!(
                        "dynamic modules do not support `$` arguments to `{name}` because it declares `let` bindings"
                    ),
                }
                .at(arg.expr.span(), &env.module_path));
            }
            return self.lower_live_compose(name, compose, args, env, ops);
        }
        let args = args
            .iter()
            .zip(&compose.params)
            .map(|(arg, param)| {
                let Some(name) = direct_name(&arg.expr)
                    .filter(|name| env.prop_params.contains(&name.to_string()))
                else {
                    return Ok(arg.expr.clone());
                };
                if !matches!(param.kind, ComposeParamKind::Prop(_)) {
                    return Err(CompileError::Unsupported {
                        detail: format!(
                            "`{name}` is a `prop!` value and `{}` is a plain parameter",
                            param.name
                        ),
                    }
                    .at(name.span(), &env.module_path));
                }
                Ok(syn::parse_quote!(#name.get()))
            })
            .collect::<Result<Vec<Expr>, _>>()?;
        let value_args =
            compose
                .params
                .iter()
                .zip(&args)
                .filter_map(|(param, arg)| match &param.kind {
                    ComposeParamKind::Plain(ty) | ComposeParamKind::Prop(ty) => Some((ty, arg)),
                    _ => None,
                });
        let has_dynamic_args = value_args
            .clone()
            .any(|(_, arg)| self.eval_const_with_env(arg, env).is_err());
        if has_prologue || has_dynamic_args {
            let mut arg_fns = [0; 4];
            let mut arg_count = 0;
            for (ty, expr) in value_args {
                if arg_count == arg_fns.len() {
                    return Err(CompileError::Unsupported {
                        detail: "nested dynamic composition supports at most four value arguments"
                            .into(),
                    });
                }
                let expected = self.resolve_expr_ty(&type_short_name(ty));
                arg_fns[arg_count] =
                    self.compile_expr_fn("compose_arg", expr, env, expected, None)?;
                arg_count += 1;
            }
            let name = self
                .compose_function_names
                .get(name)
                .map_or(name, String::as_str);
            let name_idx = self.builder.add_str(name);
            ops.push(BlueprintOp::MountLocalCompose {
                name_idx,
                arg_count: arg_count as u8,
                arg_fns,
            });
        } else {
            let mut sub_env = env.clone();
            let qualified = self
                .compose_function_names
                .get(name)
                .map_or(name, String::as_str);
            sub_env.module_path = qualified
                .rsplit_once("::")
                .map_or("", |(path, _)| path)
                .into();
            for (parameter, arg) in compose.params.iter().zip(&args) {
                let name = parameter.name.to_string();
                if let Expr::Path(path) = arg
                    && let Some(binding) =
                        env.model_params.get(&path_to_string(&path.path)).cloned()
                {
                    sub_env.model_params.insert(name, binding);
                } else if let Ok(value) = self.eval_const_with_env(arg, env) {
                    if matches!(parameter.kind, ComposeParamKind::Prop(_)) {
                        sub_env.prop_params.insert(name.clone());
                    } else {
                        sub_env.prop_params.remove(&name);
                    }
                    sub_env.const_overrides.insert(name, value);
                } else {
                    return Err(CompileError::Unsupported {
                        detail: "inlined compose arguments must be models or constants".into(),
                    });
                }
            }
            if let Some(tree) = find_ui_macro_in_block(&compose.body)? {
                self.lower_ui_nodes(&tree.nodes, &sub_env, ops)?;
            }
        }
        Ok(())
    }

    /// Expand a composition whose `prop!` arguments follow the caller's state.
    fn lower_live_compose(
        &mut self,
        name: &str,
        compose: &ComposeFnIr,
        args: &[ComposeArgIr],
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        let qualified = self
            .compose_function_names
            .get(name)
            .cloned()
            .unwrap_or_else(|| name.to_string());
        let mut sub_env = ComposeEnv {
            module_path: qualified
                .rsplit_once("::")
                .map_or("", |(path, _)| path)
                .into(),
            // Caller argument slots stay in place; their names are not visible.
            plain_params: env
                .plain_params
                .iter()
                .enumerate()
                .map(|(index, (_, ty))| (format!("#{index}"), *ty))
                .collect(),
            niche_stack: env.niche_stack.clone(),
            ..ComposeEnv::default()
        };
        if sub_env.niche_stack.contains(&qualified) {
            return Err(CompileError::Unsupported {
                detail: format!("`{name}` expands into itself"),
            });
        }
        sub_env.niche_stack.push(qualified.clone());
        let captured = |expr: Expr| NicheSource::Expr(Rc::new((expr, env.clone())));
        let mut props = BTreeSet::new();
        for (param, arg) in compose.params.iter().zip(args) {
            let pname = param.name.to_string();
            let at = |detail: String| {
                CompileError::Unsupported { detail }.at(arg.expr.span(), &env.module_path)
            };
            let forwarded = direct_name(&arg.expr).map(ToString::to_string);
            let (ty, prop) = match &param.kind {
                ComposeParamKind::ModelRead(_) if !arg.reactive => {
                    let binding = forwarded
                        .and_then(|name| env.model_params.get(&name))
                        .ok_or_else(|| at(format!("`{pname}` requires a model parameter")))?;
                    sub_env.model_params.insert(pname, binding.clone());
                    continue;
                }
                ComposeParamKind::Prop(ty) => (ty, true),
                ComposeParamKind::Plain(ty) if !arg.reactive => (ty, false),
                _ => {
                    return Err(at(format!(
                        "`$` needs a `prop!` parameter; `{pname}` is not one"
                    )));
                }
            };
            let ty = self.resolve_expr_ty(&type_short_name(ty));
            let niche = forwarded
                .as_ref()
                .and_then(|name| env.niche_params.get(name));
            let static_prop = forwarded
                .as_ref()
                .is_some_and(|name| env.prop_params.contains(name));
            if !prop && (static_prop || niche.is_some_and(|binding| binding.prop)) {
                return Err(at(format!(
                    "a `prop!` value cannot fill the plain parameter `{pname}`"
                )));
            }
            let source = if let Some(binding) = niche
                && !arg.reactive
            {
                binding.source.clone()
            } else if static_prop || niche.is_some() {
                let name = direct_name(&arg.expr).expect("forwarded name");
                captured(syn::parse_quote!(#name.get()))
            } else if arg.reactive {
                captured(arg.expr.clone())
            } else if let Ok(value) = self.eval_const_with_env(&arg.expr, env) {
                if !prop {
                    sub_env.const_overrides.insert(pname, value);
                    continue;
                }
                NicheSource::Const(value)
            } else if forwarded
                .as_ref()
                .is_some_and(|name| env.plain_params.iter().any(|(param, _)| param == name))
            {
                captured(arg.expr.clone())
            } else {
                return Err(at(format!(
                    "`{pname}` requires a constant, a composition parameter, or `$` on a `prop!` parameter"
                )));
            };
            if prop {
                props.insert(pname.clone());
            }
            sub_env
                .niche_params
                .insert(pname, NicheBinding { prop, ty, source });
        }
        if let Some(mut tree) = find_ui_macro_in_block(&compose.body)? {
            read_reactive_props(&mut tree.nodes, &props);
            self.lower_ui_nodes(&tree.nodes, &sub_env, ops)?;
        }
        Ok(())
    }

    fn lower_widget_node(
        &mut self,
        node: &WidgetNodeIr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        if self.is_niche(&node.name.to_string()) {
            return self.lower_niche_instance(node, env, ops);
        }
        self.lower_widget_node_with(node, env, ops, |lowerer, ops| {
            lowerer.lower_ui_nodes(&node.children, env, ops)
        })
    }

    /// Lower one widget, with `children` filling it before it closes.
    pub(super) fn lower_widget_node_with(
        &mut self,
        node: &WidgetNodeIr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
        children: impl FnOnce(&mut Self, &mut Vec<BlueprintOp>) -> Result<(), CompileError>,
    ) -> Result<(), CompileError> {
        let node_name = node.name.to_string();
        let (widget_id_raw, builtin_wid, ext_widget) = if let Some(wid) = node.widget_id {
            (wid as u16, Some(wid), None)
        } else if let Some((ext_id, desc)) = self.find_ext_widget(&node_name) {
            (ext_id, None, Some(desc))
        } else {
            return Err(CompileError::Unsupported {
                detail: format!("unknown widget `{}` in ui! blueprint", node.name),
            }
            .at(node.name.span(), &env.module_path));
        };
        let plan = node.resolve();
        if let Some(error) = plan.errors.first() {
            return Err(CompileError::Unsupported {
                detail: error.to_string(),
            }
            .at(error.span(), &env.module_path));
        }
        self.check_widget_attrs(node, &plan, builtin_wid, &env.module_path)?;
        let leading = |wanted: fn(&Class<'_>) -> bool| {
            plan.authored()
                .map(|(authored, _)| authored)
                .find(|authored| wanted(&authored.class))
        };
        ops.push(BlueprintOp::SpawnWidget {
            widget_id: widget_id_raw,
        });

        // 1. Named ID (`id: "name"` or `id: id(name)`)
        if let Some(id) = leading(|class| matches!(class, Class::Id)) {
            let id_expr = id.value;
            let id_str =
                extract_str_or_ident(id_expr).ok_or_else(|| CompileError::Unsupported {
                    detail: format!(
                        "widget `id:` must be a string literal or `id(ident)`, got `{}`",
                        quote::quote!(#id_expr)
                    ),
                })?;
            let str_idx = self.builder.add_str(&id_str);
            ops.push(BlueprintOp::SetNamedId { str_idx });
        }

        if node.is_container {
            ops.push(BlueprintOp::AttachEnchant {
                enchant_id: mirui_schema::enchant::EnchantId::LayoutContainer as u16,
                arg_count: 0,
                const_args: [0; 6],
            });
        }
        let mut late_enchants = Vec::new();
        for enchant in &node.enchants {
            let (early, op) = self
                .lower_enchant(enchant, env)
                .map_err(|error| error.at(enchant.span(), &env.module_path))?;
            if early {
                ops.push(op);
            } else {
                late_enchants.push(op);
            }
        }

        // Inferred values that presets and classes replace go first; the rest
        // follow the authored ones.
        let mut absolute_position = false;
        for entry in &plan.entries {
            match entry.kind {
                // Authored values are lowered after presets and classes.
                Kind::Authored(_) => {}
                // The VM spawner applies layout/clip/scroll defaults from the same descriptor.
                Kind::Default(default) => match default {
                    WidgetDefault::Direction(_)
                    | WidgetDefault::Grow
                    | WidgetDefault::ZeroMinWidth
                    | WidgetDefault::ZeroMinHeight
                    | WidgetDefault::ClipChildren
                    | WidgetDefault::ScrollContainer => {}
                    WidgetDefault::HitTestTransparent => {
                        ops.push(BlueprintOp::AttachEnchant {
                            enchant_id: mirui_schema::enchant::EnchantId::IgnoreHitTest as u16,
                            arg_count: 0,
                            const_args: [0; 6],
                        });
                    }
                },
                Kind::Inferred(Inferred::AbsolutePosition) => absolute_position = true,
                Kind::Inferred(Inferred::BorderWidth { px }) => {
                    let const_idx = self.builder.add_const(Val::fixed(Fixed::from_int(px)));
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::BorderWidth as u16,
                        const_idx,
                    });
                }
            }
        }

        // 2. Style preset expansion (`style: CARD`)
        if let Some(preset) = leading(|class| matches!(class, Class::Preset)) {
            self.lower_widget_preset(builtin_wid, preset.value, env, ops)
                .map_err(|error| error.at(preset.value.span(), &env.module_path))?;
        }

        // A labelled widget's size defaults are applied when the VM spawns it, before
        // its fields are written. Natively they are applied after, and a written
        // `height` keeps the default `min_height` away; undo it here.
        if builtin_wid
            .and_then(widget_by_id)
            .is_some_and(|desc| desc.has_label())
        {
            let mask = self.explicit_style_mask(&plan, env);
            if mask & attrs::style_bits("height") != 0
                && mask & attrs::style_bits("min_height") == 0
            {
                let const_idx = self.builder.add_const(Val::dimension_auto());
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: PropId::MinHeight as u16,
                    const_idx,
                });
            }
        }

        self.lower_transitions(&node.transitions, Some(env), true, ops)?;
        self.lower_presence(node.enter.as_ref(), node.exit.as_ref(), true, ops)?;

        // 2b. Style classes (`class: "btn primary"`, `class: ["a", "b"]`, or `class: ${ ... }`)
        if let Some(classes) = leading(|class| matches!(class, Class::Classes)) {
            let mask = self.explicit_style_mask(&plan, env);
            if mask != 0 {
                ops.push(BlueprintOp::SetStyleExplicit { mask });
            }
            if classes.binding == Binding::Reactive {
                let fn_idx =
                    self.compile_expr_fn("class", classes.value, env, ExprTy::Str, None)?;
                ops.push(BlueprintOp::BindReactiveProp {
                    prop_id: PropId::Class as u16,
                    fn_idx,
                });
            } else {
                let raw = self
                    .eval_class_list_str(classes.value, env)
                    .ok_or_else(|| {
                        CompileError::Unsupported {
                            detail:
                                "`class:` requires constant names; use `${...}` for a runtime value"
                                    .into(),
                        }
                        .at(classes.value.span(), &env.module_path)
                    })?;
                let sidx = self.builder.add_str(&raw);
                let c = self.builder.add_const(Val::const_str(sidx));
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: PropId::Class as u16,
                    const_idx: c,
                });
            }
        }

        // A labelled widget holds a label `Text` only when it is given text, as natively.
        if builtin_wid
            .and_then(widget_by_id)
            .is_some_and(|desc| desc.has_label())
            && plan
                .authored()
                .any(|(authored, _)| holds_text(&authored.class))
        {
            let str_idx = self.builder.add_str("");
            ops.push(BlueprintOp::SetStaticText {
                str_idx,
                capacity: 0,
            });
            let label = self.builder.add_str(ParagraphBase::Label.token());
            let const_idx = self.builder.add_const(Val::const_str(label));
            ops.push(BlueprintOp::SetConstProp {
                prop_id: PropId::Paragraph as u16,
                const_idx,
            });
        }

        // 3. Scan explicit capacities first for bounded text
        let capacity = self.widget_capacity(&plan, env, false)?;
        let preedit_capacity = self.widget_capacity(&plan, env, true)?;
        let builtin_desc = builtin_wid.and_then(widget_by_id);
        let is_text_input = builtin_desc.is_some_and(WidgetDescriptor::is_text_editing_widget);
        if is_text_input && (capacity.is_some() || preedit_capacity.is_some()) {
            ops.push(BlueprintOp::SetTextEditingCapacity {
                capacity: capacity.unwrap_or(u16::MAX),
                preedit_capacity: preedit_capacity.unwrap_or(u16::MAX),
            });
        }
        let text_capacity = if is_text_input {
            0
        } else {
            capacity.unwrap_or(0)
        };
        if text_capacity > 0
            && !plan
                .authored()
                .any(|(authored, _)| matches!(authored.class, Class::PrimaryText))
        {
            let str_idx = self.builder.add_str("");
            ops.push(BlueprintOp::SetStaticText {
                str_idx,
                capacity: text_capacity,
            });
        }

        // 4. Widget attributes (apply schema-declared bound fields first so
        //    initial values aren't clamped against default bounds).
        let mut ordered: Vec<_> = plan.authored().map(|(authored, _)| authored).collect();
        ordered.sort_by_key(|authored| {
            let applies_first = matches!(authored.class, Class::Field | Class::BoundField)
                && mirui_schema::prop::widget_prop(&node_name, &authored.name)
                    .is_some_and(|prop| prop.apply_first);
            !applies_first
        });
        let target = AttrTarget {
            node,
            plan: &plan,
            builtin: builtin_wid,
            extension: ext_widget,
            text_capacity,
        };
        for authored in ordered {
            self.lower_attr(authored, &target, env, ops)
                .map_err(|error| error.at(attrs::attr_span(authored), &env.module_path))?;
        }

        self.lower_paragraph_overrides(&plan, builtin_wid, env, ops)?;
        if absolute_position {
            self.lower_class_field(
                mirui_schema::style::StyleFieldId::Position,
                &syn::parse_quote!(Position::Absolute),
                &ComposeEnv::default(),
                ops,
            )?;
        }

        ops.extend(late_enchants);

        // 6. Events (`on Tap`, `on DoubleTap`, `on Pinch`, `on Submitted`, `on ScrollChanged`, etc.)
        for ev in &node.events {
            self.lower_event_handler(ev, &node_name, ext_widget, env, ops)
                .map_err(|error| error.at(ev.name.span(), &env.module_path))?;
        }

        // 7. Children
        children(self, ops)?;

        ops.push(BlueprintOp::PopWidget);
        Ok(())
    }

    /// Lower one authored attribute. A value without `$` is read once, as the
    /// native build reads it.
    fn lower_attr(
        &mut self,
        authored: &Authored<'_>,
        target: &AttrTarget<'_>,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        self.reading_once(authored.binding == Binding::Static, |this| {
            this.lower_attr_value(authored, target, env, ops)
        })
    }

    fn lower_attr_value(
        &mut self,
        authored: &Authored<'_>,
        target: &AttrTarget<'_>,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        let node_name = target.node.name.to_string();
        let name = authored.name.as_str();
        let value = authored.value;
        let reactive = authored.binding == Binding::Reactive;
        if target
            .builtin
            .and_then(widget_by_id)
            .is_some_and(|desc| desc.rejects_text_attr(name))
        {
            return Err(CompileError::Unsupported {
                detail: format!(
                    "`TextInput` has no `{name}` attribute; share a document with `[TextEditing::new(..)]`"
                ),
            });
        }
        match &authored.class {
            // Lowered ahead of the other attributes.
            Class::Id | Class::Preset | Class::Classes | Class::Capacity { .. } => {}
            // Merged into one value after the other attributes.
            Class::ParagraphPart(_) => {}
            Class::Paragraph => {
                if !attrs::has_paragraph_override(target.plan) {
                    self.lower_widget_style_value(
                        &node_name,
                        StyleFieldId::Paragraph,
                        value,
                        env,
                        ops,
                    )?;
                }
            }
            Class::PrimaryText => {
                if let Some(i18n_key) = extract_localized_key(value) {
                    let str_idx = self.builder.add_str(&i18n_key);
                    ops.push(BlueprintOp::SetLocalizedText { str_idx });
                } else if let Some(s) = self.try_eval_str(value, env) {
                    let str_idx = self.builder.add_str(&s);
                    ops.push(BlueprintOp::SetStaticText {
                        str_idx,
                        capacity: target.text_capacity,
                    });
                } else {
                    let fn_idx = self.compile_expr_fn("text", value, env, ExprTy::Str, None)?;
                    ops.push(BlueprintOp::BindReactiveText {
                        fn_idx,
                        capacity: target.reactive_capacity(),
                    });
                }
            }
            Class::Gap => {
                if let Ok(ConstValue::Scalar(v, ExprTy::I32)) = self.eval_const_with_env(value, env)
                    && let Ok(gap_px) = i16::try_from(v.as_i32().unwrap_or(0))
                {
                    ops.push(BlueprintOp::SetGapPx { gap_px });
                } else {
                    for field in [StyleFieldId::RowGap, StyleFieldId::ColumnGap] {
                        self.lower_widget_style_value(&node_name, field, value, env, ops)?;
                    }
                }
            }
            Class::Frame { width, height, .. } => {
                for (field, value) in [(StyleFieldId::Width, width), (StyleFieldId::Height, height)]
                {
                    self.lower_widget_style_value(&node_name, field, value, env, ops)?;
                }
            }
            Class::Border { color, width } => {
                for (field, value) in [
                    (StyleFieldId::BorderColor, color),
                    (StyleFieldId::BorderWidth, width),
                ] {
                    self.lower_widget_style_value(&node_name, field, value, env, ops)?;
                }
            }
            Class::Style(spec) => {
                self.lower_widget_style_value(&node_name, spec.id, value, env, ops)?;
            }
            Class::Transform(_) => {
                self.lower_transform_attr(name, value, reactive, env, ops)?;
            }
            Class::Bound(prop) => {
                if prop.id == PropId::TextContent {
                    let fn_idx = self.compile_expr_fn(name, value, env, ExprTy::Str, None)?;
                    ops.push(BlueprintOp::BindReactiveText {
                        fn_idx,
                        capacity: target.reactive_capacity(),
                    });
                } else {
                    let expected = expected_ty_for_prop(prop.id);
                    let fn_idx = self.compile_expr_fn(name, value, env, expected, None)?;
                    ops.push(BlueprintOp::BindReactiveProp {
                        prop_id: prop.id as u16,
                        fn_idx,
                    });
                }
            }
            Class::Responsive(prop, layout) => {
                self.lower_responsive_attr(name, prop.id, layout, env, ops)?;
            }
            // The VM has these only as far as the widget declares a property.
            Class::ComponentSetter
            | Class::BoundField
            | Class::Property(_)
            | Class::TextPath
            | Class::Image
            | Class::LayoutText
            | Class::Field
            | Class::Unknown => {
                self.lower_named_attr(authored, target, env, ops)?;
            }
        }
        Ok(())
    }

    /// Lower an attribute through the property its name has on the widget.
    fn lower_named_attr(
        &mut self,
        authored: &Authored<'_>,
        target: &AttrTarget<'_>,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        let node_name = target.node.name.to_string();
        let name = authored.name.as_str();
        let expr = authored.value;
        let reactive = authored.binding == Binding::Reactive;
        // No field or builder method `ui!` writes takes a bare float literal.
        if !reactive
            && matches!(
                expr,
                Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Float(_),
                    ..
                })
            )
        {
            return Err(float_field_error(name));
        }
        let declared = target
            .builtin
            .and_then(|_| mirui_schema::prop::widget_prop(&node_name, name));
        if reactive && declared.is_some_and(|prop| !prop.bindable) {
            return Err(CompileError::Unsupported {
                detail: format!(
                    "`{node_name}` has no reactive `{name}`; select the widget with `if`"
                ),
            });
        }
        let prop_id = declared.map(|prop| prop.id);
        if let Some(pid) = prop_id {
            if reactive {
                let expected = expected_ty_for_prop(pid);
                let fn_idx = self.compile_expr_fn(name, expr, env, expected, None)?;
                ops.push(BlueprintOp::BindReactiveProp {
                    prop_id: pid as u16,
                    fn_idx,
                });
            } else if pid == PropId::Paragraph {
                let token = if let Some(s) = self.try_eval_str(expr, env) {
                    s
                } else if let Some(spec) = self.extract_paragraph_style_spec(expr)? {
                    spec
                } else {
                    return Err(CompileError::Unsupported {
                        detail: "unsupported `paragraph` expression in dynamic module".into(),
                    });
                };
                let sidx = self.builder.add_str(&token);
                let c = self.builder.add_const(Val::const_str(sidx));
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: pid as u16,
                    const_idx: c,
                });
            } else if pid == PropId::PageTransition {
                let token = if let Some(s) = self.try_eval_str(expr, env) {
                    s
                } else if let Some(spec) = self.extract_page_transition_spec(expr)? {
                    spec
                } else {
                    return Err(CompileError::Unsupported {
                        detail: "unsupported `transition` expression in dynamic module".into(),
                    });
                };
                let sidx = self.builder.add_str(&token);
                let c = self.builder.add_const(Val::const_str(sidx));
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: pid as u16,
                    const_idx: c,
                });
            } else if (pid == PropId::ImageSource || pid == PropId::MirrorSource)
                && let Some(token) = self.try_eval_str(expr, env)
            {
                let sidx = self.builder.add_str(&token);
                let c = self.builder.add_const(Val::const_str(sidx));
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: pid as u16,
                    const_idx: c,
                });
            } else if let Ok(ConstValue::Scalar(val, _)) = self.eval_const_expr(expr) {
                // The native parameter is a `u8`, which rejects other values.
                if prop_by_id(pid).is_some_and(|prop| prop.value_kind == PropValueKind::U8)
                    && val
                        .as_u32()
                        .ok()
                        .and_then(|v| u8::try_from(v).ok())
                        .is_none()
                {
                    return Err(CompileError::Unsupported {
                        detail: format!("`{name}` requires an integer from 0 to 255"),
                    });
                }
                let val = coerce_const_for_prop(pid, val);
                let c = self.builder.add_const(val);
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: pid as u16,
                    const_idx: c,
                });
            } else {
                let expected = expected_ty_for_prop(pid);
                let fn_idx = self.compile_expr_fn(name, expr, env, expected, None)?;
                ops.push(BlueprintOp::BindReactiveProp {
                    prop_id: pid as u16,
                    fn_idx,
                });
            }
        } else if let Some(ext) = target.extension
            && let Some((ext_prop_id, pdesc)) = Self::find_ext_prop(ext, name)
        {
            if reactive {
                let expected = expected_ty_for_value_kind(pdesc.value_kind);
                let fn_idx = self.compile_expr_fn(name, expr, env, expected, None)?;
                ops.push(BlueprintOp::BindReactiveProp {
                    prop_id: ext_prop_id,
                    fn_idx,
                });
            } else if pdesc.value_kind == PropValueKind::Str
                && let Some(s) = self.try_eval_str(expr, env)
            {
                let sidx = self.builder.add_str(&s);
                let c = self.builder.add_const(Val::const_str(sidx));
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: ext_prop_id,
                    const_idx: c,
                });
            } else if let Ok(ConstValue::Scalar(val, _)) = self.eval_const_with_env(expr, env) {
                let val = coerce_const_for_value_kind(pdesc.value_kind, val);
                let c = self.builder.add_const(val);
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: ext_prop_id,
                    const_idx: c,
                });
            } else {
                let expected = expected_ty_for_value_kind(pdesc.value_kind);
                let fn_idx = self.compile_expr_fn(name, expr, env, expected, None)?;
                ops.push(BlueprintOp::BindReactiveProp {
                    prop_id: ext_prop_id,
                    fn_idx,
                });
            }
        } else {
            return Err(CompileError::Unsupported {
                detail: format!(
                    "unsupported widget attribute `{name}` on `{}`",
                    target.node.name
                ),
            });
        }
        Ok(())
    }

    fn lower_responsive_attr(
        &mut self,
        name: &str,
        prop: PropId,
        value: &LayoutValue,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        if value.dependencies.is_empty() {
            return Err(CompileError::Unsupported {
                detail: format!(
                    "responsive attribute `{name}` must reference at least one layout dependency"
                ),
            });
        }
        if value.dependencies.len() > 4 {
            return Err(CompileError::Unsupported {
                detail: format!(
                    "responsive attribute `{name}` has {} layout dependencies (maximum is 4)",
                    value.dependencies.len()
                ),
            });
        }
        let dep_count = value.dependencies.len();
        let mut dep_axes = [0u8; 4];
        let mut dep_named_strs = [u16::MAX; 4];
        for (i, dep) in value.dependencies.iter().enumerate() {
            let (axis, named_str) = encode_layout_dep(&mut self.builder, dep);
            dep_axes[i] = axis;
            dep_named_strs[i] = named_str;
        }
        let expected = expected_ty_for_prop(prop);
        let fn_idx = self.compile_responsive_fn(name, value, env, expected)?;
        ops.push(BlueprintOp::BindResponsiveProp {
            prop_id: prop as u16,
            fn_idx,
            dep_count: dep_count as u8,
            dep_axes,
            dep_named_strs,
        });
        Ok(())
    }

    pub(super) fn lower_style_ir(
        &mut self,
        style_ir: &StyleIr,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        self.lower_style_ir_impl(style_ir, ops, false)
    }

    pub(super) fn lower_class_style_ir(
        &mut self,
        style_ir: &StyleIr,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        self.lower_style_ir_impl(style_ir, ops, true)
            .map_err(|error| match error {
                CompileError::Unsupported { detail } => CompileError::Unsupported {
                    detail: format!("unsupported or non-constant style class field: {detail}"),
                },
                other => other,
            })
    }

    fn lower_style_ir_impl(
        &mut self,
        style_ir: &StyleIr,
        ops: &mut Vec<BlueprintOp>,
        class: bool,
    ) -> Result<(), CompileError> {
        let empty_env = ComposeEnv::default();
        for entry in &style_ir.common {
            match entry {
                StyleEntryIr::Field {
                    spec,
                    attr_name,
                    value,
                } => {
                    attrs::reject_float_field(spec.id, attr_name, value, "")?;
                    self.lower_static_style_field(spec.id, value, &empty_env, ops)?;
                }
                StyleEntryIr::Gap { value } => {
                    attrs::reject_float_field(StyleFieldId::RowGap, "gap", value, "")?;
                    if !class
                        && let Ok(ConstValue::Scalar(v, ExprTy::I32)) = self.eval_const_expr(value)
                        && let Ok(gap_px) = i16::try_from(v.as_i32().unwrap_or(0))
                    {
                        ops.push(BlueprintOp::SetGapPx { gap_px });
                    } else {
                        for field in [StyleFieldId::RowGap, StyleFieldId::ColumnGap] {
                            self.lower_static_style_field(field, value, &empty_env, ops)?;
                        }
                    }
                }
                StyleEntryIr::FrameSingle { value } => {
                    attrs::reject_float_field(StyleFieldId::Width, "frame", value, "")?;
                    let val = self.eval_dimension_val(value)?;
                    let c = self.builder.add_const(val);
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::Width as u16,
                        const_idx: c,
                    });
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::Height as u16,
                        const_idx: c,
                    });
                }
                StyleEntryIr::FramePair { width, height } => {
                    attrs::reject_float_field(StyleFieldId::Width, "frame", width, "")?;
                    attrs::reject_float_field(StyleFieldId::Height, "frame", height, "")?;
                    let cw = self.builder.add_const(self.eval_dimension_val(width)?);
                    let ch = self.builder.add_const(self.eval_dimension_val(height)?);
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::Width as u16,
                        const_idx: cw,
                    });
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::Height as u16,
                        const_idx: ch,
                    });
                }
                StyleEntryIr::Border { color, width } => {
                    self.lower_static_style_field(
                        StyleFieldId::BorderColor,
                        color,
                        &empty_env,
                        ops,
                    )?;
                    self.lower_static_style_field(
                        StyleFieldId::BorderWidth,
                        width,
                        &empty_env,
                        ops,
                    )?;
                }
            }
        }
        for (spec, _, value) in &style_ir.button {
            self.lower_static_style_field(spec.id, value, &empty_env, ops)?;
        }
        if style_ir.implies_absolute_position {
            self.lower_class_field(
                StyleFieldId::Position,
                &syn::parse_quote!(Position::Absolute),
                &empty_env,
                ops,
            )?;
        }
        if style_ir.paragraph.is_present() {
            let paragraph = &style_ir.paragraph;
            let base = paragraph
                .base
                .clone()
                .unwrap_or_else(|| syn::parse_quote!(ParagraphStyle::new()));
            let merged = attrs::merge_paragraph(
                base,
                [
                    &paragraph.text_align,
                    &paragraph.text_wrap,
                    &paragraph.overflow,
                    &paragraph.max_lines,
                    &paragraph.line_height,
                ]
                .map(Option::as_ref),
            );
            self.lower_static_style_field(StyleFieldId::Paragraph, &merged, &empty_env, ops)?;
        }
        for transform in &style_ir.transforms {
            let (name, expr) = match transform {
                TransformStyleEntry::Field(name, expr) => (*name, expr),
                TransformStyleEntry::UniformScale(expr) => ("scale", expr),
            };
            if class && miril::anim::transform_attr_is_nonconstant_in_class(name) {
                return Err(nonconstant_class_field(name));
            }
            attrs::reject_float_transform(name, expr, "")?;
            self.lower_transform_attr(name, expr, false, &empty_env, ops)?;
        }
        self.lower_transitions(&style_ir.transitions, None, false, ops)?;
        self.lower_presence(style_ir.enter.as_ref(), style_ir.exit.as_ref(), false, ops)?;
        Ok(())
    }

    fn lower_class_field(
        &mut self,
        field: mirui_schema::style::StyleFieldId,
        expr: &Expr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        use mirui_schema::style::StyleFieldId;
        let value = match field {
            StyleFieldId::Position | StyleFieldId::Wrap => {
                let variant = path_tail(expr).unwrap_or_default();
                let code = if field == StyleFieldId::Position {
                    Position::from_name(&variant).map(|position| position as u32)
                } else {
                    FlexWrap::from_name(&variant).map(|wrap| wrap as u32)
                }
                .ok_or_else(|| nonconstant_class_field("position or wrap"))?;
                Val::u32(code)
            }
            StyleFieldId::PressedTextColor | StyleFieldId::ClipChildren | StyleFieldId::Shrink => {
                let Ok(ConstValue::Scalar(value, ty)) = self.eval_const_with_env(expr, env) else {
                    return Err(nonconstant_class_field(
                        "pressed_text_color, clip_children, or shrink",
                    ));
                };
                if field == StyleFieldId::Shrink && ty == ExprTy::I32 {
                    Val::fixed(Fixed::from_int(value.as_i32().expect("integer constant")))
                } else {
                    value
                }
            }
            _ => return Err(nonconstant_class_field("style")),
        };
        let const_idx = self.builder.add_const(value);
        ops.push(BlueprintOp::SetClassField { field, const_idx });
        Ok(())
    }

    fn lower_presence(
        &self,
        enter: Option<&Expr>,
        exit: Option<&Expr>,
        is_ui_layer: bool,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        for (expr, is_exit) in [(enter, false), (exit, true)] {
            if let Some(expr) = expr {
                ops.push(BlueprintOp::SetPresence {
                    spec: self.eval_presence_expr(expr)?,
                    is_exit,
                    is_ui_layer,
                });
            }
        }
        Ok(())
    }

    /// Lower transitions into the widget's own layer (`is_ui_layer`, written on
    /// the widget) or the layer of its `style:` preset.
    fn lower_transitions(
        &mut self,
        transitions: &[miril::anim::TransitionIr],
        env: Option<&ComposeEnv>,
        is_ui_layer: bool,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        for declaration in transitions {
            if declaration.slots.is_empty() {
                return Err(CompileError::Unsupported {
                    detail: format!("unknown dynamic animation key `{}`", declaration.key),
                });
            }
            match self.eval_transition(&declaration.value) {
                Ok(val) => {
                    let spec = val.transition_spec().expect("transition value");
                    for &slot in &declaration.slots {
                        ops.push(BlueprintOp::SetAnimSlot {
                            slot: slot as u8,
                            kind_or_ease: spec.kind_or_ease,
                            duration_ms: spec.duration_ms,
                            param_raw: spec.param_raw,
                            is_ui_layer,
                        });
                    }
                }
                Err(err) => {
                    let env = env.ok_or(err)?;
                    let fn_idx = self.compile_expr_fn(
                        "transition",
                        &declaration.value,
                        env,
                        ExprTy::Transition,
                        None,
                    )?;
                    for &slot in &declaration.slots {
                        ops.push(BlueprintOp::SetAnimSlotDynamic {
                            slot: slot as u8,
                            fn_idx,
                            is_ui_layer,
                        });
                    }
                }
            }
        }
        Ok(())
    }

    fn lower_transform_attr(
        &mut self,
        name: &str,
        expr: &Expr,
        reactive: bool,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        for (axis, &field) in miril::anim::transform_fields(name).iter().enumerate() {
            let expr = if matches!(name, "translate" | "scale") {
                transform_channel(expr, axis, name == "scale")?
            } else {
                expr.clone()
            };
            let prop = style_prop(field).expect("every transform channel has a property");
            if reactive || prop == PropId::Origin {
                let fn_idx =
                    self.compile_expr_fn(field, &expr, env, expected_ty_for_prop(prop), None)?;
                ops.push(BlueprintOp::BindReactiveProp {
                    prop_id: prop as u16,
                    fn_idx,
                });
            } else {
                let ConstValue::Scalar(val, _) = self.eval_const_with_env(&expr, env)? else {
                    return Err(CompileError::TypeMismatch {
                        detail: format!("expected a numeric value for `{field}`"),
                    });
                };
                let const_idx = self.builder.add_const(coerce_const_for_prop(prop, val));
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: prop as u16,
                    const_idx,
                });
            }
        }
        Ok(())
    }

    pub(super) fn lower_static_style_field(
        &mut self,
        field: StyleFieldId,
        expr: &Expr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        let attr_name = field.spec().key;
        match field {
            StyleFieldId::Padding => {
                let op = self
                    .padding_op(expr, env)
                    .ok_or_else(|| unsupported_style_value(attr_name, expr))?;
                ops.push(op);
                return Ok(());
            }
            StyleFieldId::Grow => {
                let fixed = match self.eval_const_with_env(expr, env) {
                    Ok(ConstValue::Scalar(v, ExprTy::Fixed)) => v.as_fixed().ok(),
                    Ok(ConstValue::Scalar(v, ExprTy::I32)) => v.as_i32().ok().map(Fixed::from_int),
                    _ => None,
                }
                .ok_or_else(|| unsupported_style_value(attr_name, expr))?;
                ops.push(BlueprintOp::SetGrow {
                    fixed_raw: fixed.to_bits(),
                });
                return Ok(());
            }
            StyleFieldId::Wrap
            | StyleFieldId::Position
            | StyleFieldId::ClipChildren
            | StyleFieldId::Shrink
            | StyleFieldId::PressedTextColor => {
                return self
                    .lower_class_field(field, expr, env, ops)
                    .map_err(|_| unsupported_style_value(attr_name, expr));
            }
            StyleFieldId::FontStack => {
                let token = self
                    .try_eval_str(expr, env)
                    .or_else(|| extract_font_token_name(expr))
                    .ok_or_else(|| unsupported_style_value(attr_name, expr))?;
                let sidx = self.builder.add_str(&token);
                let c = self.builder.add_const(Val::const_str(sidx));
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: PropId::FontFamily as u16,
                    const_idx: c,
                });
                return Ok(());
            }
            StyleFieldId::Paragraph => {
                let token = if let Some(s) = self.try_eval_str(expr, env) {
                    s
                } else if let Some(spec) = self.extract_paragraph_style_spec(expr)? {
                    spec
                } else {
                    return Err(CompileError::Unsupported {
                        detail: "unsupported `paragraph` expression in dynamic module".into(),
                    });
                };
                let sidx = self.builder.add_str(&token);
                let c = self.builder.add_const(Val::const_str(sidx));
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: PropId::Paragraph as u16,
                    const_idx: c,
                });
                return Ok(());
            }
            StyleFieldId::Align => {
                let code = path_tail(expr)
                    .and_then(|variant| AlignItems::from_name(&variant))
                    .map(|align| align as u32);
                let code = code.ok_or_else(|| unsupported_style_value(attr_name, expr))?;
                let c = self.builder.add_const(Val::u32(code));
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: PropId::AlignItems as u16,
                    const_idx: c,
                });
                return Ok(());
            }
            StyleFieldId::Justify => {
                let code = path_tail(expr)
                    .and_then(|variant| JustifyContent::from_name(&variant))
                    .map(|justify| justify as u32);
                let code = code.ok_or_else(|| unsupported_style_value(attr_name, expr))?;
                let c = self.builder.add_const(Val::u32(code));
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: PropId::JustifyContent as u16,
                    const_idx: c,
                });
                return Ok(());
            }
            _ => {}
        }

        let pid = style_prop(attr_name).ok_or_else(|| CompileError::Unsupported {
            detail: format!("style attribute `{attr_name}` is not supported in dynamic modules"),
        })?;
        let value = match self.eval_const_with_env(expr, env) {
            Ok(ConstValue::Scalar(value, ty)) => Some((value, ty)),
            _ => None,
        };
        let val = match pid {
            PropId::Width
            | PropId::Height
            | PropId::MinWidth
            | PropId::MinHeight
            | PropId::MaxWidth
            | PropId::MaxHeight
            | PropId::Left
            | PropId::Top
            | PropId::RowGap
            | PropId::ColumnGap => value.and_then(|(value, ty)| match ty {
                ExprTy::Dimension => Some(value),
                ExprTy::Fixed => value.as_fixed().ok().map(Val::dimension_px_fixed),
                ExprTy::I32 => value
                    .as_i32()
                    .ok()
                    .map(|px| Val::dimension_px_fixed(Fixed::from_int(px))),
                _ => None,
            }),
            _ => value.map(|(value, _)| coerce_const_for_prop(pid, value)),
        }
        .ok_or_else(|| unsupported_style_value(attr_name, expr))?;
        let c = self.builder.add_const(val);
        ops.push(BlueprintOp::SetConstProp {
            prop_id: pid as u16,
            const_idx: c,
        });
        Ok(())
    }

    pub(super) fn compile_expr_fn(
        &mut self,
        prefix: &str,
        expr: &Expr,
        env: &ComposeEnv,
        expected_ty: ExprTy,
        event_param: Option<String>,
    ) -> Result<u16, CompileError> {
        self.compile_typed_expr_fn(prefix, expr, env, expected_ty, event_param)
            .map(|(index, _)| index)
    }

    fn compile_event_expr_fn(
        &mut self,
        prefix: &str,
        expr: &Expr,
        env: &ComposeEnv,
        event_param: Option<String>,
        event_id: Option<EventId>,
        raw_event_id: u16,
    ) -> Result<u16, CompileError> {
        let name = self.next_synth_name(prefix);
        let event_payload = match event_id {
            Some(_) => None,
            None => self
                .custom_event_payload(raw_event_id)?
                .map(|(_, payload)| payload),
        };
        let mut fc = FnCompiler::new(self, None, false, ExprTy::Unit);
        fc.compose_env = Some(env.clone());
        fc.event_param = event_param;
        fc.named_event = event_id;
        fc.event_payload = event_payload;
        let _ = fc.compile_expr(expr)?;
        fc.emit(Inst::op(Op::Return));
        let locals = fc.local_count();
        let code = fc.finish();
        Ok(self.add_function_checked(&name, FunctionFlags::EFFECT, 0, locals, 32, code))
    }

    pub(super) fn compile_typed_expr_fn(
        &mut self,
        prefix: &str,
        expr: &Expr,
        env: &ComposeEnv,
        expected_ty: ExprTy,
        event_param: Option<String>,
    ) -> Result<(u16, ExprTy), CompileError> {
        let name = self.next_synth_name(prefix);
        let mut fc = FnCompiler::new(self, None, false, expected_ty);
        fc.compose_env = Some(env.clone());
        fc.event_param = event_param;
        let ty = fc.compile_expr(expr)?;
        if expected_ty == ExprTy::Transition && !matches!(ty, ExprTy::Transition | ExprTy::Unknown)
        {
            return Err(super::const_eval::invalid_transition());
        }
        if expected_ty == ExprTy::Dimension && ty == ExprTy::Fixed {
            fc.emit(Inst::op(Op::MakeDimensionPx));
        } else if expected_ty == ExprTy::Dimension && ty == ExprTy::I32 {
            fc.emit(Inst::op(Op::FixedFromInt));
            fc.emit(Inst::op(Op::MakeDimensionPx));
        } else if expected_ty == ExprTy::Fixed && ty == ExprTy::I32 {
            fc.emit(Inst::op(Op::FixedFromInt));
        }
        if expected_ty == ExprTy::Unit {
            fc.emit(Inst::op(Op::Return));
        } else {
            fc.emit(Inst::op(Op::ReturnVal));
        }
        let locals = fc.local_count();
        let code = fc.finish();
        Ok((
            self.add_function_checked(&name, FunctionFlags::EFFECT, 0, locals, 32, code),
            ty,
        ))
    }

    pub(super) fn compile_responsive_fn(
        &mut self,
        prefix: &str,
        value: &miril::layout::LayoutValue,
        env: &ComposeEnv,
        expected_ty: ExprTy,
    ) -> Result<u16, CompileError> {
        let name = self.next_synth_name(prefix);
        let mut rewritten = value.clone();
        let mut replacements = Vec::with_capacity(value.dependencies.len());
        let mut dep_keys = Vec::with_capacity(value.dependencies.len());
        for (idx, dep) in value.dependencies.iter().enumerate() {
            let ident_name = format!("__mirui_layout_dep_{idx}");
            let ident = syn::Ident::new(&ident_name, dep.span);
            replacements.push((dep.binding_key(), ident));
            dep_keys.push((ident_name, idx as u8));
        }
        rewritten
            .rewrite_body(&replacements)
            .map_err(|e| CompileError::Unsupported {
                detail: e.to_string(),
            })?;
        let mut fc = FnCompiler::new(self, None, false, expected_ty);
        fc.compose_env = Some(env.clone());
        fc.layout_dep_keys = dep_keys;
        let ty = fc.compile_block_value(&rewritten.body)?;
        if expected_ty == ExprTy::Dimension && ty == ExprTy::Fixed {
            fc.emit(Inst::op(Op::MakeDimensionPx));
        } else if expected_ty == ExprTy::Dimension && ty == ExprTy::I32 {
            fc.emit(Inst::op(Op::FixedFromInt));
            fc.emit(Inst::op(Op::MakeDimensionPx));
        } else {
            fc.coerce_top_to(ty, expected_ty);
        }
        fc.emit(Inst::op(Op::ReturnVal));
        let locals = fc.local_count();
        let code = fc.finish();
        Ok(self.add_function_checked(&name, FunctionFlags::EFFECT, 0, locals, 32, code))
    }

    fn lower_event_handler(
        &mut self,
        ev: &EventHandlerIr,
        widget: &str,
        ext_widget: Option<&'static ExtensionWidgetDesc>,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        if let Some(qual) = &ev.qualifier {
            let q = qual.to_string();
            let allowed = q == "TextEditing"
                || (mirui_schema::widget::widget_by_name(&q).is_some()
                    && !RESERVED_LAYOUT_NAMES.contains(&q.as_str()))
                // `on Ping::EVENT`: a user event's key, as native code writes it.
                || ev.name == "EVENT";
            if !allowed {
                return Err(CompileError::Unsupported {
                    detail: format!(
                        "unsupported event qualifier `{q}::{}` in dynamic modules",
                        ev.name
                    ),
                });
            }
        }
        let qualifier = ev.qualifier.as_ref().map(ToString::to_string);
        let text_editing = qualifier.as_deref() == Some("TextEditing");
        let unresolved = match ev.event_id {
            Some(EventId::TextChanged | EventId::Submitted) => !text_editing,
            Some(EventId::SelectionChanged) => {
                text_editing
                    || (qualifier.is_none() && !host_has_event(widget, EventId::SelectionChanged))
            }
            _ => false,
        };
        if unresolved {
            return Err(CompileError::Unsupported {
                detail: match ev.event_id {
                    Some(EventId::SelectionChanged) if text_editing => {
                        "`TextEditing::SelectionChanged` is not supported in dynamic modules".into()
                    }
                    Some(EventId::SelectionChanged) => {
                        "`SelectionChanged` without a qualifier belongs to `TabBar`".into()
                    }
                    _ => format!("write `on TextEditing::{}`", ev.name),
                },
            });
        }
        if let Some(eid) = ev.event_id
            && ext_widget.is_none()
        {
            let host = qualifier.as_deref().unwrap_or(widget);
            if !host_has_event(host, eid) {
                return Err(CompileError::Unsupported {
                    detail: format!("`{host}` has no event `{}`", ev.name),
                });
            }
        }
        let event_id_raw = if let Some(eid) = ev.event_id {
            if eid == EventId::CreateCell {
                if !ev.options.is_empty() {
                    return Err(CompileError::Unsupported {
                        detail: "`CreateCell` does not accept event options".into(),
                    });
                }
                let fn_idx = self.compile_construction_handler("create_cell", &ev.callback, env)?;
                ops.push(BlueprintOp::BindCreateCell { fn_idx });
                return Ok(());
            }
            if eid == EventId::CreatePage {
                if !ev.options.is_empty() {
                    return Err(CompileError::Unsupported {
                        detail: "`CreatePage` does not accept event options".into(),
                    });
                }
                let fn_idx = self.compile_construction_handler("create_page", &ev.callback, env)?;
                ops.push(BlueprintOp::BindEvent {
                    event_id: EventId::CreatePage as u16,
                    fn_idx,
                    captures: None,
                });
                return Ok(());
            }
            if !ev.options.is_empty() {
                if eid == EventId::Tap && ev.options.len() == 1 {
                    let count = self
                        .eval_const_expr(&ev.options[0])
                        .ok()
                        .and_then(|c| match c {
                            ConstValue::Scalar(v, _) => v.as_i32().ok(),
                            _ => None,
                        });
                    match count {
                        Some(1) => EventId::SingleTap as u16,
                        Some(2) => EventId::DoubleTap as u16,
                        _ => {
                            return Err(CompileError::Unsupported {
                                detail: "only `Tap(1)` and `Tap(2)` options are supported in dynamic modules".into(),
                            });
                        }
                    }
                } else {
                    return Err(CompileError::Unsupported {
                        detail: format!(
                            "event options on `{}` are not supported in dynamic modules",
                            ev.name
                        ),
                    });
                }
            } else {
                eid as u16
            }
        } else if let Some(ext) = ext_widget
            && let Some((ext_ev_id, _)) = Self::find_ext_event(ext, &ev.name.to_string())
        {
            if !ev.options.is_empty() {
                return Err(CompileError::Unsupported {
                    detail: format!(
                        "event options on extension event `{}` are not supported",
                        ev.name
                    ),
                });
            }
            ext_ev_id
        } else if ev.name == "EVENT"
            && let Some(event) = &qualifier
            && let Some(id) = self.custom_event_bind_id(None, event)?
        {
            if !ev.options.is_empty() {
                return Err(CompileError::Unsupported {
                    detail: format!("event `{}` takes no options", ev.name),
                });
            }
            id
        } else {
            return Err(CompileError::Unsupported {
                detail: format!("unknown event `{}`", ev.name),
            });
        };
        if let Some((name, call)) = super::ecs::named_factory(&ev.callback, "callback") {
            let key = super::ecs::qualify_local(&env.module_path, &name);
            let (prefix, event) = self
                .events
                .get(&key)
                .cloned()
                .ok_or(CompileError::UndefinedSymbol { name: key })?;
            let params = super::ecs::installation_params(&event.params);
            if params.clone().count() != call.args.len() || call.args.len() > 4 {
                return Err(CompileError::Unsupported {
                    detail: "wrong number of named event arguments (maximum four)".into(),
                });
            }
            let fn_idx = self.compile_named_event(&prefix, &event, event_id_raw)?;
            let mut functions = [0; 4];
            for ((arg, param), index) in call.args.iter().zip(params).zip(&mut functions) {
                let name = self.next_synth_name("event_capture");
                let mut fc = FnCompiler::new(self, None, false, ExprTy::Unknown);
                fc.module_path = env.module_path.clone();
                fc.compose_env = Some(env.clone());
                fc.compile_installation_arg(arg, param)?;
                fc.emit(Inst::op(Op::ReturnVal));
                let locals = fc.local_count();
                let code = fc.finish();
                *index = self.add_function_checked(&name, FunctionFlags::NONE, 0, locals, 32, code);
            }
            ops.push(BlueprintOp::BindEvent {
                event_id: event_id_raw,
                fn_idx,
                captures: Some(EventCaptures::new(
                    event
                        .params
                        .iter()
                        .any(|param| matches!(param.kind, ComposeParamKind::Commands)),
                    call.args.len() as u8,
                    functions,
                )),
            });
            return Ok(());
        }
        let (event_param, body_expr) = match &ev.callback {
            Expr::Closure(ExprClosure { inputs, body, .. }) => {
                let param = inputs.first().and_then(|pat| match pat {
                    Pat::Ident(pi) => Some(pi.ident.to_string()),
                    _ => None,
                });
                (param, body.as_ref())
            }
            other => (None, other),
        };
        let fn_idx = self.compile_event_expr_fn(
            &ev.name.to_string(),
            body_expr,
            env,
            event_param,
            EventId::from_u16(event_id_raw),
            event_id_raw,
        )?;
        ops.push(BlueprintOp::BindEvent {
            event_id: event_id_raw,
            fn_idx,
            captures: None,
        });
        Ok(())
    }

    pub(super) fn compile_construction_handler(
        &mut self,
        prefix: &str,
        callback: &Expr,
        env: &ComposeEnv,
    ) -> Result<u16, CompileError> {
        let (event_param, body_expr) = match callback {
            Expr::Closure(ExprClosure { inputs, body, .. }) => {
                let param = inputs.first().and_then(|pat| match pat {
                    Pat::Ident(pi) => Some(pi.ident.to_string()),
                    _ => None,
                });
                (param, body.as_ref())
            }
            other => (None, other),
        };
        // The handler mounts its `ui!` tree; nothing else in it would run.
        let only_ui = match body_expr {
            Expr::Macro(m) => m.mac.path.is_ident("ui"),
            Expr::Block(block) => {
                // `let _ = event;` only marks the payload as unused.
                let statements = block.block.stmts.iter().filter(|stmt| !is_discard(stmt));
                if let Some(other) = statements.clone().find(|stmt| !is_ui_stmt(stmt)) {
                    return Err(dropped_statement(&format!("`on {prefix}` handler"), other));
                }
                statements.count() == 1
            }
            _ => false,
        };
        if !only_ui {
            return Err(CompileError::Unsupported {
                detail: format!(
                    "`on {prefix}` handler must be a single `ui! {{ ... }}` block; help: choose \
                     between layouts inside it with `if` or `match` nodes"
                ),
            }
            .at(body_expr.span(), &env.module_path));
        }
        let ui_tree =
            find_ui_macro_in_expr(body_expr)?.ok_or_else(|| CompileError::Unsupported {
                detail: format!("`on {prefix}` handler must contain a `ui! {{ ... }}` block"),
            })?;
        let mut sub_env = env.clone();
        let mut code = Vec::new();
        let mut fwd_count = env.plain_params.len();
        let mut locals: u8 = 1;
        // Preserve existing compose_args in locals 1..=fwd_count if we also forward an event arg
        if let Some(ev_name) = event_param {
            if fwd_count >= 8 {
                return Err(CompileError::Unsupported {
                    detail: "construction handler exceeds 8 compose argument slots".into(),
                });
            }
            for i in 0..fwd_count {
                code.push(Inst::new(Op::LoadComposeArg, i as u8, 0));
                code.push(Inst::new(Op::StoreLocal, (1 + i) as u8, 0));
            }
            let ev_local = (1 + fwd_count) as u8;
            code.push(Inst::new(Op::LoadEventField, 0, 0));
            code.push(Inst::new(Op::StoreLocal, ev_local, 0));
            let payload = if prefix == "create_page" {
                ExprTy::PageEvent
            } else {
                ExprTy::CellEvent
            };
            sub_env.plain_params.push((ev_name, payload));
            fwd_count += 1;
            locals = (1 + fwd_count) as u8;
        }
        let mut cell_ops = Vec::new();
        self.lower_ui_nodes(&ui_tree.nodes, &sub_env, &mut cell_ops)?;
        cell_ops.push(BlueprintOp::End);
        let bp_idx = self.add_blueprint_checked(cell_ops);
        let name = self.next_synth_name(prefix);
        let mount_aux = if locals > 1 { fwd_count as u8 } else { 0 };
        code.push(Inst::new(Op::LoadLocal, 0, 0));
        code.push(Inst::new(Op::MountBlueprint, mount_aux, bp_idx));
        code.push(Inst::op(Op::ReturnVal));
        Ok(self.add_function_checked(&name, FunctionFlags::NONE, 1, locals, 8, code))
    }
}

/// `let _ = name;`, which has no effect.
fn is_discard(stmt: &Stmt) -> bool {
    matches!(stmt, Stmt::Local(local)
    if matches!(local.pat, Pat::Wild(_))
        && local.init.as_ref().is_some_and(|init| {
            init.diverge.is_none() && matches!(init.expr.as_ref(), Expr::Path(_))
        }))
}

fn is_ui_stmt(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Macro(m) => m.mac.path.is_ident("ui"),
        Stmt::Expr(Expr::Macro(m), _) => m.mac.path.is_ident("ui"),
        Stmt::Expr(Expr::Block(block), None) => {
            let mut statements = block.block.stmts.iter().filter(|stmt| !is_discard(stmt));
            statements.clone().count() == 1 && statements.all(is_ui_stmt)
        }
        _ => false,
    }
}

/// A statement the blueprint lowering would not run.
fn dropped_statement(place: &str, stmt: &Stmt) -> CompileError {
    CompileError::Unsupported {
        detail: format!(
            "statement `{}` in a {place} would not run in a dynamic module; help: move the work \
             into a model method or event handler, or compute the value in a `let` before \
             `ui!` in a `#[compose]` function",
            quote::quote!(#stmt)
        ),
    }
    .at(stmt.span(), "")
}

pub(super) fn find_ui_macro_in_block(block: &Block) -> Result<Option<UiTreeIr>, CompileError> {
    for stmt in &block.stmts {
        match stmt {
            Stmt::Macro(m) if m.mac.path.is_ident("ui") => {
                let tree = parse_ui(m.mac.tokens.clone()).map_err(ui_parse_error)?;
                return Ok(Some(tree));
            }
            Stmt::Expr(expr, _) => {
                if let Some(tree) = find_ui_macro_in_expr(expr)? {
                    return Ok(Some(tree));
                }
            }
            _ => {}
        }
    }
    Ok(None)
}

pub(super) fn find_ui_macro_in_expr(expr: &Expr) -> Result<Option<UiTreeIr>, CompileError> {
    match expr {
        Expr::Macro(m) if m.mac.path.is_ident("ui") => {
            let tree = parse_ui(m.mac.tokens.clone()).map_err(ui_parse_error)?;
            Ok(Some(tree))
        }
        Expr::Block(b) => find_ui_macro_in_block(&b.block),
        _ => Ok(None),
    }
}

fn ui_parse_error(error: syn::Error) -> CompileError {
    CompileError::Parse {
        file: "ui!".into(),
        message: error.to_string(),
    }
    .at(error.span(), "")
}

fn transform_channel(expr: &Expr, axis: usize, uniform: bool) -> Result<Expr, CompileError> {
    let transform = |expr: &Expr| transform_channel(expr, axis, uniform);
    match unwrap_expr_wrappers(expr) {
        Expr::Tuple(pair) if pair.elems.len() == 2 => Ok(pair.elems[axis].clone()),
        Expr::If(branch) => {
            let mut branch = branch.clone();
            transform_block_tail(&mut branch.then_branch, transform)?;
            if let Some((_, other)) = &mut branch.else_branch {
                **other = transform(other)?;
            }
            Ok(Expr::If(branch))
        }
        Expr::Block(block) => {
            let mut block = block.clone();
            transform_block_tail(&mut block.block, transform)?;
            Ok(Expr::Block(block))
        }
        Expr::Match(matched) => {
            let mut matched = matched.clone();
            for arm in &mut matched.arms {
                *arm.body = transform(&arm.body)?;
            }
            Ok(Expr::Match(matched))
        }
        _ if uniform => Ok(expr.clone()),
        _ => Err(CompileError::Unsupported {
            detail: "`translate` requires a two-element tuple".into(),
        }),
    }
}

fn transform_block_tail(
    block: &mut Block,
    transform: impl FnOnce(&Expr) -> Result<Expr, CompileError>,
) -> Result<(), CompileError> {
    let Some(Stmt::Expr(expr, None)) = block.stmts.last_mut() else {
        return Err(CompileError::Unsupported {
            detail: "transform binding requires a value".into(),
        });
    };
    *expr = transform(expr)?;
    Ok(())
}

fn unsupported_style_value(name: &str, expr: &Expr) -> CompileError {
    CompileError::Unsupported {
        detail: format!(
            "unsupported or non-constant value `{}` for `{name}`",
            quote::quote!(#expr)
        ),
    }
}

fn nonconstant_class_field(name: &str) -> CompileError {
    CompileError::Unsupported {
        detail: format!("unsupported or non-constant style class field `{name}`"),
    }
}

/// Whether native `on Event` resolves on `host`: input events are selectors on
/// every component, the others are declared by one widget type.
fn host_has_event(host: &str, event: EventId) -> bool {
    event_by_id(event).is_some_and(|desc| desc.applies_to_host(host))
}

/// The first reactive `walk` that no widget separates from `nodes`.
fn first_direct_reactive_walk(nodes: &[UiNodeIr]) -> Option<&miril::ui::WalkNodeIr> {
    nodes.iter().find_map(|node| match node {
        UiNodeIr::Walk(walk) if walk.reactive => Some(walk.as_ref()),
        UiNodeIr::Walk(walk) => first_direct_reactive_walk(&walk.body),
        UiNodeIr::If(branch) => branch
            .branches
            .iter()
            .find_map(|arm| first_direct_reactive_walk(&arm.body)),
        UiNodeIr::Match(branch) => branch
            .arms
            .iter()
            .find_map(|arm| first_direct_reactive_walk(&arm.body)),
        UiNodeIr::Niche(slot) => first_direct_reactive_walk(&slot.body),
        UiNodeIr::Widget(_) | UiNodeIr::Compose(_) | UiNodeIr::CodeBlock(_) => None,
    })
}

/// What a branch function returns for a shown and a hidden branch: booleans for
/// a visibility binding, `1` and `0` for a branch counted as a walk.
fn branch_results(count: bool) -> (Inst, Inst) {
    if count {
        (
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::PushSmallI32, 0, 0),
        )
    } else {
        (Inst::op(Op::PushTrue), Inst::op(Op::PushFalse))
    }
}

/// Whether branches lowered into `ops` can mount as walks: a walk needs an
/// open widget to fill, and no reactive walk may sit directly in a branch.
fn can_mount_once<'a>(
    env: &ComposeEnv,
    ops: &[BlueprintOp],
    mut bodies: impl Iterator<Item = &'a [UiNodeIr]>,
) -> bool {
    let mut depth = 0i32;
    for op in ops {
        match op {
            BlueprintOp::SpawnWidget { .. } => depth += 1,
            BlueprintOp::PopWidget => depth -= 1,
            _ => {}
        }
    }
    depth > 0
        && env.plain_params.len() < 8
        && bodies.all(|body| first_direct_reactive_walk(body).is_none())
}

/// Whether an attribute gives a widget text.
fn holds_text(class: &Class<'_>) -> bool {
    match class {
        Class::PrimaryText | Class::Paragraph | Class::ParagraphPart(_) => true,
        Class::Capacity { preedit } => !preedit,
        Class::Bound(prop) => prop.id == PropId::TextContent,
        _ => false,
    }
}
