//! Resolve required data at the declaration, then lower only missing defaults
//! at each widget. A module never needs to know a native type's own rules.
use super::Cx;
use super::expr::{FnCx, mk};
use crate::diag::{Span, codes};
use crate::hir::{DefId, ItemNode};
use crate::thir::{Callee, CompRef, Expr, ExprKind, LocalId, NativeComp, Ty, UnOp};

impl Cx<'_> {
    pub(super) fn component_ref(&self, ty: &Ty) -> Option<CompRef> {
        match ty {
            Ty::Adt(id) if self.def(*id).attrs.component => Some(CompRef::Local(*id)),
            Ty::Extern(x) => {
                let entry = self.catalog.find_component(x.namespace, x.desc.name)?;
                Some(CompRef::Native(NativeComp {
                    namespace: entry.namespace,
                    id: entry.id.unwrap_or(0),
                    desc: entry.item,
                }))
            }
            _ => None,
        }
    }

    pub(super) fn collect_component_rules(&mut self) {
        for id in self.krate.user_ids() {
            let def = self.def(id);
            let ItemNode::Struct(s) = &def.node else {
                continue;
            };
            if !def.attrs.component {
                continue;
            }
            if let syn::Fields::Named(fields) = &s.fields {
                for field in &fields.named {
                    if crate::component::is_input(field)
                        && let Err(e) =
                            crate::component::check_input_name(field.ident.as_ref().unwrap())
                    {
                        self.error(
                            codes::UNSUPPORTED_ITEM,
                            Span::of(def.file, e.span()),
                            e.to_string(),
                        );
                    }
                }
                match crate::component::constraint::members(fields) {
                    Ok(members) if !members.is_empty() => {
                        self.constraints.insert(id, members.into());
                    }
                    Err(err) => {
                        self.error(
                            codes::UNSUPPORTED_ITEM,
                            Span::of(def.file, err.span()),
                            err.to_string(),
                        );
                    }
                    _ => {}
                }
            }
            let Some(attr) = s.attrs.iter().find(|a| {
                a.path()
                    .segments
                    .last()
                    .is_some_and(|s| s.ident == "component")
            }) else {
                continue;
            };
            let types = match crate::component::options(
                crate::module::attribute_arguments(attr),
                &s.ident,
                &s.generics,
            ) {
                Ok(o) => {
                    if let Some(rule) = o.default_style {
                        self.component_styles.insert(id, rule);
                    }
                    if o.required.is_empty() {
                        continue;
                    }
                    o.required
                }
                Err(err) => {
                    self.error(
                        codes::UNSUPPORTED_ITEM,
                        Span::of(def.file, err.span()),
                        err.to_string(),
                    );
                    continue;
                }
            };
            let mut required = Vec::new();
            for syntax in types {
                let span = Span::of_node(def.file, &syntax);
                let ty = self.lower_ty(def.module, None, &syntax, def.file, None);
                if ty == Ty::Error {
                    continue;
                }
                let Some(target) = self.component_ref(&ty) else {
                    self.error(
                        codes::UNSUPPORTED_ITEM,
                        span,
                        format!("`{}` is not a component", self.ty_name(&ty)),
                    );
                    continue;
                };
                if target == CompRef::Local(id) {
                    self.error(
                        codes::UNSUPPORTED_ITEM,
                        span,
                        "a component cannot require itself",
                    );
                    continue;
                }
                if required.iter().any(|&(other, _)| target == other) {
                    self.error(
                        codes::UNSUPPORTED_ITEM,
                        span,
                        "duplicate required component",
                    );
                    continue;
                }
                let has_default = match &ty {
                    Ty::Extern(x) => self.extern_method(x, "default").is_some(),
                    _ => self.implements(&ty, "Default"),
                };
                if !has_default {
                    self.error(
                        codes::NO_METHOD,
                        span,
                        format!(
                            "required component `{}` does not implement `Default`",
                            self.ty_name(&ty)
                        ),
                    );
                    continue;
                }
                required.push((target, span));
            }
            self.requirements.insert(id, required);
        }
    }
}

