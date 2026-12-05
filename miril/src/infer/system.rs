//! `#[system]` functions: `query!` parameters and the loops over them.
//! A `model!` parameter is an ordinary `&mut` parameter of the model, as
//! are an event handler's `entity!()` and installation parameters.
//!
//! A query parameter is no value: `for row in query` visits each matching
//! entity, and a component of the row names that component on the entity
//! (a reference to it, which code generation addresses field by field).

use syn::ext::IdentExt;

use super::expr::{FnCx, err_expr, mk};
use crate::compose::{ComposeParamKind, QueryItemIr, parse_role_type};
use crate::diag::{Span, codes};
use crate::hir::DefId;
use crate::thir::*;

/// One `query!` parameter.
#[derive(Clone, Debug)]
pub(crate) struct QueryBinding {
    /// Per item, the component and whether it is borrowed mutably; `None`
    /// for `Entity`.
    items: Vec<Option<(CompRef, bool)>>,
    filter: QueryFilter,
}

/// A name bound to a component of the current query row.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RowAlias {
    entity: LocalId,
    comp: CompRef,
    mutable: bool,
}

impl FnCx<'_, '_> {
    /// Bind the `query!`, `res!` and `commands!` parameters of a
    /// `#[system]`; the result reads the resources when the system starts.
    pub(crate) fn bind_system_params(
        &mut self,
        inputs: &syn::punctuated::Punctuated<syn::FnArg, syn::Token![,]>,
    ) -> Vec<Stmt> {
        let mut prologue = Vec::new();
        for input in inputs {
            let syn::FnArg::Typed(pt) = input else {
                continue;
            };
            let span = self.span(&pt.ty);
            let q = match parse_role_type(&pt.ty) {
                Ok(ComposeParamKind::Query(q)) => q,
                Ok(ComposeParamKind::Commands) => {
                    if let syn::Pat::Ident(name) = pt.pat.as_ref() {
                        self.commands.push(name.ident.unraw().to_string());
                    }
                    continue;
                }
                Ok(ComposeParamKind::ResourceRead(ty)) => {
                    prologue.extend(self.read_resource(&pt.pat, &ty, span));
                    continue;
                }
                Ok(ComposeParamKind::Event(ty)) => {
                    prologue.extend(self.read_event(&pt.pat, &ty, span));
                    continue;
                }
                // A `model!` is an ordinary parameter of the function.
                _ => continue,
            };
            let syn::Pat::Ident(name) = pt.pat.as_ref() else {
                self.error(
                    codes::UNSUPPORTED_PATTERN,
                    span,
                    "a `query!` parameter is bound to a name",
                );
                continue;
            };
            let mut items = Vec::new();
            let mut required = Vec::new();
            for item in &q.items {
                match item {
                    QueryItemIr::Entity(_) => items.push(None),
                    QueryItemIr::Component { ty, mutable, .. } => {
                        let Some(comp) = self.component(ty) else {
                            continue;
                        };
                        if !required.contains(&comp) {
                            required.push(comp);
                        }
                        items.push(Some((comp, *mutable)));
                    }
                }
            }
            for ty in q.with_types() {
                if let Some(comp) = self.component(ty)
                    && !required.contains(&comp)
                {
                    required.push(comp);
                }
            }
            let excluded = q
                .without_types()
                .filter_map(|t| self.component(t))
                .collect();
            if required.is_empty() {
                self.error(
                    codes::UNSUPPORTED_ITEM,
                    span,
                    "a query names at least one component it requires",
                );
                continue;
            }
            self.queries.push((
                name.ident.unraw().to_string(),
                QueryBinding {
                    items,
                    filter: QueryFilter { required, excluded },
                },
            ));
        }
        prologue
    }

