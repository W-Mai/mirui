//! Scheduled system, timer, animation, and installer descriptor registration
//! for typed-pipeline functions.

use std::collections::BTreeMap;

use miril::compose::{ComposeParamIr, ComposeParamKind, QueryItemIr};
use miril::module::{TimerFnIr, TimerScheduleIr};
use mirui_schema::ecs::BuiltinCompId;
use mirvm::format::{
    CapabilityMask, FunctionFlags, INIT_MODEL_SLOT, Inst, Op, SystemDesc, TIMER_MODE_AFTER,
    TIMER_MODE_EVERY, TIMER_MODE_REPEAT, TIMER_MODE_UNTIL,
};
use mirvm::val::ValTag;
use syn::{Expr, Type};

use super::types::{ExprTy, fnv1a64, path_to_string, type_short_name};
use crate::error::CompileError;

pub(super) fn qualify_local(module: &str, name: &str) -> String {
    if let Some(name) = name.strip_prefix("crate::") {
        return name.into();
    }
    let mut module = module;
    let mut name = name.strip_prefix("self::").unwrap_or(name);
    while let Some(rest) = name.strip_prefix("super::") {
        module = module.rsplit_once("::").map_or("", |(parent, _)| parent);
        name = rest;
    }
    if module.is_empty() {
        name.into()
    } else {
        format!("{module}::{name}")
    }
}

fn invalid(detail: impl Into<String>) -> CompileError {
    CompileError::Unsupported {
        detail: detail.into(),
    }
}

fn path_name(expr: &Expr) -> Option<String> {
    let Expr::Path(path) = expr else {
        return None;
    };
    Some(path_to_string(&path.path))
}

impl super::Lowerer {
    pub(super) fn timer_descriptor(&self, timer: &TimerFnIr) -> Result<SystemDesc, CompileError> {
        let eval = |expr: &Expr| {
            self.eval_const_u32(expr)
                .ok_or_else(|| invalid("timer schedule requires a nonnegative constant integer"))
        };
        let (slot, aux, period) = match &timer.schedule {
            TimerScheduleIr::After(ms) => (TIMER_MODE_AFTER, 0, eval(ms)?),
            TimerScheduleIr::Every(ms) => (TIMER_MODE_EVERY, 0, eval(ms)?),
            TimerScheduleIr::Repeat { count, period } => {
                (TIMER_MODE_REPEAT, eval(count)?, eval(period)?)
            }
            TimerScheduleIr::Until { deadline, period } => {
                (TIMER_MODE_UNTIL, eval(deadline)?, eval(period)?)
            }
        };
        Ok(SystemDesc {
            slot,
            exported: timer.exported,
            timer: true,
            timer_period_ms: period,
            timer_aux: aux,
            ..Default::default()
        })
    }

    pub(super) fn lower_scheduled_fn(
        &mut self,
        prefix: &str,
        short_name: &str,
        params: &[ComposeParamIr],
        body: &syn::Block,
        desc: SystemDesc,
    ) -> Result<(), CompileError> {
        let name = qualify_local(prefix, short_name);
        let typed_fn = self.typed_system(&name).ok_or_else(|| {
            invalid(format!(
                "scheduled function `{name}` was not lowered by the typed pipeline"
            ))
        })?;
        let (desc, signature) =
            self.register_typed_ecs_fn(prefix, &name, params, body, desc, typed_fn)?;
        self.record_scheduled_export(&name, desc, params);
        let index = self.builder.add_system(&name, desc, signature);
        if let Some(&(expected, _)) = self.typed_scheduled.get(&name)
            && expected != index
        {
            return Err(invalid(format!(
                "`{name}` is descriptor {index}, but typed code registers descriptor {expected}"
            )));
        }
        Ok(())
    }

