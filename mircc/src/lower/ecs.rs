//! Lower ECS role parameters and compile-time query row bindings.

use std::collections::BTreeMap;

use miril::compose::{ComposeParamIr, ComposeParamKind, QueryItemIr};
use miril::module::{TimerFnIr, TimerScheduleIr};
use mirui_schema::ecs::{BuiltinCompId, BuiltinResId, EcsFieldKind, MAX_QUERY_CURSORS};
use mirui_schema::enchant::enchant_by_name;
use mirui_schema::state::{
    InteractionState, MotionPolicy, PressCancelReason, ScrollEndReason, UserState,
};
use mirvm::format::{
    BlueprintOp, CapabilityMask, DocumentOpKind, FunctionFlags, INIT_HOST_MODEL, INIT_MODEL_SLOT,
    Inst, Op, SystemDesc, TIMER_MODE_AFTER, TIMER_MODE_EVERY, TIMER_MODE_REPEAT, TIMER_MODE_UNTIL,
};
use mirvm::val::{Val, ValTag};
use syn::spanned::Spanned;
use syn::{Expr, ExprField, ExprForLoop, ExprMethodCall, GenericArgument, Pat, Type};

use super::enchant::{ComponentShape, enchant_path, normalize, wrapped_call};
use super::expr::FnCompiler;
use super::types::{
    ComposeEnv, ConstValue, ExprTy, LoopTarget, ModelBinding, expected_ty_for_value_kind,
    path_tail, path_to_string, type_short_name, unwrap_expr_wrappers,
};
use crate::error::CompileError;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct QueryCompRef(u16);

#[derive(Clone, Copy)]
struct QueryItem {
    comp: QueryCompRef,
    mutable: bool,
    optional: bool,
}

#[derive(Clone)]
pub(super) struct QueryParamMeta {
    items: Vec<Option<QueryItem>>,
    required: Vec<QueryCompRef>,
    excluded: Vec<QueryCompRef>,
}

#[derive(Clone, Copy)]
pub(super) struct QueryRowBinding {
    entity_local: u8,
    item: QueryItem,
}

#[derive(Clone)]
pub(super) struct QueryValue {
    entity_local: u8,
    items: Vec<Option<QueryItem>>,
    component_option: bool,
}

#[derive(Clone, Default)]
pub(super) struct EcsBindings {
    queries: BTreeMap<String, QueryParamMeta>,
    commands: Vec<String>,
    entities: Vec<String>,
    row_entities: Vec<String>,
    resources: BTreeMap<String, (BuiltinResId, bool)>,
    rows: BTreeMap<String, QueryRowBinding>,
    values: BTreeMap<String, QueryValue>,
    accesses: BTreeMap<QueryCompRef, bool>,
    pub(super) cursor_depth: u8,
    setup: Option<String>,
    /// The typed pipeline holds the body: a query over components only it
    /// knows (described ones) needs no role-side binding.
    typed: bool,
}

enum EcsFnContext {
    Scheduled,
    /// A system the typed program holds as the function given.
    Typed(u16),
    Animation(u16),
    Install(String),
    /// A handler of the event, and the typed function holding its body.
    Event(u16, Option<u16>),
}

pub(super) fn named_factory<'a>(
    expr: &'a Expr,
    factory: &str,
) -> Option<(String, &'a syn::ExprCall)> {
    let Expr::Call(call) = expr else {
        return None;
    };
    let Expr::Path(path) = call.func.as_ref() else {
        return None;
    };
    let mut path = path_to_string(&path.path);
    let (name, suffix) = path.rsplit_once("::")?;
    if suffix != factory {
        return None;
    }
    path.truncate(name.len());
    Some((path, call))
}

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

pub(super) fn installation_params(
    params: &[ComposeParamIr],
) -> impl Iterator<Item = &ComposeParamIr> + Clone {
    params.iter().filter(|param| {
        matches!(
            param.kind,
            ComposeParamKind::Plain(_) | ComposeParamKind::ModelRead(_)
        )
    })
}

fn invalid(detail: impl Into<String>) -> CompileError {
    CompileError::Unsupported {
        detail: detail.into(),
    }
}

fn is_style_sheet_constructor(expr: &Expr) -> bool {
    let Expr::Call(call) = expr else { return false };
    let Some(name) = path_name(&call.func) else {
        return false;
    };
    let mut segments = name.rsplit("::");
    call.args.is_empty()
        && matches!(segments.next(), Some("new" | "default"))
        && segments.next() == Some("StyleSheet")
}

fn private_text_field() -> CompileError {
    invalid("`Text` fields are private; use `resolve(None)`, `content()` or `set_content`")
}

fn path_name(expr: &Expr) -> Option<String> {
    let Expr::Path(path) = expr else {
        return None;
    };
    Some(path_to_string(&path.path))
}