    /// `let name = <resource>;` for `name: res!(T)`: native code reads the
    /// resource in place, and nothing changes it while a system runs.
    fn read_resource(&mut self, pat: &syn::Pat, ty: &syn::Type, span: Span) -> Option<Stmt> {
        let name = match ty {
            syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.unraw().to_string()),
            _ => None,
        };
        let found = name.as_deref().and_then(|name| {
            self.cx.catalog.descriptions().iter().find_map(|d| {
                let r = d.resources.iter().find(
                    |r| matches!(&r.ty, mirui_schema::api::TyRef::Named(p) if p.name == name),
                )?;
                let entry = self.cx.catalog.find_resource(d.namespace, name)?;
                Some((r, entry))
            })
        });
        let Some((r, entry)) = found else {
            self.error(
                codes::UNKNOWN_EXTERN,
                span,
                "this resource is missing from the API catalog",
            );
            return None;
        };
        let rty = self.cx.ty_from_ref(&r.ty, span);
        let init = mk(
            ExprKind::Call {
                callee: Callee::Native {
                    namespace: entry.namespace,
                    id: entry.id.unwrap_or(0),
                    item: mirui_schema::api::CallableRef::ResourceGet(entry.item),
                },
                args: Vec::new(),
            },
            rty.clone(),
            span,
        );
        let pat = self.pat(pat, &rty);
        Some(Stmt::Let {
            pat,
            init: Some(init),
            otherwise: None,
            span,
        })
    }

    /// `let name = <payload>;` for `name: event!(T)`, the event being
    /// dispatched: one the module declares, or one the API catalog
    /// describes.
    fn read_event(&mut self, pat: &syn::Pat, ty: &syn::Type, span: Span) -> Option<Stmt> {
        let name = match ty {
            syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.unraw().to_string()),
            _ => None,
        };
        let local = matches!(ty, syn::Type::Path(p) if p.path.get_ident().is_some())
            && name.as_deref().is_some_and(|n| self.module_event_named(n));
        if local {
            let Ty::Adt(id) = self.lower_ty(ty) else {
                return None;
            };
            let init = mk(ExprKind::ModuleEvent(id), Ty::Adt(id), span);
            let pat = self.pat(pat, &Ty::Adt(id));
            return Some(Stmt::Let {
                pat,
                init: Some(init),
                otherwise: None,
                span,
            });
        }
        let found = name.as_deref().and_then(|name| {
            self.cx
                .catalog
                .descriptions()
                .iter()
                .find_map(|d| self.cx.catalog.find_event(d.namespace, name))
        });
        let Some(entry) = found else {
            self.error(
                codes::UNKNOWN_EXTERN,
                span,
                "this event is missing from the API catalog",
            );
            return None;
        };
        let pty = self.cx.ty_from_ref(&entry.item.payload, span);
        let init = mk(
            ExprKind::Call {
                callee: Callee::Native {
                    namespace: entry.namespace,
                    id: entry.id.unwrap_or(0),
                    item: mirui_schema::api::CallableRef::EventPayload(entry.item),
                },
                args: Vec::new(),
            },
            pty.clone(),
            span,
        );
        let pat = self.pat(pat, &pty);
        Some(Stmt::Let {
            pat,
            init: Some(init),
            otherwise: None,
            span,
        })
    }

    /// Whether this file declares the `#[event]` struct `name`.
    fn module_event_named(&self, name: &str) -> bool {
        self.cx
            .krate
            .defs
            .iter()
            .any(|d| d.attrs.event && d.name == name && d.file == self.file)
    }

    /// A method call on a `commands!` parameter, if `m` is one.
    pub(crate) fn command_call(&mut self, m: &syn::ExprMethodCall) -> Option<Expr> {
        let syn::Expr::Path(p) = m.receiver.as_ref() else {
            return None;
        };
        let name = p.path.get_ident()?.unraw().to_string();
        if self.lookup_local(&name).is_some() || !self.commands.contains(&name) {
            return None;
        }
        let span = self.span(m);
        let entity_ty = self.entity_ty(span)?;
        let method = m.method.unraw().to_string();
        let turbofish: Vec<&syn::Type> = m
            .turbofish
            .iter()
            .flat_map(|t| &t.args)
            .filter_map(|a| match a {
                syn::GenericArgument::Type(t) => Some(t),
                _ => None,
            })
            .collect();
        let args: Vec<&syn::Expr> = m.args.iter().collect();
        let op = match (method.as_str(), args.as_slice(), turbofish.as_slice()) {
            ("despawn", [_], []) => CommandOp::Despawn,
            ("remove", [_], [ty]) => match self.local_component(ty) {
                Some(comp) => CommandOp::Remove(comp),
                None => return Some(err_expr(span)),
            },
            ("insert" | "emit", [_, value], []) => {
                let emit = method == "emit";
                let value = self.expr(value, None);
                let vty = self.shallow(&value.ty);
                let comp = match vty {
                    Ty::Adt(id) if emit && self.cx.def(id).attrs.event => id,
                    Ty::Adt(id) if !emit && self.cx.def(id).attrs.component => id,
                    Ty::Error => return Some(err_expr(span)),
                    other => {
                        let shown = self.show(&other);
                        self.error(
                            codes::UNSUPPORTED_ITEM,
                            value.span,
                            if emit {
                                format!("`{shown}` is not an `#[event]` struct of this module")
                            } else {
                                format!("`{shown}` is not a `#[component]` struct of this module")
                            },
                        );
                        return Some(err_expr(span));
                    }
                };
                let entity = self.expr(args[0], Some(&entity_ty));
                let entity = self.coerce(entity, &entity_ty);
                return Some(mk(
                    ExprKind::Command {
                        op: if emit {
                            CommandOp::Emit(comp)
                        } else {
                            CommandOp::Insert(comp)
                        },
                        args: vec![entity, value],
                    },
                    Ty::Unit,
                    span,
                ));
            }
            _ => {
                self.error(
                    codes::UNSUPPORTED_ITEM,
                    span,
                    format!("`commands` has no `{method}` that typed code runs"),
                );
                return Some(err_expr(span));
            }
        };
        let entity = self.expr(args[0], Some(&entity_ty));
        let entity = self.coerce(entity, &entity_ty);
        Some(mk(
            ExprKind::Command {
                op,
                args: vec![entity],
            },
            Ty::Unit,
            span,
        ))
    }

    /// The `#[component]` struct `ty` names.
    fn local_component(&mut self, ty: &syn::Type) -> Option<DefId> {
        match self.component(ty)? {
            CompRef::Local(id) => Some(id),
            CompRef::Native(c) => {
                let span = self.span(ty);
                self.error(
                    codes::UNSUPPORTED_ITEM,
                    span,
                    format!(
                        "`{}` is a described component; typed code queries it but does not stage it",
                        c.desc.name
                    ),
                );
                None
            }
        }
    }

    /// The component `ty` names: a `#[component]` struct of the module or a
    /// component a native API describes.
    fn component(&mut self, ty: &syn::Type) -> Option<CompRef> {
        let span = self.span(ty);
        let t = self.lower_ty(ty);
        match t {
            Ty::Adt(id) if self.cx.def(id).attrs.component => Some(CompRef::Local(id)),
            Ty::Extern(x) => match self.cx.catalog.find_component(x.namespace, x.desc.name) {
                Some(entry) => Some(CompRef::Native(NativeComp {
                    namespace: entry.namespace,
                    id: entry.id.unwrap_or(0),
                    desc: entry.item,
                })),
                None => {
                    self.error(
                        codes::UNSUPPORTED_ITEM,
                        span,
                        format!("`{}` is not a described component", x.desc.name),
                    );
                    None
                }
            },
            Ty::Error => None,
            other => {
                let shown = self.show(&other);
                self.error(
                    codes::UNSUPPORTED_ITEM,
                    span,
                    format!("`{shown}` is not a `#[component]` struct of this module"),
                );
                None
            }
        }
    }

    /// The type a row of component `comp` refers to.
    fn component_ty(&self, comp: CompRef) -> Ty {
        match comp {
            CompRef::Local(id) => Ty::Adt(id),
            CompRef::Native(c) => match self.cx.catalog.find_type(c.namespace, c.desc.name) {
                Some(desc) => self.cx.extern_ty(c.namespace, desc),
                None => Ty::Error,
            },
        }
    }

    /// `for pat in query` over a `query!` parameter, if `f` is one.
    pub(crate) fn query_loop(&mut self, f: &syn::ExprForLoop) -> Option<Expr> {
        let syn::Expr::Path(p) = f.expr.as_ref() else {
            return None;
        };
        let name = p.path.get_ident()?.unraw().to_string();
        if self.lookup_local(&name).is_some() {
            return None;
        }
        let binding = self
            .queries
            .iter()
            .rev()
            .find(|(n, _)| *n == name)?
            .1
            .clone();
        let span = self.span(f);
        let Some(entity_ty) = self.entity_ty(span) else {
            return Some(err_expr(span));
        };
        let entity = self.new_local("<entity>", entity_ty, false, span);
        let label = f.label.as_ref().map(|l| l.name.ident.unraw().to_string());
        let label = self.push_loop(label, None);
        self.scopes.push(Vec::new());
        self.bind_row(&f.pat, &binding.items, entity);
        let body = self.block(&f.body, Some(&Ty::Unit));
        let body = self.coerce(body, &Ty::Unit);
        self.scopes.pop();
        self.labels.pop();
        Some(mk(
            ExprKind::Query {
                filter: binding.filter,
                entity,
                label,
                body: Box::new(body),
            },
            Ty::Unit,
            span,
        ))
    }

    fn entity_ty(&mut self, span: Span) -> Option<Ty> {
        match self.cx.catalog.find_type("mirui", "Entity") {
            Some(desc) => Some(self.cx.extern_ty("mirui", desc)),
            None => {
                self.error(
                    codes::UNKNOWN_EXTERN,
                    span,
                    "`Entity` is missing from the API catalog",
                );
                None
            }
        }
    }

    /// Bind the names of a query row pattern: `Entity` items to the
    /// entity, component items to the component on it.
    fn bind_row(&mut self, pat: &syn::Pat, items: &[Option<(CompRef, bool)>], entity: LocalId) {
        let span = self.span(pat);
        match (pat, items) {
            (syn::Pat::Wild(_), _) => {}
            (syn::Pat::Tuple(t), _) if t.elems.len() == items.len() && items.len() > 1 => {
                for (p, item) in t.elems.iter().zip(items) {
                    self.bind_row(p, std::slice::from_ref(item), entity);
                }
            }
            (syn::Pat::Ident(pi), [item]) if pi.subpat.is_none() && pi.by_ref.is_none() => {
                let name = pi.ident.unraw().to_string();
                match item {
                    None => self.bind_name(&name, entity),
                    Some((comp, mutable)) => {
                        let ty = Ty::Ref(*mutable, Box::new(self.component_ty(*comp)));
                        let id = self.new_local(&name, ty, false, span);
                        self.rows.insert(
                            id,
                            RowAlias {
                                entity,
                                comp: *comp,
                                mutable: *mutable,
                            },
                        );
                        self.bind_name(&name, id);
                    }
                }
            }
            _ => self.error(
                codes::UNSUPPORTED_PATTERN,
                span,
                "a query row binds a name, `_` or a tuple with one entry per query item",
            ),
        }
    }

    /// The component a row name stands for, read at each use.
    pub(crate) fn row_expr(&self, id: LocalId, span: Span) -> Option<Expr> {
        let row = self.rows.get(&id)?;
        Some(mk(
            ExprKind::ComponentRow {
                entity: row.entity,
                comp: row.comp,
            },
            Ty::Ref(row.mutable, Box::new(self.component_ty(row.comp))),
            span,
        ))
    }
}