    pub(super) fn lower_animation(
        &mut self,
        prefix: &str,
        animation: &miril::module::AnimateFnIr,
    ) -> Result<(), CompileError> {
        let short_name = animation.component_name.to_string();
        let name = qualify_local(prefix, &short_name);
        let type_id = self.components[&name].type_id;
        let system_name = qualify_local(
            prefix,
            &miril::hir::animate::system_name(&animation.fn_name.to_string()),
        );
        let typed_fn = self.typed_system(&system_name).ok_or_else(|| {
            invalid(format!(
                "animation `{name}` was not lowered by the typed pipeline"
            ))
        })?;
        let desc = SystemDesc {
            slot: mirui_schema::system::SystemSlot::Animation as u8,
            exported: animation.exported,
            required_local_count: 1,
            required_locals: [type_id, 0, 0, 0, 0, 0, 0, 0],
            ..Default::default()
        };
        let params: Vec<ComposeParamIr> = animation
            .params
            .iter()
            .filter(|p| matches!(p.kind, ComposeParamKind::ModelRead(_)))
            .cloned()
            .collect();
        let (desc, signature) =
            self.register_typed_ecs_fn(prefix, &name, &params, &animation.body, desc, typed_fn)?;
        self.record_scheduled_export(&name, desc, &animation.params);
        let index = self.builder.add_system(&name, desc, signature);
        if let Some(&(expected, _)) = self.typed_scheduled.get(&name)
            && expected != index
        {
            return Err(invalid(format!(
                "`{name}` is descriptor {index}, but typed code registers descriptor {expected}"
            )));
        }
        Ok(())
    }

    pub(super) fn lower_install(
        &mut self,
        prefix: &str,
        install: &miril::module::InstallFnIr,
    ) -> Result<(), CompileError> {
        let name = qualify_local(prefix, &install.name.to_string());
        let typed_fn = self.typed_system(&name).ok_or_else(|| {
            invalid(format!(
                "installer `{name}` was not lowered by the typed pipeline"
            ))
        })?;
        let desc = SystemDesc {
            install: true,
            exported: install.exported,
            ..Default::default()
        };
        let (desc, signature) = self.register_typed_ecs_fn(
            prefix,
            &name,
            &install.params,
            &install.body,
            desc,
            typed_fn,
        )?;
        self.record_scheduled_export(&name, desc, &install.params);
        self.builder.add_system(&name, desc, signature);
        Ok(())
    }

    fn find_host_singleton_model(
        &self,
        ty: &Type,
    ) -> Option<(&'static mirui_schema::api::ApiDescription, u16)> {
        let short = type_short_name(ty);
        for &api in &self.typed.1 {
            if let Some((local_id, _)) = api.callables().find(|(_, c)| {
                matches!(
                    c,
                    mirui_schema::api::CallableRef::ModelSingleton(m) if m.name == short
                )
            }) {
                return Some((api, local_id));
            }
        }
        None
    }

    fn record_scheduled_export(&mut self, name: &str, desc: SystemDesc, params: &[ComposeParamIr]) {
        use mirvm::format::ExportKind;

        if !desc.exported {
            return;
        }
        let kind = if desc.install {
            ExportKind::Install
        } else if desc.timer {
            ExportKind::Timer
        } else {
            ExportKind::System
        };
        let params = params
            .iter()
            .filter_map(|param| {
                let ty = match &param.kind {
                    ComposeParamKind::Plain(ty) => type_short_name(ty),
                    ComposeParamKind::ModelRead(ty)
                        if !self.models.contains_key(&type_short_name(ty))
                            && self.find_host_singleton_model(ty).is_none() =>
                    {
                        String::from("Val")
                    }
                    _ => return None,
                };
                Some((param.name.to_string(), ty))
            })
            .collect();
        self.compiled_scheduled.push(super::CompiledScheduledInfo {
            name: name.into(),
            kind,
            params,
        });
    }

    fn component_wire_id(&self, module: &str, ty: &Type) -> Option<u16> {
        let Type::Path(path) = ty else {
            return None;
        };
        let key = qualify_local(module, &path_to_string(&path.path));
        if let Some(comp) = self.components.get(&key) {
            return Some(comp.type_id);
        }
        BuiltinCompId::named(&type_short_name(ty)).map(BuiltinCompId::wire)
    }

