//! UI blueprint, compose, timer, widget, style, and event handler lowering.

use miril::compose::{ComposeFnIr, ComposeParamKind};
use miril::style::{StyleEntryIr, StyleIr, TransformStyleEntry};
use miril::ui::{
    ComposeArgIr, EventHandlerIr, UiNodeIr, UiTreeIr, WidgetAttrIr, WidgetNodeIr, parse_ui,
};
use mirui::types::Fixed;
use mirui_schema::event::EventId;
use mirui_schema::extension::ExtensionWidgetDesc;
use mirui_schema::layout::{AlignItems, FlexWrap, JustifyContent, Position};
use mirui_schema::prop::{PropId, PropValueKind};
use mirui_schema::widget::{RESERVED_LAYOUT_NAMES, WidgetId};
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
                _ => {}
            }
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
                        self.lower_reactive_walk(walk, env, ops)?;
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

    pub(super) fn lower_reactive_walk(
        &mut self,
        walk: &miril::ui::WalkNodeIr,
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
        let count_fn_idx =
            self.compile_expr_fn("walk_count", &count_expr, env, ExprTy::I32, None)?;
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

        // Lower each reactive branch with its own retained visibility binding.
        for (idx, branch) in if_node.branches.iter().enumerate() {
            if branch.body.is_empty() {
                continue;
            }
            let vis_fn = self.compile_if_branch_visible_fn(&if_node.branches, idx, env)?;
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
        for (idx, arm) in m.arms.iter().enumerate() {
            if arm.body.is_empty() {
                continue;
            }
            let vis_fn = self.compile_match_arm_visible_fn(m, idx, env)?;
            self.lower_conditional_branch(&arm.body, vis_fn, env, ops)?;
        }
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
    ) -> Result<u16, CompileError> {
        let name = self.next_synth_name(&format!("if_vis_{target_idx}"));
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
            fc.emit(Inst::op(Op::ReturnVal));
        } else {
            fc.emit(Inst::op(Op::PushTrue));
            fc.emit(Inst::op(Op::ReturnVal));
        }
        let false_pc = fc.code.len();
        for j in false_jumps {
            fc.patch_jump(j, false_pc);
        }
        fc.emit(Inst::op(Op::PushFalse));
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
    ) -> Result<u16, CompileError> {
        let name = self.next_synth_name(&format!("match_vis_{target_idx}"));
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
                fc.emit(Inst::op(Op::PushTrue));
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
        fc.emit(Inst::op(Op::PushFalse));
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
        self.check_widget_attrs(node, builtin_wid, &env.module_path)?;
        ops.push(BlueprintOp::SpawnWidget {
            widget_id: widget_id_raw,
        });

        // 1. Named ID (`id: "name"` or `id: id(name)`)
        if let Some(id_expr) = &node.id {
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

        let has_attr = |wanted: &[&str]| {
            node.attrs
                .iter()
                .any(|attr| wanted.contains(&attrs::attr_name(attr)))
        };
        // A static `border_color` without any width implies a 1px border that a
        // preset width replaces.
        if node.attrs.iter().any(|attr| {
            matches!(attr, WidgetAttrIr::StyleField { attr_name, .. } if attr_name == "border_color")
        }) && !has_attr(&["border_width", "border"])
        {
            let const_idx = self.builder.add_const(Val::fixed(Fixed::ONE));
            ops.push(BlueprintOp::SetConstProp {
                prop_id: PropId::BorderWidth as u16,
                const_idx,
            });
        }

        // 2. Style preset expansion (`style: CARD`)
        if let Some(preset_attr) = &node.style_preset {
            self.lower_widget_preset(builtin_wid, &preset_attr.expr, env, ops)
                .map_err(|error| error.at(preset_attr.expr.span(), &env.module_path))?;
        }

        self.lower_transitions(&node.transitions, Some(env), ops)?;
        self.lower_presence(node.enter.as_ref(), node.exit.as_ref(), true, ops)?;

        // 2b. Style classes (`class: "btn primary"`, `class: ["a", "b"]`, or `class: ${ ... }`)
        if let Some(classes_attr) = &node.classes {
            let mask = self.explicit_style_mask(node, env);
            if mask != 0 {
                ops.push(BlueprintOp::SetStyleExplicit { mask });
            }
            if classes_attr.reactive {
                let fn_idx =
                    self.compile_expr_fn("class", &classes_attr.expr, env, ExprTy::Str, None)?;
                ops.push(BlueprintOp::BindReactiveProp {
                    prop_id: PropId::Class as u16,
                    fn_idx,
                });
            } else {
                let raw = self
                    .eval_class_list_str(&classes_attr.expr, env)
                    .ok_or_else(|| {
                        CompileError::Unsupported {
                            detail:
                                "`class:` requires constant names; use `${...}` for a runtime value"
                                    .into(),
                        }
                        .at(classes_attr.expr.span(), &env.module_path)
                    })?;
                let sidx = self.builder.add_str(&raw);
                let c = self.builder.add_const(Val::const_str(sidx));
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: PropId::Class as u16,
                    const_idx: c,
                });
            }
        }

        // 3. Scan explicit capacities first for bounded text
        let capacity = self.widget_capacity(node, env, false)?;
        let preedit_capacity = self.widget_capacity(node, env, true)?;
        let is_text_input = builtin_wid == Some(WidgetId::TextInput);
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
            && !node
                .attrs
                .iter()
                .any(|attr| attrs::attr_name(attr) == "text")
        {
            let str_idx = self.builder.add_str("");
            ops.push(BlueprintOp::SetStaticText {
                str_idx,
                capacity: text_capacity,
            });
        }

        // 4. Widget attributes (ensure Slider `min`/`max` and TabBar `count`
        //    are applied before `value`/`selected` so initial values aren't
        //    clamped against default bounds).
        let mut attr_order: Vec<usize> = (0..node.attrs.len()).collect();
        attr_order.sort_by_key(|&idx| match &node.attrs[idx] {
            WidgetAttrIr::ComponentField { name, .. }
                if matches!(
                    (builtin_wid, name.as_str()),
                    (Some(WidgetId::Slider), "min" | "max") | (Some(WidgetId::TabBar), "count")
                ) =>
            {
                0u8
            }
            _ => 1u8,
        });
        for attr in attr_order.into_iter().map(|idx| &node.attrs[idx]) {
            let span = attrs::attr_span(attr);
            let mut lower_attr = || -> Result<(), CompileError> {
                match attr {
                    _ if is_text_input && matches!(attrs::attr_name(attr), "text" | "value") => {
                        return Err(CompileError::Unsupported {
                            detail: format!(
                                "`TextInput` has no `{}` attribute; share a document with `[TextEditing::new(..)]`",
                                attrs::attr_name(attr)
                            ),
                        });
                    }
                    WidgetAttrIr::Capacity(_) | WidgetAttrIr::PreeditCapacity(_) => {}
                    WidgetAttrIr::PrimaryText { expr, reactive } => {
                        if !*reactive && let Some(i18n_key) = extract_localized_key(expr) {
                            let str_idx = self.builder.add_str(&i18n_key);
                            ops.push(BlueprintOp::SetLocalizedText { str_idx });
                        } else if !*reactive && let Some(s) = self.try_eval_str(expr, env) {
                            let str_idx = self.builder.add_str(&s);
                            ops.push(BlueprintOp::SetStaticText {
                                str_idx,
                                capacity: text_capacity,
                            });
                        } else {
                            let fn_idx =
                                self.compile_expr_fn("text", expr, env, ExprTy::Str, None)?;
                            let cap = if text_capacity > 0 { text_capacity } else { 64 };
                            ops.push(BlueprintOp::BindReactiveText {
                                fn_idx,
                                capacity: cap,
                            });
                        }
                    }
                    WidgetAttrIr::Gap(expr) => {
                        if let Ok(ConstValue::Scalar(v, ExprTy::I32)) =
                            self.eval_const_with_env(expr, env)
                            && let Ok(gap_px) = i16::try_from(v.as_i32().unwrap_or(0))
                        {
                            ops.push(BlueprintOp::SetGapPx { gap_px });
                        } else {
                            for name in ["row_gap", "column_gap"] {
                                self.lower_widget_style_value(&node_name, name, expr, env, ops)?;
                            }
                        }
                    }
                    WidgetAttrIr::FrameSingle(expr) => {
                        for name in ["width", "height"] {
                            self.lower_widget_style_value(&node_name, name, expr, env, ops)?;
                        }
                    }
                    WidgetAttrIr::FramePair(w_expr, h_expr) => {
                        self.lower_widget_style_value(&node_name, "width", w_expr, env, ops)?;
                        self.lower_widget_style_value(&node_name, "height", h_expr, env, ops)?;
                    }
                    WidgetAttrIr::Border(color_expr, width_expr) => {
                        self.lower_widget_style_value(
                            &node_name,
                            "border_color",
                            color_expr,
                            env,
                            ops,
                        )?;
                        self.lower_widget_style_value(
                            &node_name,
                            "border_width",
                            width_expr,
                            env,
                            ops,
                        )?;
                    }
                    WidgetAttrIr::StyleField {
                        attr_name, expr, ..
                    } => {
                        // Paragraph overrides are merged into one value after this loop.
                        if !attrs::is_paragraph_attr(attr_name)
                            || !attrs::has_paragraph_override(node)
                        {
                            self.lower_widget_style_value(&node_name, attr_name, expr, env, ops)?;
                        }
                    }
                    WidgetAttrIr::ComponentField {
                        name,
                        expr,
                        reactive,
                    } => {
                        if !miril::anim::transform_fields(name).is_empty()
                            && !ext_widget
                                .is_some_and(|ext| Self::find_ext_prop(ext, name).is_some())
                        {
                            self.lower_transform_attr(name, expr, *reactive, env, ops)?;
                            return Ok(());
                        }
                        // `ui!` assigns a bare float literal to the field without `Into`.
                        if !*reactive
                            && !mirui_schema::widget::is_component_style_field(&node_name, name)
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
                        let prop_id = match (builtin_wid, name.as_str()) {
                            (Some(WidgetId::Image), "src") => Some(PropId::ImageSource),
                            (Some(WidgetId::Icon), "path") => Some(PropId::IconPath),
                            (Some(WidgetId::Image), "composite") => {
                                Some(PropId::ImageCompositeMode)
                            }
                            (Some(WidgetId::Image | WidgetId::Icon), "color") => {
                                Some(PropId::TextColor)
                            }
                            (Some(WidgetId::Slider), "value") => Some(PropId::SliderValue),
                            (Some(WidgetId::Slider), "min") => Some(PropId::SliderMin),
                            (Some(WidgetId::Slider), "max") => Some(PropId::SliderMax),
                            (Some(WidgetId::Slider), "track_color") => {
                                Some(PropId::SliderTrackColor)
                            }
                            (Some(WidgetId::Slider), "fill_color") => Some(PropId::SliderFillColor),
                            (Some(WidgetId::Slider), "thumb_color") => {
                                Some(PropId::SliderThumbColor)
                            }
                            (Some(WidgetId::ProgressBar), "value") => Some(PropId::ProgressValue),
                            (Some(WidgetId::Switch), "on") => Some(PropId::SwitchOn),
                            (Some(WidgetId::Switch), "off_color") => Some(PropId::SwitchOffColor),
                            (Some(WidgetId::Switch), "on_color") => Some(PropId::SwitchOnColor),
                            (Some(WidgetId::Checkbox), "checked") => Some(PropId::CheckboxChecked),
                            (Some(WidgetId::Checkbox), "unchecked_color") => {
                                Some(PropId::CheckboxUncheckedColor)
                            }
                            (Some(WidgetId::Checkbox), "checked_color") => {
                                Some(PropId::CheckboxCheckedColor)
                            }
                            (Some(WidgetId::TabBar), "count") => Some(PropId::TabBarCount),
                            (Some(WidgetId::TabBar), "selected") => Some(PropId::TabBarSelected),
                            (Some(WidgetId::TabBar), "indicator_color") => {
                                Some(PropId::TabBarIndicatorColor)
                            }
                            (Some(WidgetId::TabBar), "indicator_height") => {
                                Some(PropId::TabBarIndicatorHeight)
                            }
                            (Some(WidgetId::LazyList), "items") => Some(PropId::LazyListItems),
                            (Some(WidgetId::LazyList), "item_extent") => {
                                Some(PropId::LazyListExtent)
                            }
                            (Some(WidgetId::PageView), "page") => Some(PropId::Page),
                            (
                                Some(WidgetId::PageView | WidgetId::NavigationStack),
                                "transition",
                            ) => Some(PropId::PageTransition),
                            (Some(WidgetId::Text | WidgetId::Button), "paragraph") => {
                                Some(PropId::Paragraph)
                            }
                            (Some(WidgetId::MirrorOf), "source") => Some(PropId::MirrorSource),
                            (Some(WidgetId::MirrorOf), "fade") => Some(PropId::MirrorFade),
                            _ => None,
                        };
                        if *reactive
                            && name == "color"
                            && matches!(builtin_wid, Some(WidgetId::Image | WidgetId::Icon))
                        {
                            return Err(CompileError::Unsupported {
                                detail: format!(
                                    "`{node_name}` has no reactive `color`; select the widget with `if`"
                                ),
                            });
                        }
                        if let Some(pid) = prop_id {
                            if *reactive {
                                let expected = expected_ty_for_prop(pid);
                                let fn_idx =
                                    self.compile_expr_fn(name, expr, env, expected, None)?;
                                ops.push(BlueprintOp::BindReactiveProp {
                                    prop_id: pid as u16,
                                    fn_idx,
                                });
                            } else if pid == PropId::Paragraph {
                                let token = if let Some(s) = self.try_eval_str(expr, env) {
                                    s
                                } else if let Some(spec) =
                                    self.extract_paragraph_style_spec(expr)?
                                {
                                    spec
                                } else {
                                    return Err(CompileError::Unsupported {
                                        detail:
                                            "unsupported `paragraph` expression in dynamic module"
                                                .into(),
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
                                } else if let Some(spec) =
                                    self.extract_page_transition_spec(expr)?
                                {
                                    spec
                                } else {
                                    return Err(CompileError::Unsupported {
                                        detail:
                                            "unsupported `transition` expression in dynamic module"
                                                .into(),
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
                            } else if let Ok(ConstValue::Scalar(val, _)) =
                                self.eval_const_expr(expr)
                            {
                                let val = coerce_const_for_prop(pid, val);
                                let c = self.builder.add_const(val);
                                ops.push(BlueprintOp::SetConstProp {
                                    prop_id: pid as u16,
                                    const_idx: c,
                                });
                            } else {
                                let expected = expected_ty_for_prop(pid);
                                let fn_idx =
                                    self.compile_expr_fn(name, expr, env, expected, None)?;
                                ops.push(BlueprintOp::BindReactiveProp {
                                    prop_id: pid as u16,
                                    fn_idx,
                                });
                            }
                        } else if let Some(ext) = ext_widget
                            && let Some((ext_prop_id, pdesc)) = Self::find_ext_prop(ext, name)
                        {
                            if *reactive {
                                let expected = expected_ty_for_value_kind(pdesc.value_kind);
                                let fn_idx =
                                    self.compile_expr_fn(name, expr, env, expected, None)?;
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
                            } else if let Ok(ConstValue::Scalar(val, _)) =
                                self.eval_const_with_env(expr, env)
                            {
                                let val = coerce_const_for_value_kind(pdesc.value_kind, val);
                                let c = self.builder.add_const(val);
                                ops.push(BlueprintOp::SetConstProp {
                                    prop_id: ext_prop_id,
                                    const_idx: c,
                                });
                            } else {
                                let expected = expected_ty_for_value_kind(pdesc.value_kind);
                                let fn_idx =
                                    self.compile_expr_fn(name, expr, env, expected, None)?;
                                ops.push(BlueprintOp::BindReactiveProp {
                                    prop_id: ext_prop_id,
                                    fn_idx,
                                });
                            }
                        } else {
                            return Err(CompileError::Unsupported {
                                detail: format!(
                                    "unsupported widget attribute `{name}` on `{}`",
                                    node.name
                                ),
                            });
                        }
                    }
                    WidgetAttrIr::ReactiveProp {
                        attr_name,
                        prop_id,
                        expr,
                        ..
                    } => {
                        let Some(pid) = prop_id else {
                            return Err(CompileError::Unsupported {
                                detail: format!(
                                    "unsupported reactive attribute `{attr_name}` on `{}`",
                                    node.name
                                ),
                            });
                        };
                        if *pid == PropId::TextContent {
                            let fn_idx =
                                self.compile_expr_fn(attr_name, expr, env, ExprTy::Str, None)?;
                            let cap = if text_capacity > 0 { text_capacity } else { 64 };
                            ops.push(BlueprintOp::BindReactiveText {
                                fn_idx,
                                capacity: cap,
                            });
                        } else {
                            let expected = expected_ty_for_prop(*pid);
                            let fn_idx =
                                self.compile_expr_fn(attr_name, expr, env, expected, None)?;
                            ops.push(BlueprintOp::BindReactiveProp {
                                prop_id: *pid as u16,
                                fn_idx,
                            });
                        }
                    }
                    WidgetAttrIr::ResponsiveProp {
                        attr_name,
                        prop_id,
                        value,
                        ..
                    } => {
                        let Some(pid) = prop_id else {
                            return Err(CompileError::Unsupported {
                                detail: format!(
                                    "unsupported responsive attribute `{attr_name}` on `{}`",
                                    node.name
                                ),
                            });
                        };
                        if value.dependencies.is_empty() {
                            return Err(CompileError::Unsupported {
                                detail: format!(
                                    "responsive attribute `{attr_name}` must reference at least one layout dependency"
                                ),
                            });
                        }
                        if value.dependencies.len() > 4 {
                            return Err(CompileError::Unsupported {
                                detail: format!(
                                    "responsive attribute `{attr_name}` has {} layout dependencies (maximum is 4)",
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
                        let expected = expected_ty_for_prop(*pid);
                        let fn_idx = self.compile_responsive_fn(attr_name, value, env, expected)?;
                        ops.push(BlueprintOp::BindResponsiveProp {
                            prop_id: *pid as u16,
                            fn_idx,
                            dep_count: dep_count as u8,
                            dep_axes,
                            dep_named_strs,
                        });
                    }
                }
                Ok(())
            };
            lower_attr().map_err(|error| error.at(span, &env.module_path))?;
        }

        self.lower_paragraph_overrides(node, builtin_wid, env, ops)?;
        // `left` / `top` without `position` places the widget absolutely.
        if has_attr(&["left", "top"]) && !has_attr(&["position"]) {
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
            self.lower_event_handler(ev, &node_name, builtin_wid, ext_widget, env, ops)
                .map_err(|error| error.at(ev.name.span(), &env.module_path))?;
        }

        // 7. Children
        children(self, ops)?;

        ops.push(BlueprintOp::PopWidget);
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
            let (name, values): (&str, &[&Expr]) = match entry {
                StyleEntryIr::Field {
                    attr_name, value, ..
                } => (attr_name, &[value]),
                StyleEntryIr::Gap { value } => ("gap", &[value]),
                StyleEntryIr::FrameSingle { value } => ("frame", &[value]),
                StyleEntryIr::FramePair { width, height } => ("frame", &[width, height]),
                StyleEntryIr::Border { .. } => ("border", &[]),
            };
            for value in values {
                attrs::reject_float_style(name, value, "")?;
            }
            match entry {
                StyleEntryIr::Field {
                    spec,
                    attr_name,
                    value,
                } => {
                    let _ = spec;
                    self.lower_static_style_attr(attr_name, value, &empty_env, ops)?;
                }
                StyleEntryIr::Gap { value } => {
                    if !class
                        && let Ok(ConstValue::Scalar(v, ExprTy::I32)) = self.eval_const_expr(value)
                        && let Ok(gap_px) = i16::try_from(v.as_i32().unwrap_or(0))
                    {
                        ops.push(BlueprintOp::SetGapPx { gap_px });
                    } else {
                        for name in ["row_gap", "column_gap"] {
                            self.lower_static_style_attr(name, value, &empty_env, ops)?;
                        }
                    }
                }
                StyleEntryIr::FrameSingle { value } => {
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
                    self.lower_static_style_attr("border_color", color, &empty_env, ops)?;
                    self.lower_static_style_attr("border_width", width, &empty_env, ops)?;
                }
            }
        }
        for (_, attr_name, value) in &style_ir.button {
            self.lower_static_style_attr(attr_name, value, &empty_env, ops)?;
        }
        if style_ir.implies_absolute_position {
            self.lower_class_field(
                mirui_schema::style::StyleFieldId::Position,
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
            self.lower_static_style_attr("paragraph", &merged, &empty_env, ops)?;
        }
        for transform in &style_ir.transforms {
            let (name, expr) = match transform {
                TransformStyleEntry::Field(name, expr) => (*name, expr),
                TransformStyleEntry::UniformScale(expr) => ("scale", expr),
            };
            if class && name == "origin" {
                return Err(nonconstant_class_field(name));
            }
            attrs::reject_float_style(name, expr, "")?;
            self.lower_transform_attr(name, expr, false, &empty_env, ops)?;
        }
        self.lower_transitions(&style_ir.transitions, None, ops)?;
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

    fn lower_transitions(
        &mut self,
        transitions: &[miril::anim::TransitionIr],
        env: Option<&ComposeEnv>,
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
            let prop = match field {
                "translate_x" => PropId::TranslateX,
                "translate_y" => PropId::TranslateY,
                "scale_x" => PropId::ScaleX,
                "scale_y" => PropId::ScaleY,
                "rotate_deg" => PropId::RotateDeg,
                "opacity" => PropId::Opacity,
                "origin" => PropId::Origin,
                _ => unreachable!(),
            };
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

    pub(super) fn lower_static_style_attr(
        &mut self,
        attr_name: &str,
        expr: &Expr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        match attr_name {
            "padding" => {
                let op = self
                    .padding_op(expr, env)
                    .ok_or_else(|| unsupported_style_value(attr_name, expr))?;
                ops.push(op);
                return Ok(());
            }
            "grow" => {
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
            "wrap" | "position" | "clip_children" | "shrink" | "pressed_text_color" => {
                use mirui_schema::style::StyleFieldId;
                let field = match attr_name {
                    "wrap" => StyleFieldId::Wrap,
                    "position" => StyleFieldId::Position,
                    "clip_children" => StyleFieldId::ClipChildren,
                    "shrink" => StyleFieldId::Shrink,
                    _ => StyleFieldId::PressedTextColor,
                };
                return self
                    .lower_class_field(field, expr, env, ops)
                    .map_err(|_| unsupported_style_value(attr_name, expr));
            }
            "font" | "font_stack" => {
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
            "paragraph" => {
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
            "transition" => {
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
                    prop_id: PropId::PageTransition as u16,
                    const_idx: c,
                });
                return Ok(());
            }
            "align" => {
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
            "justify" => {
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

        let prop_id = match attr_name {
            "direction" => Some(PropId::Direction),
            "bg_color" => Some(PropId::BackgroundColor),
            "text_color" => Some(PropId::TextColor),
            "border_color" => Some(PropId::BorderColor),
            "border_width" => Some(PropId::BorderWidth),
            "border_radius" => Some(PropId::BorderRadius),
            "normal_color" => Some(PropId::ButtonNormalColor),
            "pressed_color" => Some(PropId::ButtonPressedColor),
            "font_size" => Some(PropId::FontSize),
            "width" => Some(PropId::Width),
            "height" => Some(PropId::Height),
            "min_width" => Some(PropId::MinWidth),
            "min_height" => Some(PropId::MinHeight),
            "max_width" => Some(PropId::MaxWidth),
            "max_height" => Some(PropId::MaxHeight),
            "left" => Some(PropId::Left),
            "top" => Some(PropId::Top),
            "row_gap" => Some(PropId::RowGap),
            "column_gap" => Some(PropId::ColumnGap),
            _ => None,
        };
        let pid = prop_id.ok_or_else(|| CompileError::Unsupported {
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
    ) -> Result<u16, CompileError> {
        let name = self.next_synth_name(prefix);
        let mut fc = FnCompiler::new(self, None, false, ExprTy::Unit);
        fc.compose_env = Some(env.clone());
        fc.event_param = event_param;
        fc.named_event = event_id;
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
        builtin_wid: Option<WidgetId>,
        ext_widget: Option<&'static ExtensionWidgetDesc>,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        if let Some(qual) = &ev.qualifier {
            let q = qual.to_string();
            let allowed = q == "TextEditing"
                || (mirui_schema::widget::widget_by_name(&q).is_some()
                    && !RESERVED_LAYOUT_NAMES.contains(&q.as_str()));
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
                text_editing || (qualifier.is_none() && builtin_wid != Some(WidgetId::TabBar))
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
                        Some(1) => EventId::Tap as u16,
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
                captures: Some(EventCaptures {
                    deferred: event
                        .params
                        .iter()
                        .any(|param| matches!(param.kind, ComposeParamKind::Commands)),
                    count: call.args.len() as u8,
                    functions,
                }),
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
    use EventId as E;
    match event {
        E::Tap
        | E::DoubleTap
        | E::LongPress
        | E::Pinch
        | E::Rotate
        | E::DragStart
        | E::DragMove
        | E::DragEnd
        | E::DragCancel
        | E::Pressed
        | E::Released
        | E::PressCancelled
        | E::HoverChanged
        | E::FocusChanged
        | E::ScrollStarted
        | E::ScrollChanged
        | E::ScrollEnded
        | E::Key
        // Module-only: a module has no other way to hear the App lifecycle.
        | E::Started
        | E::Resumed
        | E::Suspended
        | E::Quitting => true,
        E::ValueChanged => matches!(host, "Slider" | "ProgressBar"),
        E::Toggled => matches!(host, "Checkbox" | "Switch"),
        E::DragStarted | E::DragEnded => host == "Slider",
        E::SelectionChanged => matches!(host, "TabBar" | "TextEditing"),
        E::TextChanged | E::Submitted => host == "TextEditing",
        E::CreateCell => host == "LazyList",
        E::CreatePage => matches!(host, "PageView" | "NavigationStack"),
    }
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