fn field_path(expr: &Expr) -> (&Expr, String) {
    let mut base = expr;
    let mut members = Vec::new();
    while let Expr::Field(field) = base {
        let member = &field.member;
        members.push(quote::quote!(#member).to_string());
        base = &field.base;
    }
    members.reverse();
    (base, members.join("."))
}

impl FnCompiler<'_> {
    fn ecs_capability(&mut self) {
        self.lowerer.capabilities = self.lowerer.capabilities.union(CapabilityMask::ECS_SYSTEMS);
    }

    pub(super) fn shadow_ecs_binding(&mut self, name: &str) {
        self.ecs.rows.remove(name);
        self.ecs.row_entities.retain(|entity| entity != name);
        self.ecs.values.remove(name);
        self.ecs.resources.remove(name);
        self.ecs.entities.retain(|value| value != name);
        self.ecs.commands.retain(|value| value != name);
        self.ecs.queries.remove(name);
    }

    fn component_key(&self, name: &str) -> String {
        if let Some(name) = name.strip_prefix("crate::") {
            return name.into();
        }
        let mut module = self
            .compose_env
            .as_ref()
            .map_or(self.module_path.as_str(), |env| env.module_path.as_str());
        let mut name = name.strip_prefix("self::").unwrap_or(name);
        while let Some(rest) = name.strip_prefix("super::") {
            name = rest;
            module = module.rsplit_once("::").map_or("", |(parent, _)| parent);
        }
        if module.is_empty() {
            name.into()
        } else {
            format!("{module}::{name}")
        }
    }

    fn component_ref(&self, ty: &Type) -> Result<QueryCompRef, CompileError> {
        let Type::Path(path) = ty else {
            return Err(invalid("query component must name a type"));
        };
        let key = self.component_key(&path_to_string(&path.path));
        if let Some(comp) = self.lowerer.components.get(&key) {
            return Ok(QueryCompRef(comp.type_id));
        }
        BuiltinCompId::named(&type_short_name(ty))
            .map(|comp| QueryCompRef(comp.wire()))
            .ok_or_else(|| {
                invalid(format!("unknown ECS component `{key}`")).at(path.span(), &self.module_path)
            })
    }

    pub(super) fn bind_ecs_role(
        &mut self,
        name: String,
        role: &ComposeParamKind,
    ) -> Result<bool, CompileError> {
        match role {
            ComposeParamKind::Commands => self.ecs.commands.push(name),
            ComposeParamKind::Entity => self.ecs.entities.push(name),
            // Typed code reads and writes resources through their described
            // callables.
            ComposeParamKind::ResourceRead(_)
            | ComposeParamKind::ResourceOptional(_)
            | ComposeParamKind::ResourceMut(_)
                if self.ecs.typed => {}
            ComposeParamKind::ResourceRead(ty) | ComposeParamKind::ResourceOptional(ty) => {
                let resource = type_short_name(ty);
                let id = BuiltinResId::named(&resource).ok_or_else(|| {
                    invalid(format!("unsupported VM resource `{resource}`"))
                        .at(ty.span(), &self.module_path)
                })?;
                self.ecs.resources.insert(
                    name,
                    (id, matches!(role, ComposeParamKind::ResourceOptional(_))),
                );
            }
            ComposeParamKind::ResourceMut(_) => {
                return Err(invalid("VM built-in resources are read-only"));
            }
            ComposeParamKind::Event(_) => {
                return Err(invalid("event bindings require an event callback"));
            }
            ComposeParamKind::Query(query)
                if self.ecs.typed
                    && query
                        .items
                        .iter()
                        .filter_map(|item| match item {
                            QueryItemIr::Component { ty, .. } => Some(&**ty),
                            QueryItemIr::Entity(_) => None,
                        })
                        .chain(query.with_types())
                        .chain(query.without_types())
                        .any(|ty| self.component_ref(ty).is_err()) => {}
            ComposeParamKind::Query(query) => {
                let mut meta = QueryParamMeta {
                    items: Vec::new(),
                    required: Vec::new(),
                    excluded: Vec::new(),
                };
                for item in &query.items {
                    match item {
                        QueryItemIr::Entity(_) => meta.items.push(None),
                        QueryItemIr::Component {
                            ty,
                            mutable,
                            optional,
                        } => {
                            let comp = self.component_ref(ty)?;
                            if let Some(&previous) = self.ecs.accesses.get(&comp)
                                && (previous || *mutable)
                            {
                                return Err(invalid(format!(
                                    "conflicting query access to `{}`",
                                    type_short_name(ty)
                                )));
                            }
                            self.ecs.accesses.insert(comp, *mutable);
                            if !optional && !meta.required.contains(&comp) {
                                meta.required.push(comp);
                            }
                            meta.items.push(Some(QueryItem {
                                comp,
                                mutable: *mutable,
                                optional: *optional,
                            }));
                        }
                    }
                }
                for ty in query.with_types() {
                    let comp = self.component_ref(ty)?;
                    if !meta.required.contains(&comp) {
                        meta.required.push(comp);
                    }
                }
                for ty in query.without_types() {
                    let comp = self.component_ref(ty)?;
                    if meta.required.contains(&comp) {
                        return Err(invalid("query excludes a required component"));
                    }
                    meta.excluded.push(comp);
                }
                self.ecs.queries.insert(name, meta);
            }
            _ => return Ok(false),
        }
        self.ecs_capability();
        Ok(true)
    }

    fn emit_descriptor(&mut self, query: &QueryParamMeta) -> Result<u16, CompileError> {
        let slot = self.ecs.cursor_depth;
        if slot >= MAX_QUERY_CURSORS {
            return Err(invalid("too many active query cursors"));
        }
        let pc = self.emit(Inst::new(Op::QueryOpen, slot, query.required[0].0));
        for comp in &query.required[1..] {
            self.emit(Inst::new(Op::QueryWith, slot, comp.0));
        }
        for comp in &query.excluded {
            self.emit(Inst::new(Op::QueryWithout, slot, comp.0));
        }
        u16::try_from(pc).map_err(|_| invalid("query descriptor exceeds function size"))
    }

    fn bind_row(
        &mut self,
        pat: &Pat,
        items: &[Option<QueryItem>],
        slot: u8,
        mutable: bool,
    ) -> Result<(), CompileError> {
        if let Pat::Wild(_) = pat {
            return Ok(());
        }
        if let Pat::Reference(reference) = pat {
            return self.bind_row(
                &reference.pat,
                items,
                slot,
                mutable && reference.mutability.is_some(),
            );
        }
        if let Pat::Tuple(tuple) = pat {
            if tuple.elems.len() != items.len() {
                return Err(invalid("query pattern has the wrong number of elements"));
            }
            for (pat, item) in tuple.elems.iter().zip(items) {
                self.bind_row(pat, core::slice::from_ref(item), slot, mutable)?;
            }
            return Ok(());
        }
        let (Pat::Ident(ident), [item]) = (pat, items) else {
            return Err(invalid("query row needs an identifier or tuple pattern"));
        };
        if ident.subpat.is_some() {
            return Err(invalid("query binding cannot use a subpattern"));
        }
        let name = ident.ident.to_string();
        self.shadow_ecs_binding(&name);
        self.locals.remove(&name);
        if let Some(mut item) = *item {
            item.mutable &= mutable;
            self.ecs.rows.insert(
                name,
                QueryRowBinding {
                    entity_local: slot,
                    item,
                },
            );
        } else {
            self.ecs.row_entities.push(name.clone());
            self.locals.insert(name, (slot, ExprTy::Entity));
        }
        Ok(())
    }

    pub(super) fn compile_query_loop(
        &mut self,
        loop_expr: &ExprForLoop,
    ) -> Result<Option<ExprTy>, CompileError> {
        if let Expr::Reference(reference) = loop_expr.expr.as_ref()
            && path_name(&reference.expr).is_some_and(|name| self.ecs.queries.contains_key(&name))
        {
            return Err(invalid("a query is iterated by value: `for row in query`")
                .at(reference.span(), &self.module_path));
        }
        if let Expr::MethodCall(call) = loop_expr.expr.as_ref()
            && path_name(&call.receiver).is_some_and(|name| self.ecs.queries.contains_key(&name))
        {
            return Err(invalid(format!(
                "a query has no `{}` method; iterate it by value: `for row in query`",
                call.method
            ))
            .at(call.method.span(), &self.module_path));
        }
        let Some(query) =
            path_name(&loop_expr.expr).and_then(|name| self.ecs.queries.get(&name).cloned())
        else {
            return Ok(None);
        };
        if loop_expr.label.is_some() {
            return Err(invalid("labeled query loops are unsupported"));
        }
        let saved_ecs = self.ecs.clone();
        let saved_locals = self.locals.clone();
        let saved_next_local = self.next_local;
        let slot = self.ecs.cursor_depth;
        self.emit_descriptor(&query)?;
        self.ecs.cursor_depth += 1;
        let entity = self.reserve_local()?;
        let start = self.code.len();
        self.emit(Inst::new(Op::QueryNext, slot, 0));
        self.emit(Inst::new(Op::StoreLocal, entity, 0));
        self.emit(Inst::new(Op::LoadLocal, entity, 0));
        self.emit(Inst::op(Op::IsNone));
        let end = self.emit(Inst::new(Op::JumpIfTrue, 0, 0));
        self.bind_row(&loop_expr.pat, &query.items, entity, true)?;
        self.loops.push(LoopTarget {
            continue_pc: Some(start),
            continue_jumps: Vec::new(),
            break_jumps: vec![end],
        });
        let ty = self.compile_block_value(&loop_expr.body)?;
        if ty != ExprTy::Unit {
            self.emit(Inst::op(Op::Pop));
        }
        self.emit(Inst::new(Op::Jump, 0, start as u16));
        let close = self.emit(Inst::new(Op::QueryClose, slot, 0));
        for jump in self.loops.pop().unwrap().break_jumps {
            self.patch_jump(jump, close);
        }
        self.locals = saved_locals;
        self.ecs = saved_ecs;
        self.next_local = saved_next_local;
        Ok(Some(ExprTy::Unit))
    }

    pub(super) fn close_queries_from(&mut self, depth: u8) {
        for slot in (depth..self.ecs.cursor_depth).rev() {
            self.emit(Inst::new(Op::QueryClose, slot, 0));
        }
    }

    fn resource_value(&mut self, id: BuiltinResId) -> ExprTy {
        self.ecs_capability();
        self.emit(Inst::new(Op::ReadBuiltinRes, 0, id as u16));
        match id {
            BuiltinResId::DeltaTimeMs => ExprTy::U32,
            BuiltinResId::MotionPolicy => ExprTy::Enum(0),
            BuiltinResId::WidgetRoot | BuiltinResId::FocusState => ExprTy::Entity,
            BuiltinResId::Theme => ExprTy::Unit,
        }
    }

    pub(super) fn compile_ecs_path(&mut self, name: &str) -> Result<Option<ExprTy>, CompileError> {
        if self.ecs.entities.iter().any(|entity| entity == name) {
            self.emit(Inst::op(Op::ReadSelfEntity));
            return Ok(Some(ExprTy::Entity));
        }
        if let Some(&(id, optional)) = self.ecs.resources.get(name) {
            if optional {
                self.emit(Inst::new(Op::ReadBuiltinRes, 1, id as u16));
                return Ok(Some(ExprTy::Option));
            }
            if id == BuiltinResId::MotionPolicy {
                return Ok(Some(self.resource_value(id)));
            }
        }
        if let Some(&binding) = self.ecs.rows.get(name)
            && !binding.item.optional
        {
            return self.load_query_field(binding, "").map(Some);
        }
        Ok(None)
    }

    pub(super) fn compile_ecs_enum(&mut self, name: &str) -> Option<ExprTy> {
        let (path, variant) = name.rsplit_once("::")?;
        let discriminant = match path.rsplit("::").next().unwrap_or(path) {
            "MotionPolicy" => MotionPolicy::from_name(variant)? as u32,
            "UserState" => UserState::from_name(variant)? as u32,
            "InteractionState" => InteractionState::from_name(variant)? as u32,
            "ScrollEndReason" => ScrollEndReason::from_name(variant)? as u32,
            "PressCancelReason" => PressCancelReason::from_name(variant)? as u32,
            _ => return None,
        };
        let index = self
            .lowerer
            .builder
            .add_const(Val::enum_val(0, discriminant));
        self.emit(Inst::new(Op::PushConst, 0, index));
        Some(ExprTy::Enum(0))
    }

    fn query_field(
        &self,
        comp: QueryCompRef,
        name: &str,
    ) -> Result<(u8, ExprTy, bool), CompileError> {
        let missing = || invalid(format!("component has no scalar field `{name}`"));
        if let Some(comp) = BuiltinCompId::from_wire(comp.0) {
            let (index, field) = comp
                .fields()
                .iter()
                .enumerate()
                .find(|(_, f)| f.name == name)
                .ok_or_else(missing)?;
            let ty = match field.kind {
                EcsFieldKind::Bool => ExprTy::Bool,
                EcsFieldKind::U32 => ExprTy::U32,
                EcsFieldKind::Fixed => ExprTy::Fixed,
                EcsFieldKind::Color => ExprTy::Color,
                EcsFieldKind::Dimension => ExprTy::Dimension,
                EcsFieldKind::Enum => ExprTy::Enum(0),
                EcsFieldKind::Str => ExprTy::Str,
                EcsFieldKind::Entity => ExprTy::Entity,
                EcsFieldKind::Transform => ExprTy::Transform,
                EcsFieldKind::Transform3D => ExprTy::Transform3D,
            };
            return Ok((index as u8, ty, field.writable));
        }
        let (index, field) = self
            .lowerer
            .components
            .values()
            .find(|metadata| metadata.type_id == comp.0)
            .and_then(|meta| {
                meta.fields
                    .iter()
                    .enumerate()
                    .find(|(_, field)| field.name == name)
            })
            .ok_or_else(missing)?;
        Ok((
            index as u8,
            if field.optional {
                ExprTy::Option
            } else {
                field.ty
            },
            true,
        ))
    }

    fn load_query_field(
        &mut self,
        binding: QueryRowBinding,
        path: &str,
    ) -> Result<ExprTy, CompileError> {
        if binding.item.optional {
            return Err(invalid(
                "unwrap the optional component before reading its fields",
            ));
        }
        if binding.item.comp.0 == BuiltinCompId::Text.wire() {
            return Err(private_text_field());
        }
        let (index, ty, _) = self.query_field(binding.item.comp, path)?;
        Ok(self.emit_load_field(binding, index, ty))
    }

    fn emit_load_field(&mut self, binding: QueryRowBinding, index: u8, ty: ExprTy) -> ExprTy {
        let id = binding.item.comp.0;
        let op = if BuiltinCompId::from_wire(id).is_some() {
            Op::BuiltinCompLoadField
        } else {
            self.lowerer.capabilities = self.lowerer.capabilities.union(CapabilityMask::UI_TREE);
            Op::LocalCompLoadField
        };
        self.emit(Inst::new(Op::LoadLocal, binding.entity_local, 0));
        self.emit(Inst::new(op, index, id));
        ty
    }

    /// `Text::resolve(None)`, `Text::content` and `Text::set_content`.
    fn compile_text_method(
        &mut self,
        call: &ExprMethodCall,
    ) -> Result<Option<ExprTy>, CompileError> {
        let method = call.method.to_string();
        let reads = match (method.as_str(), call.args.len()) {
            ("content", 0) => true,
            ("resolve", 1) if path_name(&call.args[0]).as_deref() == Some("None") => true,
            ("set_content", 1) => false,
            _ => return Ok(None),
        };
        let text = BuiltinCompId::Text.wire();
        let binding = if let Some(name) = path_name(&call.receiver) {
            self.ecs.rows.get(&name).copied()
        } else if let Some(value) = self.compile_query_unwrap(&call.receiver)? {
            match value.items.as_slice() {
                [Some(item)] => Some(QueryRowBinding {
                    entity_local: value.entity_local,
                    item: *item,
                }),
                _ => None,
            }
        } else {
            None
        };
        let Some(binding) = binding.filter(|binding| binding.item.comp.0 == text) else {
            return Ok(None);
        };
        if binding.item.optional {
            return Err(invalid("unwrap the optional component before using it"));
        }
        if reads {
            return Ok(Some(self.emit_load_field(binding, 0, ExprTy::Str)));
        }
        if !binding.item.mutable {
            return Err(invalid(
                "cannot call `set_content` through an immutable query binding",
            ));
        }
        let ty = self.compile_expr(&call.args[0])?;
        self.coerce_top_to(ty, ExprTy::Str);
        self.emit(Inst::new(Op::LoadLocal, binding.entity_local, 0));
        self.emit(Inst::op(Op::Swap));
        self.emit(Inst::new(Op::BuiltinCompStoreField, 0, text));
        Ok(Some(ExprTy::Unit))
    }

    /// `TextEditing::read`, `len`, `is_empty`, `capacity` and `set_text`.
    fn compile_text_editing_method(
        &mut self,
        call: &ExprMethodCall,
    ) -> Result<Option<ExprTy>, CompileError> {
        let method = call.method.to_string();
        let (kind, ty) = match (method.as_str(), call.args.len()) {
            ("read", 1) => (DocumentOpKind::Text, ExprTy::Str),
            ("len", 0) => (DocumentOpKind::Len, ExprTy::U32),
            ("is_empty", 0) => (DocumentOpKind::IsEmpty, ExprTy::Bool),
            ("capacity", 0) => (DocumentOpKind::Capacity, ExprTy::U32),
            ("set_text", 1) => (DocumentOpKind::SetText, ExprTy::Result),
            _ => return Ok(None),
        };
        let binding = if let Some(name) = path_name(&call.receiver) {
            self.ecs.rows.get(&name).copied()
        } else if let Some(value) = self.compile_query_unwrap(&call.receiver)? {
            match value.items.as_slice() {
                [Some(item)] => Some(QueryRowBinding {
                    entity_local: value.entity_local,
                    item: *item,
                }),
                _ => None,
            }
        } else {
            None
        };
        let Some(binding) =
            binding.filter(|binding| binding.item.comp.0 == BuiltinCompId::TextEditing.wire())
        else {
            return Ok(None);
        };
        if binding.item.optional {
            return Err(invalid("unwrap the optional component before using it"));
        }
        if kind == DocumentOpKind::SetText && !binding.item.mutable {
            return Err(invalid(
                "cannot call `set_text` through an immutable query binding",
            ));
        }
        self.emit(Inst::new(Op::LoadLocal, binding.entity_local, 0));
        if kind == DocumentOpKind::SetText {
            self.compile_text_argument(&call.args[0])?;
        }
        self.emit(Inst::new(Op::DocumentOp, kind as u8, 0));
        if kind == DocumentOpKind::Text {
            return self.compile_text_reader(&call.args[0]).map(Some);
        }
        Ok(Some(ty))
    }

    pub(super) fn compile_ecs_field(
        &mut self,
        field: &ExprField,
    ) -> Result<Option<ExprTy>, CompileError> {
        let expr = Expr::Field(field.clone());
        let (base, path) = field_path(&expr);
        if let Some(name) = path_name(base) {
            if let Some(&binding) = self.ecs.rows.get(&name) {
                return self.load_query_field(binding, &path).map(Some);
            }
            if let Some(&(id, false)) = self.ecs.resources.get(&name) {
                return self.resource_field(id, &path).map(Some);
            }
        }
        if let Some(value) = self.compile_query_unwrap(base)? {
            let [Some(item)] = value.items.as_slice() else {
                return Err(invalid(
                    "destructure the query row before accessing its fields",
                ));
            };
            return self
                .load_query_field(
                    QueryRowBinding {
                        entity_local: value.entity_local,
                        item: *item,
                    },
                    &path,
                )
                .map(Some);
        }
        Ok(None)
    }

    fn resource_field(&mut self, id: BuiltinResId, path: &str) -> Result<ExprTy, CompileError> {
        if !matches!(
            (id, path),
            (BuiltinResId::DeltaTimeMs | BuiltinResId::WidgetRoot, "0")
                | (BuiltinResId::FocusState, "focused")
        ) {
            return Err(invalid(format!("resource has no field `{path}`")));
        }
        Ok(self.resource_value(id))
    }

    pub(super) fn store_ecs_field(
        &mut self,
        expr: &Expr,
        rhs: ExprTy,
    ) -> Result<bool, CompileError> {
        let target = if let Expr::Unary(unary) = expr
            && matches!(unary.op, syn::UnOp::Deref(_))
        {
            unary.expr.as_ref()
        } else {
            expr
        };
        let (base, path) = field_path(target);
        let binding = if let Some(name) = path_name(base) {
            if self.ecs.row_entities.contains(&name) {
                return Err(invalid("cannot replace the entity underlying a query row"));
            }
            self.ecs.rows.get(&name).copied()
        } else if let Some(value) = self.compile_query_unwrap(base)? {
            match value.items.as_slice() {
                [Some(item)] => Some(QueryRowBinding {
                    entity_local: value.entity_local,
                    item: *item,
                }),
                _ => None,
            }
        } else {
            None
        };
        let Some(binding) = binding else {
            return Ok(false);
        };
        if binding.item.comp.0 == BuiltinCompId::Text.wire() {
            return Err(private_text_field());
        }
        let (index, ty, writable) = self.query_field(binding.item.comp, &path)?;
        if binding.item.optional || !binding.item.mutable || !writable {
            return Err(invalid(format!(
                "cannot write field `{path}` through an immutable or optional query binding"
            )));
        }
        if ty == ExprTy::Dimension && matches!(rhs, ExprTy::I32 | ExprTy::U32 | ExprTy::Fixed) {
            self.coerce_top_to(rhs, ExprTy::Fixed);
            self.emit(Inst::op(Op::MakeDimensionPx));
        } else {
            self.coerce_top_to(rhs, ty);
        }
        self.emit(Inst::new(Op::LoadLocal, binding.entity_local, 0));
        self.emit(Inst::op(Op::Swap));
        let id = binding.item.comp.0;
        let op = if BuiltinCompId::from_wire(id).is_some() {
            Op::BuiltinCompStoreField
        } else {
            self.lowerer.capabilities = self.lowerer.capabilities.union(CapabilityMask::UI_TREE);
            Op::LocalCompStoreField
        };
        self.emit(Inst::new(op, index, id));
        Ok(true)
    }

    fn compile_query_unwrap(&mut self, expr: &Expr) -> Result<Option<QueryValue>, CompileError> {
        let Expr::MethodCall(call) = expr else {
            return Ok(None);
        };
        if call.method != "unwrap" || !call.args.is_empty() {
            return Ok(None);
        }
        let Some(mut value) = self.compile_query_value(&call.receiver)? else {
            return Ok(None);
        };
        self.query_option_test(&value, true);
        let found = self.emit(Inst::new(Op::JumpIfTrue, 0, 0));
        self.emit(Inst::op(Op::EcsMissing));
        self.patch_jump(found, self.code.len());
        if value.component_option {
            value.items[0].as_mut().unwrap().optional = false;
        }
        Ok(Some(value))
    }

    pub(super) fn compile_query_value(
        &mut self,
        expr: &Expr,
    ) -> Result<Option<QueryValue>, CompileError> {
        if let Some(name) = path_name(expr) {
            if let Some(value) = self.ecs.values.get(&name) {
                return Ok(Some(value.clone()));
            }
            if let Some(binding) = self.ecs.rows.get(&name)
                && binding.item.optional
            {
                return Ok(Some(QueryValue {
                    entity_local: binding.entity_local,
                    items: vec![Some(binding.item)],
                    component_option: true,
                }));
            }
        }
        if let Expr::Macro(mac) = expr
            && mac.mac.path.is_ident("com")
        {
            if !self.composing {
                return Err(invalid(
                    "`com!` reads in the `let` statements of a `#[compose]` function",
                )
                .at(Spanned::span(mac), &self.module_path));
            }
            let miril::expr_macro::ComponentRead {
                entity,
                component: ty,
            } = syn::parse2(mac.mac.tokens.clone())
                .map_err(|e| invalid(e.to_string()).at(e.span(), &self.module_path))?;
            let comp = self.component_ref(&ty)?;
            self.ecs_capability();
            self.compile_expr_as_val(&entity)?;
            let slot = self.reserve_local()?;
            self.emit(Inst::new(Op::StoreLocal, slot, 0));
            return Ok(Some(QueryValue {
                entity_local: slot,
                items: vec![Some(QueryItem {
                    comp,
                    mutable: false,
                    optional: true,
                })],
                component_option: true,
            }));
        }
        let Expr::MethodCall(call) = expr else {
            return Ok(None);
        };
        let Some(query) =
            path_name(&call.receiver).and_then(|name| self.ecs.queries.get(&name).cloned())
        else {
            return Ok(None);
        };
        if call.method != "get" || call.args.len() != 1 {
            return Ok(None);
        }
        let desc = self.emit_descriptor(&query)?;
        self.emit(Inst::new(Op::QueryClose, self.ecs.cursor_depth, 0));
        self.compile_expr_as_val(&call.args[0])?;
        let slot = self.reserve_local()?;
        self.emit(Inst::new(Op::StoreLocal, slot, 0));
        self.emit(Inst::new(Op::LoadLocal, slot, 0));
        self.emit(Inst::new(Op::QueryTest, 0, desc));
        let found = self.emit(Inst::new(Op::JumpIfTrue, 0, 0));
        let none = self.lowerer.builder.add_const(Val::NONE);
        self.emit(Inst::new(Op::PushConst, 0, none));
        self.emit(Inst::new(Op::StoreLocal, slot, 0));
        self.patch_jump(found, self.code.len());
        Ok(Some(QueryValue {
            entity_local: slot,
            items: query.items,
            component_option: false,
        }))
    }

    pub(super) fn bind_query_value(&mut self, name: String, value: QueryValue) {
        self.shadow_ecs_binding(&name);
        self.locals.remove(&name);
        self.ecs.values.insert(name, value);
    }

    fn query_option_test(&mut self, value: &QueryValue, present: bool) {
        self.emit(Inst::new(Op::LoadLocal, value.entity_local, 0));
        if value.component_option {
            let comp = value.items[0].unwrap().comp;
            self.emit(Inst::new(Op::HasComponent, 0, comp.0));
        } else {
            self.emit(Inst::op(Op::IsNone));
        }
        if present != value.component_option {
            self.emit(Inst::op(Op::Not));
        }
    }

    pub(super) fn emit_query_option(&mut self, value: &QueryValue) -> ExprTy {
        self.query_option_test(value, true);
        let absent = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
        self.emit(Inst::new(Op::LoadLocal, value.entity_local, 0));
        let end = self.emit(Inst::new(Op::Jump, 0, 0));
        self.patch_jump(absent, self.code.len());
        let none = self.lowerer.builder.add_const(Val::NONE);
        self.emit(Inst::new(Op::PushConst, 0, none));
        self.patch_jump(end, self.code.len());
        ExprTy::Option
    }

    pub(super) fn compile_query_condition(
        &mut self,
        pat: &Pat,
        expr: &Expr,
    ) -> Result<Option<Vec<usize>>, CompileError> {
        if let Some((id, true)) =
            path_name(expr).and_then(|name| self.ecs.resources.get(&name).copied())
        {
            let Pat::TupleStruct(pattern) = pat else {
                return Err(invalid("use Some(resource) to bind an optional resource"));
            };
            let Some(Pat::Ident(bind)) = pattern.elems.first() else {
                return Err(invalid("use Some(resource) to bind an optional resource"));
            };
            if !pattern.path.is_ident("Some") || pattern.elems.len() != 1 || bind.subpat.is_some() {
                return Err(invalid("use Some(resource) to bind an optional resource"));
            }
            self.emit(Inst::new(Op::ReadBuiltinRes, 2, id as u16));
            let fail = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
            let name = bind.ident.to_string();
            self.shadow_ecs_binding(&name);
            self.locals.remove(&name);
            self.ecs.resources.insert(name, (id, false));
            return Ok(Some(vec![fail]));
        }
        let Some(mut value) = self.compile_query_value(expr)? else {
            return Ok(None);
        };
        let Pat::TupleStruct(pattern) = pat else {
            return Err(invalid("use Some(pattern) to bind a query value"));
        };
        if !pattern.path.is_ident("Some") || pattern.elems.len() != 1 {
            return Err(invalid("use Some(pattern) to bind a query value"));
        }
        self.query_option_test(&value, true);
        let fail = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
        if value.component_option {
            value.items[0].as_mut().unwrap().optional = false;
        }
        self.bind_row(&pattern.elems[0], &value.items, value.entity_local, true)?;
        Ok(Some(vec![fail]))
    }

    pub(super) fn compile_ecs_method(
        &mut self,
        call: &ExprMethodCall,
    ) -> Result<Option<ExprTy>, CompileError> {
        if let Some(ty) = self.compile_text_method(call)? {
            return Ok(Some(ty));
        }
        if let Some(ty) = self.compile_text_editing_method(call)? {
            return Ok(Some(ty));
        }
        if let Some(name) = path_name(&call.receiver) {
            if self.ecs.commands.contains(&name) {
                return self.compile_command(call).map(Some);
            }
            if let Some((BuiltinResId::Theme, false)) = self.ecs.resources.get(&name).copied() {
                let m = call.method.to_string();
                if m == "id" && call.args.is_empty() {
                    return Err(invalid(
                        "`Theme::id` returns a `ThemeId`; compare `theme.id().as_str()`",
                    ));
                }
                if m == "resolve" && call.args.len() == 1 {
                    self.lowerer.capabilities =
                        self.lowerer.capabilities.union(CapabilityMask::UI_TREE);
                    self.compile_expr_as_val(&call.args[0])?;
                    self.emit(Inst::new(Op::ThemeOp, 0, 0));
                    return Ok(Some(ExprTy::Color));
                }
            }
            if let Some(binding) = self.ecs.rows.get(&name).copied()
                && binding.item.comp.0 == BuiltinCompId::Canvas.wire()
            {
                let m = call.method.to_string();
                let spec: Option<(u8, usize, bool)> = match (m.as_str(), call.args.len()) {
                    ("clear", 0) => Some((0, 0, false)),
                    ("fill_rect", 5) => Some((1, 4, true)),
                    ("fill_rounded_rect", 6) => Some((2, 5, true)),
                    ("stroke_rect", 7) => Some((3, 6, true)),
                    ("fill_circle", 4) => Some((4, 3, true)),
                    ("stroke_circle", 5) => Some((5, 4, true)),
                    ("line", 6) => Some((6, 5, true)),
                    ("arc", 7) => Some((7, 6, true)),
                    _ => None,
                };
                if let Some((aux, fixed_count, has_color)) = spec {
                    if !binding.item.mutable {
                        return Err(invalid("cannot draw to immutable `Canvas` binding"));
                    }
                    self.lowerer.capabilities =
                        self.lowerer.capabilities.union(CapabilityMask::UI_TREE);
                    self.emit(Inst::new(Op::LoadLocal, binding.entity_local, 0));
                    for arg in call.args.iter().take(fixed_count) {
                        let ty = self.compile_expr(arg)?;
                        self.coerce_top_to(ty, ExprTy::Fixed);
                    }
                    if has_color {
                        self.compile_expr_as_val(&call.args[fixed_count])?;
                    }
                    self.emit(Inst::new(Op::CanvasDraw, aux, 0));
                    return Ok(Some(ExprTy::Unit));
                }
            }
            if self.ecs.queries.contains_key(&name) && call.method != "get" {
                return Err(invalid(format!(
                    "a query has no `{}` method; use `get(entity)` or `for row in {name}`",
                    call.method
                ))
                .at(call.method.span(), &self.module_path));
            }
        }
        if call.args.is_empty()
            && call.method == "as_str"
            && let Expr::MethodCall(id) = call.receiver.as_ref()
            && id.method == "id"
            && id.args.is_empty()
            && path_name(&id.receiver)
                .and_then(|name| self.ecs.resources.get(&name).copied())
                .is_some_and(|resource| resource == (BuiltinResId::Theme, false))
        {
            self.lowerer.capabilities = self.lowerer.capabilities.union(CapabilityMask::UI_TREE);
            self.emit(Inst::new(Op::ThemeOp, 1, 0));
            return Ok(Some(ExprTy::Str));
        }
        if call.args.is_empty()
            && (call.method == "is_some" || call.method == "is_none")
            && let Some((id, true)) =
                path_name(&call.receiver).and_then(|name| self.ecs.resources.get(&name).copied())
        {
            self.emit(Inst::new(Op::ReadBuiltinRes, 2, id as u16));
            if call.method == "is_none" {
                self.emit(Inst::op(Op::Not));
            }
            return Ok(Some(ExprTy::Bool));
        }
        if call.args.is_empty()
            && (call.method == "is_some" || call.method == "is_none")
            && let Some(value) = self.compile_query_value(&call.receiver)?
        {
            self.query_option_test(&value, call.method == "is_some");
            return Ok(Some(ExprTy::Bool));
        }
        if call.method == "get"
            && let Some(value) = self.compile_query_value(&Expr::MethodCall(call.clone()))?
        {
            return Ok(Some(self.emit_query_option(&value)));
        }
        Ok(None)
    }

    fn compile_command(&mut self, call: &ExprMethodCall) -> Result<ExprTy, CompileError> {
        match (call.method.to_string().as_str(), call.args.len()) {
            ("despawn", 1) if call.turbofish.is_none() => {
                self.compile_expr_as_val(&call.args[0])?;
                self.emit(Inst::op(Op::CmdDespawn));
            }
            ("remove", 1) => {
                let ty = call
                    .turbofish
                    .as_ref()
                    .filter(|args| args.args.len() == 1)
                    .and_then(|args| match args.args.first()? {
                        GenericArgument::Type(ty) => Some(ty),
                        _ => None,
                    })
                    .ok_or_else(|| {
                        invalid("commands.remove requires one component type argument")
                    })?;
                let Type::Path(path) = ty else {
                    return Err(invalid("commands.remove requires a component type"));
                };
                let key = self.component_key(&path_to_string(&path.path));
                let (kind, id) = if let Some(component) = self.lowerer.components.get(&key) {
                    (0, component.type_id)
                } else {
                    (1, enchant_by_name(&type_short_name(ty)).ok_or_else(|| invalid("commands.remove only accepts local components and built-in enchants"))?.id)
                };
                self.compile_expr_as_val(&call.args[0])?;
                self.emit(Inst::new(Op::CmdRemoveComp, kind, id));
            }
            ("insert", 2) if call.turbofish.is_none() => {
                self.compile_expr_as_val(&call.args[0])?;
                self.compile_command_insert(&call.args[1])?;
            }
            ("set_theme", 1) if call.turbofish.is_none() => {
                self.compile_set_theme(&call.args[0])?;
            }
            ("emit", 2) if call.turbofish.is_none() => {
                self.compile_emit(&call.args[0], &call.args[1])?;
            }
            _ => return Err(invalid("unsupported commands method or argument count")),
        }
        Ok(ExprTy::Unit)
    }

    /// `set_theme` takes a theme id or a `Theme::dark()` / `Theme::light()` value
    /// with `with` and `with_info` calls.
    fn compile_set_theme(&mut self, source: &Expr) -> Result<(), CompileError> {
        self.lowerer.capabilities = self.lowerer.capabilities.union(CapabilityMask::UI_TREE);
        let mut colors = Vec::new();
        let mut info = None;
        let mut cursor = unwrap_expr_wrappers(source);
        while let Expr::MethodCall(call) = cursor {
            match (call.method.to_string().as_str(), call.args.len()) {
                ("with", 2) => colors.push((&call.args[0], &call.args[1])),
                ("with_info", 1) if info.is_none() => info = Some(&call.args[0]),
                _ => break,
            }
            cursor = unwrap_expr_wrappers(&call.receiver);
        }
        let base = match cursor {
            Expr::Call(call) if call.args.is_empty() => match call.func.as_ref() {
                Expr::Path(path) => match path_to_string(&path.path).as_str() {
                    "Theme::dark" => Some("dark"),
                    "Theme::light" => Some("light"),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        let Some(base) = base else {
            let ty = self.compile_expr(source)?;
            if !matches!(ty, ExprTy::Str | ExprTy::Unknown) {
                return Err(invalid(
                    "`set_theme` takes a theme id or a `Theme::dark()` / `Theme::light()` value",
                ));
            }
            self.emit(Inst::new(Op::ThemeOp, 2, 0));
            return Ok(());
        };
        let base = self.lowerer.builder.add_str(base);
        let base = self.lowerer.builder.add_const(Val::const_str(base));
        self.emit(Inst::new(Op::PushConst, 0, base));
        match info {
            Some(info) => {
                let Expr::Call(call) = unwrap_expr_wrappers(info) else {
                    return Err(invalid(
                        "`with_info` takes `ThemeInfo::new(id, name, description)`",
                    ));
                };
                let constructor = matches!(
                    call.func.as_ref(),
                    Expr::Path(path) if path_to_string(&path.path) == "ThemeInfo::new"
                );
                if !constructor || call.args.len() != 3 {
                    return Err(invalid(
                        "`with_info` takes `ThemeInfo::new(id, name, description)`",
                    ));
                }
                for arg in &call.args {
                    self.compile_expr_as_val(arg)?;
                }
            }
            None => {
                for _ in 0..3 {
                    let unit = self.lowerer.builder.add_const(Val::UNIT);
                    self.emit(Inst::new(Op::PushConst, 0, unit));
                }
            }
        }
        self.emit(Inst::new(Op::ThemeOp, 3, 0));
        for (token, color) in colors.into_iter().rev() {
            self.compile_expr_as_val(token)?;
            self.compile_expr_as_val(color)?;
            self.emit(Inst::new(Op::ThemeOp, 4, 0));
        }
        Ok(())
    }

    fn compile_command_insert(&mut self, expr: &Expr) -> Result<(), CompileError> {
        let (path, constructor) =
            enchant_path(expr).ok_or_else(|| invalid("expected a component initializer"))?;
        let key = self.component_key(&path_to_string(path));
        if let Some(component) = self.lowerer.components.get(&key).cloned() {
            let mut values = vec![None; component.fields.len()];
            let shape = match expr {
                Expr::Path(_) => ComponentShape::Unit,
                Expr::Call(call) if values.len() == call.args.len() => {
                    for (slot, expr) in values.iter_mut().zip(&call.args) {
                        *slot = Some(expr);
                    }
                    ComponentShape::Tuple
                }
                Expr::Struct(value) if value.rest.is_none() => {
                    for field in &value.fields {
                        let member = &field.member;
                        let name = quote::quote!(#member).to_string();
                        let index = component
                            .fields
                            .iter()
                            .position(|f| f.name == name)
                            .ok_or_else(|| invalid(format!("unknown component field `{name}`")))?;
                        if values[index].replace(&field.expr).is_some() {
                            return Err(invalid("duplicate component field"));
                        }
                    }
                    ComponentShape::Named
                }
                _ => return Err(invalid("invalid component initializer")),
            };
            if shape != component.shape {
                return Err(invalid(
                    "initializer does not match the component declaration",
                ));
            }
            for (field, value) in component.fields.iter().zip(values) {
                if let Some(value) = value {
                    let expr = if field.optional {
                        wrapped_call(value, "Some").unwrap_or(value)
                    } else {
                        value
                    };
                    let ty = self.compile_expr_as_val(expr)?;
                    if field.ty == ExprTy::Motion && ty != ExprTy::Motion {
                        return Err(invalid("motion components require a Motion initializer"));
                    }
                    self.coerce_top_to(ty, field.ty);
                } else {
                    let index = self.lowerer.builder.add_const(field.default);
                    self.emit(Inst::new(Op::PushConst, 0, index));
                }
            }
            self.emit(Inst::new(
                Op::CmdInsertLocalComp,
                component.fields.len() as u8,
                component.type_id,
            ));
            return Ok(());
        }
        let name = path
            .segments
            .iter()
            .rev()
            .nth(usize::from(constructor))
            .ok_or_else(|| invalid("missing enchant type"))?
            .ident
            .to_string();
        let (id, args, supports_id_ref) = if let Some(enchant) = enchant_by_name(&name) {
            (enchant.id, enchant.args, enchant.supports_id_ref)
        } else {
            let (id, enchant) = self
                .lowerer
                .find_ext_enchant(&name)
                .ok_or_else(|| invalid(format!("unknown enchant `{name}`")))?;
            (id, enchant.args, enchant.supports_id_ref)
        };
        let values = normalize(expr, &name, args)
            .ok_or_else(|| invalid(format!("invalid initializer for enchant `{name}`")))?;
        let env = self.compose_env.clone().unwrap_or_default();
        for (value, arg) in values.iter().zip(args) {
            let mut inner = if arg.optional {
                wrapped_call(value, "Some").unwrap_or(value)
            } else {
                value
            };
            if supports_id_ref && arg.kind == mirui_schema::prop::PropValueKind::Entity {
                inner = wrapped_call(inner, "id").unwrap_or(inner);
            }
            let constant = if arg.optional && path_tail(inner).as_deref() == Some("None") {
                Some(Val::NONE)
            } else {
                self.lowerer.enchant_const(inner, &env, arg.kind)
            };
            if let Some(value) = constant {
                let value = super::types::coerce_const_for_value_kind(arg.kind, value);
                let index = self.lowerer.builder.add_const(value);
                self.emit(Inst::new(Op::PushConst, 0, index));
            } else {
                let target = expected_ty_for_value_kind(arg.kind);
                let ty = self.compile_expr_as_val(inner)?;
                self.coerce_top_to(ty, target);
            }
        }
        if args.len() > 6 {
            return Err(invalid("enchant has more than six arguments"));
        }
        self.emit(Inst::new(Op::CmdInsertEnchant, args.len() as u8, id));
        Ok(())
    }
}

impl super::Lowerer {
    pub(super) fn timer_descriptor(&self, timer: &TimerFnIr) -> Result<SystemDesc, CompileError> {
        let eval = |expr: &Expr| match self.eval_const_expr(expr)? {
            ConstValue::Scalar(value, _) => value
                .as_u32()
                .map_err(|_| invalid("timer schedule requires a nonnegative integer")),
            _ => Err(invalid("timer schedule requires a constant integer")),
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
        let (name, desc, signature) = self.compile_ecs_fn(
            prefix,
            short_name,
            params,
            body,
            desc,
            EcsFnContext::Scheduled,
        )?;
        self.record_scheduled_export(&name, desc, params);
        let index = self.builder.add_system(&name, desc, signature);
        if self.typed.is_some()
            && let Some(&(expected, _)) = self.typed_scheduled.get(&name)
            && expected != index
        {
            return Err(invalid(format!(
                "`{name}` is descriptor {index}, but typed code registers descriptor {expected}"
            )));
        }
        self.scheduled_functions
            .insert(name, (index, desc.timer, params.to_vec()));
        Ok(())
    }

    pub(super) fn lower_animation(
        &mut self,
        prefix: &str,
        animation: &miril::module::AnimateFnIr,
    ) -> Result<(), CompileError> {
        let short_name = animation.component_name.to_string();
        let type_id = self.components[&qualify_local(prefix, &short_name)].type_id;
        let typed = self.typed_system(&qualify_local(
            prefix,
            &miril::hir::animate::system_name(&animation.fn_name.to_string()),
        ));
        let desc = SystemDesc {
            slot: mirui_schema::system::SystemSlot::Animation as u8,
            exported: animation.exported,
            required_local_count: 1,
            required_locals: [type_id, 0, 0, 0, 0, 0, 0, 0],
            ..Default::default()
        };
        // The typed program holds the stepping system; it takes the
        // `model!` bindings as its installation parameters.
        let (params, context) = match typed {
            Some(fn_idx) => (
                animation
                    .params
                    .iter()
                    .filter(|p| matches!(p.kind, ComposeParamKind::ModelRead(_)))
                    .cloned()
                    .collect(),
                EcsFnContext::Typed(fn_idx),
            ),
            None => (animation.params.clone(), EcsFnContext::Animation(type_id)),
        };
        let (name, desc, signature) =
            self.compile_ecs_fn(prefix, &short_name, &params, &animation.body, desc, context)?;
        self.record_scheduled_export(&name, desc, &animation.params);
        let index = self.builder.add_system(&name, desc, signature);
        if self.typed.is_some()
            && let Some(&(expected, _)) = self.typed_scheduled.get(&name)
            && expected != index
        {
            return Err(invalid(format!(
                "`{name}` is descriptor {index}, but typed code registers descriptor {expected}"
            )));
        }
        self.scheduled_functions
            .insert(name, (index, false, animation.params.clone()));
        Ok(())
    }

    pub(super) fn lower_install(
        &mut self,
        prefix: &str,
        install: &miril::module::InstallFnIr,
    ) -> Result<(), CompileError> {
        let desc = SystemDesc {
            install: true,
            exported: install.exported,
            ..Default::default()
        };
        let (name, desc, signature) = self.compile_ecs_fn(
            prefix,
            &install.name.to_string(),
            &install.params,
            &install.body,
            desc,
            EcsFnContext::Install(install.setup.to_string()),
        )?;
        self.record_scheduled_export(&name, desc, &install.params);
        self.builder.add_system(&name, desc, signature);
        Ok(())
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
                        if !self.models.contains_key(&type_short_name(ty)) =>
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

    pub(super) fn compile_named_event(
        &mut self,
        prefix: &str,
        event: &miril::module::EventFnIr,
        event_id: u16,
    ) -> Result<u16, CompileError> {
        let short = event.name.to_string();
        let typed = self.typed_system(&if prefix.is_empty() {
            short.clone()
        } else {
            format!("{prefix}::{short}")
        });
        let name = self.next_synth_name(&short);
        let (_, desc, _) = self.compile_ecs_fn(
            prefix,
            &name,
            &event.params,
            &event.body,
            SystemDesc::default(),
            EcsFnContext::Event(event_id, typed),
        )?;
        Ok(desc.fn_idx)
    }

    #[allow(clippy::too_many_arguments)]
    fn compile_ecs_fn(
        &mut self,
        prefix: &str,
        short_name: &str,
        params: &[ComposeParamIr],
        body: &syn::Block,
        mut desc: SystemDesc,
        context: EcsFnContext,
    ) -> Result<(String, SystemDesc, u64), CompileError> {
        let name = if prefix.is_empty() {
            short_name.into()
        } else {
            format!("{prefix}::{short_name}")
        };
        let typed = match context {
            EcsFnContext::Scheduled | EcsFnContext::Install(_) => self.typed_system(&name),
            EcsFnContext::Typed(fn_idx) => Some(fn_idx),
            _ => None,
        };
        let typed_handler = match context {
            EcsFnContext::Event(_, typed) => typed,
            _ => None,
        };
        let mut fc = FnCompiler::new(self, None, false, ExprTy::Unit);
        fc.module_path = prefix.into();
        fc.ecs.typed = typed.is_some() || typed_handler.is_some();
        let mut env = ComposeEnv {
            module_path: fc.module_path.clone(),
            ..Default::default()
        };
        let mut enum_signature = String::new();
        let mut model_locals = Vec::new();
        let event_id = match context {
            EcsFnContext::Event(id, _) => Some(id),
            _ => None,
        };
        fc.named_event = event_id.and_then(mirui_schema::event::EventId::from_u16);
        let animation = match context {
            EcsFnContext::Animation(id) => Some(id),
            _ => None,
        };
        if let EcsFnContext::Install(setup) = context {
            fc.ecs.setup = Some(setup);
        }
        for param in params {
            let pname = param.name.to_string();
            if let ComposeParamKind::Event(ty) = &param.kind
                && let Some(event_id) = event_id
            {
                let event_name = type_short_name(ty);
                let custom = fc.lowerer.custom_event_payload(event_id)?;
                let compatible = if let Some((name, payload)) = custom {
                    fc.event_payload = Some(payload);
                    name == event_name
                } else {
                    mirui_schema::event::event_by_name(&event_name).is_some_and(|event| {
                        use mirui_schema::event::EventId;
                        event.id as u16 == event_id
                            || (event.id == EventId::Tap
                                && (event_id == EventId::SingleTap as u16
                                    || event_id == EventId::DoubleTap as u16))
                    })
                };
                if !compatible || fc.event_param.replace(pname).is_some() {
                    return Err(invalid(
                        "event!() must match the bound event and appear at most once",
                    ));
                }
                continue;
            }
            if animation.is_some()
                && matches!(
                    param.kind,
                    ComposeParamKind::Motion
                        | ComposeParamKind::Entity
                        | ComposeParamKind::Component { .. }
                )
            {
                continue;
            }
            if fc.bind_ecs_role(pname.clone(), &param.kind)? {
                if desc.install
                    || (matches!(param.kind, ComposeParamKind::Entity)
                        && !desc.timer
                        && event_id.is_none())
                {
                    return Err(invalid(
                        "this function does not provide the requested ECS role",
                    ));
                }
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
                    let binding = if let Some(model) = fc.lowerer.models.get(&model_name) {
                        desc.init_param_types[i] = INIT_MODEL_SLOT;
                        desc.init_param_models[i] = u16::from(model.slot_index);
                        ModelBinding::Local(model_name)
                    } else {
                        let import = fc.lowerer.ensure_host_model_import(&model_name);
                        desc.init_param_types[i] = INIT_HOST_MODEL;
                        desc.init_param_models[i] = import;
                        ModelBinding::Host(model_name, import)
                    };
                    env.model_params.insert(pname, binding);
                    model_locals.push(fc.reserve_local()?);
                }
                ComposeParamKind::Plain(ty) => {
                    let type_name = type_short_name(ty);
                    let ty = fc.lowerer.resolve_expr_ty(&type_name);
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
                            let meta = &fc.lowerer.enums[&type_name];
                            if meta.has_payloads {
                                return Err(invalid(
                                    "scheduled enum parameters require a unit enum",
                                ));
                            }
                            // The module-wide numeric enum ID can shift on reload.
                            // Compare the declared variants before remapping its Val.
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
                    let local = fc.alloc_local(pname, ty)?;
                    if event_id.is_some() {
                        fc.emit(Inst::new(Op::LoadComposeArg, i as u8, 0));
                        fc.emit(Inst::new(Op::StoreLocal, local, 0));
                    }
                }
                _ => {
                    return Err(invalid(format!(
                        "unsupported scheduled function parameter `{pname}`"
                    )));
                }
            }
            desc.init_param_count += 1;
        }
        fc.compose_env = Some(env);
        if let Some(fn_idx) = typed
            && desc.timer
            && params
                .iter()
                .any(|p| matches!(p.kind, ComposeParamKind::Entity))
        {
            // A typed timer takes its `model!` parameters and its entity in
            // declaration order.
            let mut models = model_locals.iter();
            let mut argc = 0u8;
            for param in params {
                match param.kind {
                    ComposeParamKind::ModelRead(_) => {
                        let local = *models
                            .next()
                            .ok_or_else(|| invalid("timer model parameter"))?;
                        fc.emit(Inst::new(Op::LoadLocal, local, 0));
                    }
                    ComposeParamKind::Entity => {
                        fc.emit(Inst::op(Op::ReadSelfEntity));
                    }
                    _ => continue,
                }
                argc += 1;
            }
            fc.emit(Inst::new(Op::Call, argc, fn_idx));
            fc.emit(Inst::op(Op::Pop));
        } else if let Some(fn_idx) = typed {
            // The typed program holds the body; the roles above still
            // describe the system.
            fc.record_idle_requirements(body, &mut desc);
            drop(fc);
            desc.fn_idx = fn_idx;
            self.capabilities = self.capabilities.union(CapabilityMask::ECS_SYSTEMS);
            let signature = super::types::fnv1a64(enum_signature.as_bytes());
            return Ok((name, desc, signature));
        }
        if typed.is_some() {
            // The timer entry above.
        } else if let Some(fn_idx) = typed_handler {
            // The typed function takes the installation parameters and the
            // entity in declaration order; the rest it reads itself.
            let mut arg = 0u8;
            let mut argc = 0u8;
            for param in params {
                match param.kind {
                    ComposeParamKind::ModelRead(_) | ComposeParamKind::Plain(_) => {
                        fc.emit(Inst::new(Op::LoadComposeArg, arg, 0));
                        arg += 1;
                    }
                    ComposeParamKind::Entity => {
                        fc.emit(Inst::op(Op::ReadSelfEntity));
                    }
                    _ => continue,
                }
                argc += 1;
            }
            fc.emit(Inst::new(Op::Call, argc, fn_idx));
            fc.emit(Inst::op(Op::Pop));
        } else if let Some(type_id) = animation {
            fc.compile_animation_body(type_id, params, body)?;
        } else {
            fc.record_idle_requirements(body, &mut desc);
            fc.compile_block_value(body)?;
        }
        fc.emit(Inst::op(Op::Return));
        let locals = fc.local_count();
        let code = fc.finish();
        desc.fn_idx = self.add_function_checked(
            &name,
            if event_id.is_some() {
                FunctionFlags::EVENT
            } else {
                FunctionFlags::NONE
            },
            if event_id.is_some() {
                0
            } else {
                desc.init_param_count
            },
            locals,
            32,
            code,
        );
        let signature = super::types::fnv1a64(enum_signature.as_bytes());
        self.capabilities = self.capabilities.union(CapabilityMask::ECS_SYSTEMS);
        Ok((name, desc, signature))
    }
}

impl FnCompiler<'_> {
    fn compile_animation_body(
        &mut self,
        type_id: u16,
        params: &[ComposeParamIr],
        body: &syn::Block,
    ) -> Result<(), CompileError> {
        let motion_component = QueryCompRef(type_id);
        self.lowerer.capabilities = self.lowerer.capabilities.union(CapabilityMask::UI_TREE);
        let mut row = QueryParamMeta {
            items: Vec::new(),
            required: vec![motion_component],
            excluded: Vec::new(),
        };
        let entity = self.reserve_local()?;
        self.ecs.accesses.insert(motion_component, true);
        let mut motion_value = None;
        let mut entity_seen = false;
        for param in params {
            let name = param.name.to_string();
            match &param.kind {
                ComposeParamKind::Component { ty, mutable } => {
                    let comp = self.component_ref(ty)?;
                    if row.required.len() == 7 || row.required.contains(&comp) {
                        return Err(invalid(
                            "animations bind at most six distinct additional components",
                        ));
                    }
                    if let Some(previous) = self.ecs.accesses.insert(comp, *mutable)
                        && (previous || *mutable)
                    {
                        return Err(invalid(format!(
                            "conflicting animation access to '{}'",
                            type_short_name(ty)
                        )));
                    }
                    row.required.push(comp);
                    self.ecs.rows.insert(
                        name,
                        QueryRowBinding {
                            entity_local: entity,
                            item: QueryItem {
                                comp,
                                mutable: *mutable,
                                optional: false,
                            },
                        },
                    );
                }
                ComposeParamKind::Entity => {
                    if core::mem::replace(&mut entity_seen, true) {
                        return Err(invalid("entity!() can appear at most once"));
                    }
                    self.ecs.row_entities.push(name.clone());
                    self.locals.insert(name, (entity, ExprTy::Entity));
                }
                ComposeParamKind::Motion => {
                    if motion_value.is_some() {
                        return Err(invalid("motion!() can appear at most once"));
                    }
                    motion_value = Some(self.alloc_local(name, ExprTy::Fixed)?);
                }
                _ => {}
            }
        }
        let done = self.reserve_local()?;
        self.emit_descriptor(&row)?;
        self.ecs.cursor_depth += 1;
        let start = self.code.len();
        self.emit(Inst::new(Op::QueryNext, 0, 0));
        self.emit(Inst::new(Op::StoreLocal, entity, 0));
        self.emit(Inst::new(Op::LoadLocal, entity, 0));
        self.emit(Inst::op(Op::IsNone));
        let end = self.emit(Inst::new(Op::JumpIfTrue, 0, 0));
        self.emit(Inst::new(Op::LoadLocal, entity, 0));
        self.emit(Inst::new(Op::LocalCompLoadField, 0, type_id));
        self.emit(Inst::new(
            Op::ReadBuiltinRes,
            1,
            BuiltinResId::DeltaTimeMs as u16,
        ));
        self.emit(Inst::op(Op::MotionAdvance));
        self.emit(Inst::new(Op::StoreLocal, done, 0));
        if let Some(value) = motion_value {
            self.emit(Inst::new(Op::StoreLocal, value, 0));
        } else {
            self.emit(Inst::op(Op::Pop));
        }

        self.animation_returns
            .push((self.ecs.cursor_depth, Vec::new()));
        let ty = self.compile_block_value(body)?;
        let (_, returns) = self.animation_returns.pop().expect("animation body");
        if ty != ExprTy::Unit || returns.iter().any(|(_, ty)| *ty != ExprTy::Unit) {
            return Err(invalid("animations return () implicitly"));
        }
        let finish_body = self.code.len();
        for (jump, _) in returns {
            self.patch_jump(jump, finish_body);
        }

        self.emit(Inst::new(Op::LoadLocal, done, 0));
        self.emit(Inst::new(Op::JumpIfFalse, 0, start as u16));
        self.emit(Inst::new(Op::LoadLocal, entity, 0));
        self.emit(Inst::new(Op::MotionRetire, 0, type_id));
        self.emit(Inst::new(Op::Jump, 0, start as u16));
        let close = self.emit(Inst::new(Op::QueryClose, 0, 0));
        self.patch_jump(end, close);
        Ok(())
    }

    pub(super) fn compile_installation_arg(
        &mut self,
        arg: &Expr,
        param: &ComposeParamIr,
    ) -> Result<ExprTy, CompileError> {
        match &param.kind {
            ComposeParamKind::ModelRead(ty) => {
                let source = match arg {
                    Expr::MethodCall(call) if call.method == "clone" && call.args.is_empty() => {
                        call.receiver.as_ref()
                    }
                    _ => arg,
                };
                let name = path_name(source)
                    .ok_or_else(|| invalid("expected a model parameter or its clone"))?;
                let expected = type_short_name(ty);
                let (aux, index) = match self
                    .compose_env
                    .as_ref()
                    .and_then(|env| env.model_params.get(&name))
                {
                    Some(ModelBinding::Local(model)) if *model == expected => {
                        (0, u16::from(self.lowerer.models[model].slot_index))
                    }
                    Some(ModelBinding::Host(model, index)) if *model == expected => (1, *index),
                    _ => {
                        return Err(invalid(format!(
                            "expected a Model binding of type `{expected}`"
                        )));
                    }
                };
                self.emit(Inst::new(Op::ReadModelBinding, aux, index));
                Ok(ExprTy::Unknown)
            }
            ComposeParamKind::Plain(ty) => {
                let expected = self.lowerer.resolve_expr_ty(&type_short_name(ty));
                let actual = self.compile_expr(arg)?;
                if actual != expected
                    && actual != ExprTy::Unknown
                    && !matches!(
                        (actual, expected),
                        (ExprTy::I32, ExprTy::U32 | ExprTy::Fixed) | (ExprTy::U32, ExprTy::I32)
                    )
                {
                    return Err(invalid(
                        "installation argument type does not match its parameter",
                    ));
                }
                self.coerce_top_to(actual, expected);
                Ok(expected)
            }
            _ => Err(invalid("expected an installation parameter")),
        }
    }

    pub(super) fn is_style_sheet_initializer(&self, expr: &Expr) -> bool {
        self.ecs.setup.is_some()
            && match expr {
                Expr::MethodCall(call) => self.is_style_sheet_initializer(&call.receiver),
                Expr::Paren(paren) => self.is_style_sheet_initializer(&paren.expr),
                expr => is_style_sheet_constructor(expr),
            }
    }

    pub(super) fn compile_style_sheet(&mut self, expr: &Expr) -> Result<(), CompileError> {
        match expr {
            Expr::Paren(paren) => self.compile_style_sheet(&paren.expr),
            Expr::MethodCall(call) if call.method == "class" => {
                self.compile_style_sheet(&call.receiver)?;
                self.compile_style_class(call)
            }
            _ if is_style_sheet_constructor(expr) => {
                self.emit(Inst::op(Op::SetupNewStyleSheet));
                Ok(())
            }
            _ => {
                let local = path_name(expr)
                    .and_then(|name| self.locals.get(&name))
                    .filter(|(_, ty)| *ty == ExprTy::StyleSheet)
                    .map(|(slot, _)| *slot)
                    .ok_or_else(|| invalid("expected StyleSheet::new()/default(), a .class(...) chain, or a local StyleSheet populated with .set(...); dynamic bind_class is unsupported"))?;
                self.emit(Inst::new(Op::LoadLocal, local, 0));
                Ok(())
            }
        }
    }

    fn compile_style_class(&mut self, call: &ExprMethodCall) -> Result<(), CompileError> {
        if call.args.len() != 2 {
            return Err(invalid("expected a class name and constant style preset"));
        }
        let name = &call.args[0];
        let preset = &call.args[1];
        let env = self.compose_env.as_ref().expect("installer environment");
        let name = self
            .lowerer
            .try_eval_str(name, env)
            .ok_or_else(|| invalid("style class names must be constant strings"))?;
        let preset = path_name(preset)
            .and_then(|name| {
                self.lowerer
                    .consts
                    .get(&qualify_local(&self.module_path, &name))
                    .cloned()
            })
            .or_else(|| self.lowerer.eval_const_with_env(preset, env).ok());
        let Some(ConstValue::StylePreset(preset)) = preset else {
            return Err(invalid(
                "style class rules require a constant StylePreset or inline style!(...)",
            ));
        };
        let name_idx = self.lowerer.builder.add_str(&name);
        let mut ops = vec![BlueprintOp::StyleClass { name_idx }];
        self.lowerer.lower_class_style_ir(&preset, &mut ops)?;
        ops.push(BlueprintOp::End);
        let descriptor = self.lowerer.add_blueprint_checked(ops);
        self.emit(Inst::new(Op::SetupAddStyleClass, 0, descriptor));
        Ok(())
    }

    pub(super) fn compile_setup_registration(
        &mut self,
        call: &ExprMethodCall,
    ) -> Result<bool, CompileError> {
        let Some(receiver) = path_name(&call.receiver) else {
            return Ok(false);
        };
        if self.ecs.setup.as_deref() != Some(receiver.as_str()) {
            let Some(&(slot, ExprTy::StyleSheet)) = self.locals.get(&receiver) else {
                return Ok(false);
            };
            if call.method != "set" {
                return Err(invalid(
                    "local StyleSheet rules require .set(name, constant_style); dynamic bind_class is unsupported",
                ));
            }
            self.emit(Inst::new(Op::LoadLocal, slot, 0));
            self.compile_style_class(call)?;
            self.emit(Inst::op(Op::Pop));
            return Ok(true);
        }
        let (factory, op, timer) = match call.method.to_string().as_str() {
            "with_widget" => {
                let declared = call
                    .args
                    .first()
                    .filter(|_| call.args.len() == 1)
                    .and_then(super::registered_view)
                    .is_some_and(|name| self.lowerer.is_niche(&name));
                let is_typed_view = self.lowerer.typed.is_some()
                    && call.args.len() == 1
                    && is_view_factory_call(&call.args[0]);
                if !declared && !is_typed_view {
                    return Err(invalid(
                        "VM installers register only a module's `ui!(compose Name)` or `#[view]` with with_widget",
                    ));
                }
                return Ok(true);
            }
            "add_view" | "with_view" if self.lowerer.typed.is_some() => {
                let valid = call.args.len() == 1
                    && (is_view_factory_call(&call.args[0])
                        || matches!(&call.args[0], Expr::Path(_)));
                if !valid {
                    return Err(invalid(
                        "VM installers register views with `my_view::view()` or `my_view`",
                    ));
                }
                return Ok(true);
            }
            "with_style_sheet" => {
                let mut args = call.args.iter();
                let sheet = args
                    .next()
                    .filter(|_| args.len() == 0)
                    .ok_or_else(|| invalid("with_style_sheet requires one StyleSheet"))?;
                self.compile_style_sheet(sheet)?;
                self.emit(Inst::op(Op::SetupInstallStyleSheet));
                return Ok(true);
            }
            "add_system" => ("system", Op::SetupAddSystem, false),
            "add_timer" => ("timer", Op::SetupAddTimer, true),
            _ => {
                return Err(invalid(
                    "VM installers support add_system, add_timer, and with_style_sheet registrations",
                ));
            }
        };
        let Some((name, constructor)) = call
            .args
            .first()
            .filter(|_| call.args.len() == 1)
            .and_then(|arg| named_factory(arg, factory))
        else {
            return Err(invalid(format!(
                "expected a local #[{factory}] function factory"
            )));
        };
        let key = qualify_local(&self.module_path, &name);
        let (index, _, params) = self
            .lowerer
            .scheduled_functions
            .get(&key)
            .filter(|(_, is_timer, _)| *is_timer == timer)
            .cloned()
            .ok_or(CompileError::UndefinedSymbol { name: key })?;
        let params = installation_params(&params);
        if params.clone().count() != constructor.args.len() {
            return Err(invalid("wrong number of scheduled registration arguments"));
        }
        for (arg, param) in constructor.args.iter().zip(params) {
            self.compile_installation_arg(arg, param)?;
        }
        self.emit(Inst::new(op, constructor.args.len() as u8, index));
        Ok(true)
    }

    fn record_idle_requirements(&self, body: &syn::Block, desc: &mut SystemDesc) {
        // Only skip when all top-level work is inside query loops. Taking
        // the common requirements preserves independently populated queries.
        let mut stmts = body.stmts.iter();
        let query = |stmt: &syn::Stmt| -> Option<&QueryParamMeta> {
            let syn::Stmt::Expr(Expr::ForLoop(loop_expr), _) = stmt else {
                return None;
            };
            self.ecs.queries.get(&path_name(&loop_expr.expr)?)
        };
        let Some(first) = stmts.next().and_then(query) else {
            return;
        };
        for component in &first.required {
            if !stmts
                .clone()
                .all(|stmt| query(stmt).is_some_and(|q| q.required.contains(component)))
            {
                continue;
            }
            if let Some(builtin) = BuiltinCompId::from_wire(component.0) {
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
                *slot = component.0;
                desc.required_local_count += 1;
            }
        }
    }
}

fn is_view_factory_call(expr: &Expr) -> bool {
    let Expr::Call(call) = expr else {
        return false;
    };
    if !call.args.is_empty() {
        return false;
    }
    let Expr::Path(path) = call.func.as_ref() else {
        return false;
    };
    path.path.segments.len() >= 2
        && path
            .path
            .segments
            .last()
            .is_some_and(|seg| seg.ident == "view")
}