    #[allow(clippy::too_many_arguments)]
    fn register_typed_ecs_fn(
        &mut self,
        prefix: &str,
        name: &str,
        params: &[ComposeParamIr],
        body: &syn::Block,
        mut desc: SystemDesc,
        typed_fn: u16,
    ) -> Result<(SystemDesc, u64), CompileError> {
        let mut enum_signature = String::new();
        let mut model_locals: Vec<u8> = Vec::new();
        let mut host_singletons: Vec<(usize, u16)> = Vec::new();
        let mut queries: BTreeMap<String, Vec<u16>> = BTreeMap::new();
        let mut next_local = 0u8;

        for (param_idx, param) in params.iter().enumerate() {
            let pname = param.name.to_string();
            match &param.kind {
                ComposeParamKind::Commands
                | ComposeParamKind::ResourceRead(_)
                | ComposeParamKind::ResourceOptional(_)
                | ComposeParamKind::ResourceMut(_) => {
                    if desc.install {
                        return Err(invalid(
                            "this function does not provide the requested ECS role",
                        ));
                    }
                    continue;
                }
                ComposeParamKind::Entity => {
                    if desc.install || !desc.timer {
                        return Err(invalid(
                            "this function does not provide the requested ECS role",
                        ));
                    }
                    continue;
                }
                ComposeParamKind::Event(_) => {
                    return Err(invalid("event bindings require an event callback"));
                }
                ComposeParamKind::Query(query) => {
                    if desc.install {
                        return Err(invalid(
                            "this function does not provide the requested ECS role",
                        ));
                    }
                    let mut required = Vec::new();
                    let mut all_known = true;
                    for item in &query.items {
                        if let QueryItemIr::Component { ty, optional, .. } = item {
                            if let Some(id) = self.component_wire_id(prefix, ty) {
                                if !optional && !required.contains(&id) {
                                    required.push(id);
                                }
                            } else {
                                all_known = false;
                            }
                        }
                    }
                    for ty in query.with_types() {
                        if let Some(id) = self.component_wire_id(prefix, ty) {
                            if !required.contains(&id) {
                                required.push(id);
                            }
                        } else {
                            all_known = false;
                        }
                    }
                    if all_known && !required.is_empty() {
                        queries.insert(pname, required);
                    }
                    continue;
                }
                _ => {}
            }

            if let ComposeParamKind::ModelRead(ty) = &param.kind
                && !self.models.contains_key(&type_short_name(ty))
                && let Some((api, local_id)) = self.find_host_singleton_model(ty)
            {
                let dep =
                    self.builder
                        .add_native_dependency(api.namespace, api.version, api.fingerprint);
                let import_idx = self.builder.add_native_import(dep, local_id, 0, 1);
                self.capabilities = self.capabilities.union(CapabilityMask::HOST_READ);
                host_singletons.push((param_idx, import_idx));
                continue;
            }

            let i = usize::from(desc.init_param_count);
            if i == desc.init_param_types.len() {
                return Err(invalid(format!(
                    "scheduled function `{name}` supports at most four installation parameters"
                )));
            }
            match &param.kind {
                ComposeParamKind::ModelRead(ty) => {
                    let model_name = type_short_name(ty);
                    let model = self
                        .models
                        .get(&model_name)
                        .ok_or_else(|| invalid(format!("unknown model `{model_name}`")))?;
                    desc.init_param_types[i] = INIT_MODEL_SLOT;
                    desc.init_param_models[i] = u16::from(model.slot_index);
                    model_locals.push(next_local);
                    next_local += 1;
                }
                ComposeParamKind::Plain(ty) => {
                    let type_name = type_short_name(ty);
                    let ty = self.resolve_expr_ty(&type_name);
                    let (tag, index) = match ty {
                        ExprTy::Bool => (ValTag::Bool, 0),
                        ExprTy::I32 => (ValTag::I32, 0),
                        ExprTy::U32 => (ValTag::U32, 0),
                        ExprTy::Fixed => (ValTag::Fixed, 0),
                        ExprTy::Color => (ValTag::Color, 0),
                        ExprTy::ColorToken => (ValTag::BuiltinColorToken, 0),
                        ExprTy::Dimension => (ValTag::Dimension, 0),
                        ExprTy::Entity => (ValTag::Entity, 0),
                        ExprTy::Enum(id) => {
                            use core::fmt::Write;
                            let meta = &self.enums[&type_name];
                            if meta.has_payloads {
                                return Err(invalid(
                                    "scheduled enum parameters require a unit enum",
                                ));
                            }
                            let _ = write!(&mut enum_signature, "{i}:{type_name}");
                            for (variant, (discriminant, _)) in &meta.variants {
                                let _ = write!(&mut enum_signature, ":{variant}={discriminant}");
                            }
                            enum_signature.push(';');
                            (ValTag::Enum, id)
                        }
                        ExprTy::Str => (ValTag::ConstStr, 0),
                        _ => {
                            return Err(invalid(format!(
                                "unsupported installation type for `{pname}`"
                            )));
                        }
                    };
                    desc.init_param_types[i] = tag as u8;
                    desc.init_param_models[i] = index;
                    next_local += 1;
                }
                _ => {
                    return Err(invalid(format!(
                        "unsupported scheduled function parameter `{pname}`"
                    )));
                }
            }
            desc.init_param_count += 1;
        }

        let has_timer_entity = desc.timer
            && params
                .iter()
                .any(|p| matches!(p.kind, ComposeParamKind::Entity));
        if has_timer_entity || !host_singletons.is_empty() {
            // Emit a thin entry wrapper that resolves any host singleton handles
            // via `CallableRef::ModelSingleton` and/or supplies `ReadSelfEntity`
            // in the typed function's parameter order.
            let mut code = Vec::new();
            let mut init_local = 0u8;
            let mut scratch_local = next_local;
            let mut argc = 0u8;
            for (param_idx, param) in params.iter().enumerate() {
                if let Some(&(_, import_idx)) =
                    host_singletons.iter().find(|&&(idx, _)| idx == param_idx)
                {
                    let tmp = scratch_local;
                    scratch_local = scratch_local
                        .checked_add(1)
                        .ok_or_else(|| invalid("too many locals in scheduled wrapper"))?;
                    code.push(Inst::new(Op::NativeCall, 0, import_idx));
                    code.push(Inst::new(Op::StoreLocal, tmp, 0));
                    code.push(Inst::new(Op::LocalRef, 0, u16::from(tmp)));
                    argc += 1;
                    continue;
                }
                match param.kind {
                    ComposeParamKind::ModelRead(_) | ComposeParamKind::Plain(_) => {
                        code.push(Inst::new(Op::LoadLocal, init_local, 0));
                        init_local += 1;
                    }
                    ComposeParamKind::Entity if desc.timer => {
                        code.push(Inst::op(Op::ReadSelfEntity));
                    }
                    _ => continue,
                }
                argc += 1;
            }
            let _ = &model_locals;
            code.push(Inst::new(Op::Call, argc, typed_fn));
            code.push(Inst::op(Op::Pop));
            code.push(Inst::op(Op::Return));
            if !has_timer_entity {
                record_idle_requirements(body, &queries, &mut desc);
            }
            desc.fn_idx = self.add_function(
                name,
                FunctionFlags::SCOPED_STRINGS,
                desc.init_param_count,
                scratch_local,
                32,
                code,
            );
        } else {
            record_idle_requirements(body, &queries, &mut desc);
            desc.fn_idx = typed_fn;
        }

        self.capabilities = self.capabilities.union(CapabilityMask::ECS_SYSTEMS);
        let signature = fnv1a64(enum_signature.as_bytes());
        Ok((desc, signature))
    }
}