impl FnCx<'_, '_> {
    // Retain direct edges for a dynamic insertion. A present intermediate
    // component stops that branch, so flattening all the targets is incorrect.
    pub(super) fn command_requirements(
        &mut self,
        root: DefId,
    ) -> Vec<crate::thir::CommandRequirement> {
        if !self.cx.requirements.contains_key(&root) {
            return Vec::new();
        }
        let mut queue = vec![root];
        let mut index = 0;
        let mut rules = Vec::new();
        while index < queue.len() {
            let source = queue[index];
            index += 1;
            let Some(deps) = self.cx.requirements.get(&source) else {
                continue;
            };
            if deps.len() > usize::from(u8::MAX) {
                self.error(
                    codes::UNSUPPORTED_ITEM,
                    self.cx.def(source).span,
                    "a deferred insertion supports at most 255 direct requirements",
                );
                continue;
            }
            for i in 0..deps.len() {
                let (target, span) = self.cx.requirements[&source][i];
                if let CompRef::Local(id) = target
                    && !queue.contains(&id)
                {
                    queue.push(id);
                }
                if let Some(default) = self.default_of(&self.component_ty(target), span) {
                    rules.push(crate::thir::CommandRequirement {
                        source,
                        target,
                        default,
                    });
                }
            }
        }
        rules
    }

    pub(super) fn complete_components(
        &mut self,
        components: &mut Vec<(DefId, Expr)>,
        entity: LocalId,
        steps: &mut Vec<Expr>,
    ) {
        if self.cx.requirements.is_empty() || components.is_empty() {
            return;
        }
        // Expand each source in declaration order. The explicit locals
        // and any newly inserted defaults are the visited set for cycles.
        let mut pending = Vec::new();
        for &(id, _) in components.iter().rev() {
            if let Some(deps) = self.cx.requirements.get(&id) {
                pending.extend(deps.iter().rev().copied());
            }
        }
        let mut native = Vec::new();
        while let Some((target, span)) = pending.pop() {
            match target {
                CompRef::Local(id) => {
                    if components.iter().any(|(other, _)| *other == id) {
                        continue;
                    }
                    if let Some(value) = self.default_of(&Ty::Adt(id), span) {
                        components.push((id, value));
                        if let Some(deps) = self.cx.requirements.get(&id) {
                            pending.extend(deps.iter().rev().copied());
                        }
                    }
                }
                CompRef::Native(c) => {
                    if native.contains(&c) || directly_attached(steps, c, entity) {
                        continue;
                    }
                    native.push(c);
                    if let Some(step) = self.require_native(c, entity, span) {
                        steps.push(step);
                    }
                }
            }
        }
    }

    // A host construction step may have supplied the component even when
    // the module did not attach it. Evaluate Default only on the missing arm.
    fn require_native(&mut self, c: NativeComp, entity: LocalId, span: Span) -> Option<Expr> {
        let comp = CompRef::Native(c);
        let default = self.default_of(&self.component_ty(comp), span)?;
        let attach = self.attach_value_in(c.namespace, c.desc.name, default, entity, span)?;
        let has = mk(ExprKind::HasComponent { entity, comp }, Ty::Bool, span);
        Some(mk(
            ExprKind::If {
                cond: Box::new(mk(
                    ExprKind::Unary(UnOp::Not, Box::new(has)),
                    Ty::Bool,
                    span,
                )),
                then: Box::new(attach),
                otherwise: None,
            },
            Ty::Unit,
            span,
        ))
    }
}

// A known attachment needs neither a presence query nor a default import.
fn directly_attached(steps: &[Expr], c: NativeComp, entity: LocalId) -> bool {
    steps.iter().any(|step| {
        let ExprKind::Call { callee: Callee::Native { namespace, item: mirui_schema::api::CallableRef::ComponentAttach(desc), .. }, args } = &step.kind else {
            return false;
        };
        *namespace == c.namespace && desc.name == c.desc.name
            && matches!(args.first().map(|arg| &arg.kind), Some(ExprKind::Local(id)) if *id == entity)
    })
}