fn record_idle_requirements(
    body: &syn::Block,
    queries: &BTreeMap<String, Vec<u16>>,
    desc: &mut SystemDesc,
) {
    // Only skip when all top-level work is inside query loops. Taking the
    // common requirements preserves independently populated queries.
    let mut stmts = body.stmts.iter();
    let query = |stmt: &syn::Stmt| -> Option<&Vec<u16>> {
        let syn::Stmt::Expr(Expr::ForLoop(loop_expr), _) = stmt else {
            return None;
        };
        queries.get(&path_name(&loop_expr.expr)?)
    };
    let Some(first) = stmts.next().and_then(query) else {
        return;
    };
    for &component in first {
        if !stmts
            .clone()
            .all(|stmt| query(stmt).is_some_and(|q| q.contains(&component)))
        {
            continue;
        }
        if let Some(builtin) = BuiltinCompId::from_wire(component) {
            if let Some(slot) = desc
                .required_builtins
                .get_mut(usize::from(desc.required_builtin_count))
            {
                *slot = builtin as u8;
                desc.required_builtin_count += 1;
            }
        } else if let Some(slot) = desc
            .required_locals
            .get_mut(usize::from(desc.required_local_count))
        {
            *slot = component;
            desc.required_local_count += 1;
        }
    }
}
