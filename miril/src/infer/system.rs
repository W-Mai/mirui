//! `#[system]` functions: `query!` parameters and the loops over them.
//! A `model!` parameter is an ordinary `&mut` parameter of the model, as
//! are an event handler's `entity!()` and installation parameters.
//!
//! A query parameter is no value: `for row in query` visits each matching
//! entity, and a component of the row names that component on the entity
//! (a reference to it, which code generation addresses field by field).

use syn::ext::IdentExt;
use syn::spanned::Spanned;

use super::expr::{FnCx, err_expr, mk};
use crate::compose::{ComposeParamKind, QueryItemIr, parse_role_type};
use crate::diag::{Diagnostic, Span, codes};
use crate::thir::*;

/// One component item of a `query!` parameter.
#[derive(Clone, Copy, Debug)]
pub(crate) struct QueryRowItem {
    pub(crate) comp: CompRef,
    pub(crate) mutable: bool,
    pub(crate) optional: bool,
}

/// One `query!` parameter.
#[derive(Clone, Debug)]
pub(crate) struct QueryBinding {
    /// Per item, the component and whether it is borrowed mutably or optional;
    /// `None` for `Entity`.
    pub(crate) items: Vec<Option<QueryRowItem>>,
    pub(crate) filter: QueryFilter,
}

/// A name bound to a component of the current query row.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RowAlias {
    entity: LocalId,
    comp: CompRef,
    mutable: bool,
    optional: bool,
}

impl RowAlias {
    /// A component row alias bound to `entity`.
    pub(crate) fn new(entity: LocalId, comp: CompRef, mutable: bool) -> Self {
        Self {
            entity,
            comp,
            mutable,
            optional: false,
        }
    }

    /// The read-only row a native call lends (`ctx.style()`), on the entity
    /// in `entity`.
    pub(crate) fn lent(entity: LocalId, comp: CompRef) -> Self {
        Self::new(entity, comp, false)
    }
}

impl FnCx<'_, '_> {
    /// Bind the `query!`, `res!` and `commands!` parameters of a
    /// `#[system]`; the result reads the resources when the system starts.
    pub(crate) fn bind_system_params(
        &mut self,
        inputs: &syn::punctuated::Punctuated<syn::FnArg, syn::Token![,]>,
    ) -> Vec<Stmt> {
        let mut prologue = Vec::new();
        // The components the queries borrow, in order: native code refuses
        // to add a system that borrows one mutably and again elsewhere.
        let mut accesses: Vec<(CompRef, bool, Span)> = Vec::new();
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
                    prologue.extend(self.read_resource(&pt.pat, &ty, false, span));
                    continue;
                }
                Ok(ComposeParamKind::ResourceOptional(ty)) => {
                    prologue.extend(self.read_resource(&pt.pat, &ty, true, span));
                    continue;
                }
                Ok(ComposeParamKind::ResourceMut(ty)) => {
                    self.bind_resource_mut(&pt.pat, &ty, span);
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
            let mut required: Vec<QueryComponent> = Vec::new();
            for item in &q.items {
                match item {
                    QueryItemIr::Entity(_) => items.push(None),
                    QueryItemIr::Component {
                        ty,
                        mutable,
                        optional,
                    } => {
                        let Some(comp) = self.component(ty) else {
                            continue;
                        };
                        if !*optional && !required.iter().any(|c| c.comp == comp) {
                            required.push(QueryComponent {
                                comp,
                                span: self.span(ty),
                            });
                        }
                        accesses.push((comp, *mutable, span));
                        items.push(Some(QueryRowItem {
                            comp,
                            mutable: *mutable,
                            optional: *optional,
                        }));
                    }
                }
            }
            for ty in q.with_types() {
                if let Some(comp) = self.component(ty)
                    && !required.iter().any(|c| c.comp == comp)
                {
                    required.push(QueryComponent {
                        comp,
                        span: self.span(ty),
                    });
                }
            }
            let excluded = q
                .without_types()
                .filter_map(|t| {
                    self.component(t).map(|comp| QueryComponent {
                        comp,
                        span: self.span(t),
                    })
                })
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
        for (i, &(comp, mutable, _)) in accesses.iter().enumerate() {
            let Some(&(_, _, span)) = accesses[i + 1..]
                .iter()
                .find(|(c, m, _)| *c == comp && (mutable || *m))
            else {
                continue;
            };
            let shown = self.show(&self.component_ty(comp));
            self.push_diag(
                crate::diag::Diagnostic::error(
                    codes::UNSUPPORTED_ITEM,
                    span,
                    format!("conflicting access to `{shown}`: it is borrowed mutably and again"),
                )
                .note("native code panics when a system with conflicting access is added")
                .help("take the component once, in one `query!`, and read it from there"),
            );
            break;
        }
        prologue
    }

    /// `let name = &<resource>;` for `name: res!(T)`: native code reads the
    /// resource in place through a `&T`, and nothing changes it while a
    /// system runs. With `optional` (`res!(optional T)`), an `Option<&T>`
    /// that is `None` when the world has no such resource.
    pub(crate) fn read_resource(
        &mut self,
        pat: &syn::Pat,
        ty: &syn::Type,
        optional: bool,
        span: Span,
    ) -> Vec<Stmt> {
        let Some((r, entry)) = self.described_resource(ty, span) else {
            return Vec::new();
        };
        let mut rty = self.cx.ty_from_ref(&r.ty, span);
        let get = entry.id.unwrap_or(0);
        let (id, item) = if optional {
            rty = Ty::Option(Box::new(rty));
            // `ResourceSet` of a writable resource, then `ResourceTryGet`.
            (
                get + 1 + u16::from(r.writable),
                mirui_schema::api::CallableRef::ResourceTryGet(entry.item),
            )
        } else {
            (get, mirui_schema::api::CallableRef::ResourceGet(entry.item))
        };
        let init = mk(
            ExprKind::Call {
                callee: Callee::Native {
                    namespace: entry.namespace,
                    id,
                    item,
                },
                args: Vec::new(),
            },
            rty,
            span,
        );
        // The value read, and the reference the parameter names.
        let name = self.fresh_ident("resource");
        let (read, _) = self.temp_stmt(&name, init, false);
        let sp = pat.span();
        let reference: syn::Expr = if optional {
            syn::parse_quote_spanned!(sp=> match &#name { Some(r) => Some(r), None => None })
        } else {
            syn::parse_quote_spanned!(sp=> &#name)
        };
        let value = self.expr(&reference, None);
        let pat = self.pat(pat, &value.ty);
        vec![
            read,
            Stmt::Let {
                pat,
                init: Some(value),
                otherwise: None,
            },
        ]
    }

    /// The resource `ty` names in the API catalog, with the entry of its
    /// `ResourceGet` callable.
    fn described_resource(
        &mut self,
        ty: &syn::Type,
        span: Span,
    ) -> Option<(
        &'static mirui_schema::api::ResourceDesc,
        mirui_schema::api::CatalogEntry<&'static mirui_schema::api::ResourceDesc>,
    )> {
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
        if found.is_none() {
            self.error(
                codes::UNKNOWN_EXTERN,
                span,
                "this resource is missing from the API catalog",
            );
        }
        found
    }

    /// `name: res!(mut T)`: `name` stands for the resource itself, read
    /// and written in place through its described callables, as native
    /// code changes it through `ResMut`.
    fn bind_resource_mut(&mut self, pat: &syn::Pat, ty: &syn::Type, span: Span) {
        let Some((r, entry)) = self.described_resource(ty, span) else {
            return;
        };
        let rty = self.cx.ty_from_ref(&r.ty, span);
        if !r.writable {
            let shown = self.show(&rty);
            self.error(
                codes::UNSUPPORTED_ITEM,
                span,
                format!("`{shown}` is a read-only resource; take it as `res!({shown})`"),
            );
            return;
        }
        let syn::Pat::Ident(pi) = pat else {
            self.error(
                codes::UNSUPPORTED_PATTERN,
                span,
                "a `res!(mut ..)` parameter is bound to a name",
            );
            return;
        };
        let name = pi.ident.unraw().to_string();
        let id = self.new_local(&name, Ty::Ref(true, Box::new(rty)), false, span);
        self.resources
            .insert(id, (entry.namespace, entry.id.unwrap_or(0)));
        self.bind_name(&name, id);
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
            });
        }
        // The payload type names the event; two widgets may each describe
        // an event `ValueChanged`.
        let resolves = match ty {
            syn::Type::Path(p) => {
                let segs: Vec<String> = p
                    .path
                    .segments
                    .iter()
                    .map(|s| s.ident.unraw().to_string())
                    .collect();
                self.cx
                    .res
                    .resolve_segments(self.module, &segs, crate::resolve_names::Ns::Type)
                    .is_some_and(|pr| pr.consumed == segs.len())
            }
            _ => false,
        };
        let payload = if resolves {
            self.lower_ty(ty)
        } else {
            Ty::Error
        };
        let found = match payload {
            Ty::Extern(x) => {
                let catalog = self.cx.catalog;
                catalog.descriptions().iter().find_map(|d| {
                    let entry = catalog.find_callable(d.namespace, &mut |c| {
                        matches!(c, mirui_schema::api::CallableRef::EventPayload(e)
                            if matches!(e.payload, mirui_schema::api::TyRef::Named(p)
                                if p.namespace == x.namespace && p.name == x.desc.name))
                    })?;
                    let mirui_schema::api::CallableRef::EventPayload(e) = entry.item else {
                        return None;
                    };
                    Some(mirui_schema::api::CatalogEntry {
                        namespace: entry.namespace,
                        id: entry.id,
                        item: e,
                    })
                })
            }
            _ => None,
        };
        let found = found.or_else(|| {
            name.as_deref().and_then(|name| {
                self.cx
                    .catalog
                    .descriptions()
                    .iter()
                    .find_map(|d| self.cx.catalog.find_event(d.namespace, name))
            })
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

    fn find_described_command(
        &self,
        name: &str,
    ) -> Option<(&'static str, u16, mirui_schema::api::CallableRef)> {
        self.cx.catalog.descriptions().iter().find_map(|d| {
            let entry = self.cx.catalog.find_command(d.namespace, name)?;
            Some((entry.namespace, entry.id?, entry.item))
        })
    }

    /// Check whether `expr` names a `commands!` parameter or inline
    /// `commands!()`, marking `used_inline_commands` for the latter.
    fn match_commands_receiver(&mut self, mut recv: &syn::Expr) -> Option<Result<(), Expr>> {
        loop {
            recv = match recv {
                syn::Expr::Paren(p) if p.attrs.is_empty() => &p.expr,
                syn::Expr::Group(g) if g.attrs.is_empty() => &g.expr,
                _ => break,
            };
        }
        match recv {
            syn::Expr::Path(p) => {
                let name = p.path.get_ident()?.unraw().to_string();
                if self.lookup_local(&name).is_some() || !self.commands.contains(&name) {
                    return None;
                }
                Some(Ok(()))
            }
            syn::Expr::Macro(mac)
                if self.inline_commands && crate::binding::is_event_commands(&mac.mac.path) =>
            {
                if let Err(err) = mac.mac.parse_body::<crate::binding::EmptyCommandsRole>() {
                    let at = Span::of(self.file, err.span());
                    self.error(codes::MACRO_EXPANSION, at, err.to_string());
                    return Some(Err(err_expr(at)));
                }
                self.used_inline_commands = true;
                Some(Ok(()))
            }
            _ => None,
        }
    }

    /// A method call on a `commands!` parameter (or `commands!()` inside an
    /// inline event closure), if `m` is one.
    pub(crate) fn command_call(&mut self, m: &syn::ExprMethodCall) -> Option<Expr> {
        let mut recv = m.receiver.as_ref();
        loop {
            recv = match recv {
                syn::Expr::Paren(p) if p.attrs.is_empty() => &p.expr,
                syn::Expr::Group(g) if g.attrs.is_empty() => &g.expr,
                _ => break,
            };
        }
        let span = self.span(m);
        let method = m.method.unraw().to_string();
        let args: Vec<&syn::Expr> = m.args.iter().collect();
        // Builder command chain: `commands.clipboard().copy(..)`,
        // or parameterized accessor: `commands.stage(&stage).transfer(..)`.
        if let syn::Expr::MethodCall(inner) = recv
            && inner.turbofish.is_none()
            && let Some(matched) = self.match_commands_receiver(&inner.receiver)
        {
            if let Err(err) = matched {
                return Some(err);
            }
            let key = format!("{}.{}", inner.method.unraw(), method);
            if m.turbofish.is_none()
                && let Some((namespace, id, item)) = self.find_described_command(&key)
            {
                let mut combined: Vec<&syn::Expr> = inner.args.iter().collect();
                combined.extend(args);
                return Some(self.native_call(namespace, id, item, None, &combined, span));
            }
            self.error(
                codes::UNSUPPORTED_ITEM,
                span,
                format!("`commands` has no `{key}` that typed code runs"),
            );
            return Some(err_expr(span));
        }
        if let Err(err) = self.match_commands_receiver(recv)? {
            return Some(err);
        }
        let turbofish: Vec<&syn::Type> = m
            .turbofish
            .iter()
            .flat_map(|t| &t.args)
            .filter_map(|a| match a {
                syn::GenericArgument::Type(t) => Some(t),
                _ => None,
            })
            .collect();
        let entity_ty = self.entity_ty(span)?;
        let op = match (method.as_str(), args.as_slice(), turbofish.as_slice()) {
            ("despawn", [_], []) => CommandOp::Despawn,
            ("set", [_, _], [prop_ty]) => {
                let prop_name = match prop_ty {
                    syn::Type::Path(tp) if tp.qself.is_none() => {
                        let last = tp.path.segments.last().map(|s| s.ident.unraw().to_string());
                        match last {
                            Some(name) if tp.path.segments.len() == 1 => self
                                .cx
                                .res
                                .foreign_import(&name)
                                .and_then(|p| p.rsplit("::").next())
                                .map(str::to_string)
                                .unwrap_or(name),
                            other => other.unwrap_or_default(),
                        }
                    }
                    _ => String::new(),
                };
                let key = format!("prop.{prop_name}");
                if let Some((namespace, id, item)) = self.find_described_command(&key) {
                    return Some(self.native_call(namespace, id, item, None, &args, span));
                }
                self.error(
                    codes::UNSUPPORTED_ITEM,
                    span,
                    format!("`commands.set::<{prop_name}>` is not supported in dynamic modules"),
                );
                return Some(err_expr(span));
            }
            ("remove", [_], [ty]) => match self.component(ty) {
                Some(CompRef::Local(comp)) => CommandOp::Remove(comp),
                Some(CompRef::Native(c)) => {
                    let entity = self.expr(args[0], Some(&entity_ty));
                    let entity = self.coerce(entity, &entity_ty);
                    return Some(native_command(
                        c,
                        mirui_schema::api::CallableRef::ComponentRemove(c.desc),
                        2,
                        vec![entity],
                        span,
                    ));
                }
                None => return Some(err_expr(span)),
            },
            ("insert" | "emit", [_, value], []) => {
                let emit = method == "emit";
                let value = self.expr(value, None);
                let vty = self.shallow(&value.ty);
                let comp = match vty {
                    Ty::Adt(id) if emit && self.cx.def(id).attrs.event => id,
                    Ty::Adt(id) if !emit && self.cx.def(id).attrs.component => id,
                    // A described event or component: its own staged emit / insert.
                    Ty::Extern(x) => {
                        if emit {
                            if let Some(entry) =
                                self.cx.catalog.find_event(x.namespace, x.desc.name)
                            {
                                if !entry.item.emittable
                                    || entry.item.route
                                        != mirui_schema::api::RouteKind::Notification
                                {
                                    self.error(
                                        codes::UNSUPPORTED_ITEM,
                                        value.span,
                                        format!(
                                            "event `{}` cannot be emitted; native code emits only notification events declared emittable",
                                            entry.item.name
                                        ),
                                    );
                                    return Some(err_expr(span));
                                }
                                let entity = self.expr(args[0], Some(&entity_ty));
                                let entity = self.coerce(entity, &entity_ty);
                                return Some(mk(
                                    ExprKind::Call {
                                        callee: Callee::Native {
                                            namespace: entry.namespace,
                                            id: entry.id.unwrap_or(0) + 1,
                                            item: mirui_schema::api::CallableRef::EventEmit(
                                                entry.item,
                                            ),
                                        },
                                        args: vec![entity, value],
                                    },
                                    Ty::Unit,
                                    span,
                                ));
                            }
                        } else if let Some(entry) =
                            self.cx.catalog.find_component(x.namespace, x.desc.name)
                        {
                            let c = NativeComp {
                                namespace: entry.namespace,
                                id: entry.id.unwrap_or(0),
                                desc: entry.item,
                            };
                            let entity = self.expr(args[0], Some(&entity_ty));
                            let entity = self.coerce(entity, &entity_ty);
                            return Some(native_command(
                                c,
                                mirui_schema::api::CallableRef::ComponentInsert(c.desc),
                                1,
                                vec![entity, value],
                                span,
                            ));
                        }
                        let shown = self.show(&Ty::Extern(x));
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
            (_, _, []) if self.find_described_command(&method).is_some() => {
                let (namespace, id, item) = self.find_described_command(&method).unwrap();
                return Some(self.native_call(namespace, id, item, None, &args, span));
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

    /// The component `ty` names: a `#[component]` struct of the module or a
    /// component a native API describes.
    pub(crate) fn component(&mut self, ty: &syn::Type) -> Option<CompRef> {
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
    pub(crate) fn component_ty(&self, comp: CompRef) -> Ty {
        match comp {
            CompRef::Local(id) => Ty::Adt(id),
            CompRef::Native(c) => match self.cx.catalog.find_type(c.namespace, c.desc.name) {
                Some(desc) => self.cx.extern_ty(c.namespace, desc),
                None => Ty::Error,
            },
        }
    }

    /// Source entity for `query_get`: either an expression evaluated to an
    /// `Entity`, or an already-bound entity local from an optional query item.
    fn optional_row(&self, e: &syn::Expr) -> Option<RowAlias> {
        let syn::Expr::Path(p) = e else {
            return None;
        };
        let name = p.path.get_ident()?.unraw().to_string();
        let id = self.lookup_local(&name)?;
        self.rows.get(&id).copied().filter(|r| r.optional)
    }

    /// `q.get(entity)`, `com!(entity, T)`, or an `optional` query row local,
    /// if `e` is one: the query binding and either the entity expression or
    /// the already-bound entity local.
    fn query_get(&mut self, e: &syn::Expr) -> Option<(QueryBinding, Result<LocalId, syn::Expr>)> {
        if let Some(row) = self.optional_row(e) {
            return Some((
                QueryBinding {
                    items: vec![Some(QueryRowItem {
                        comp: row.comp,
                        mutable: row.mutable,
                        optional: false,
                    })],
                    filter: QueryFilter {
                        required: vec![QueryComponent {
                            comp: row.comp,
                            span: self.span(e),
                        }],
                        excluded: Vec::new(),
                    },
                },
                Ok(row.entity),
            ));
        }
        if let Some((comp, entity)) = self.component_read(e) {
            return Some((
                QueryBinding {
                    items: vec![Some(QueryRowItem {
                        comp,
                        mutable: false,
                        optional: false,
                    })],
                    filter: QueryFilter {
                        required: vec![QueryComponent {
                            comp,
                            span: self.span(e),
                        }],
                        excluded: Vec::new(),
                    },
                },
                Err(entity),
            ));
        }
        let syn::Expr::MethodCall(m) = e else {
            return None;
        };
        if m.method != "get" || m.args.len() != 1 || m.turbofish.is_some() {
            return None;
        }
        let syn::Expr::Path(p) = m.receiver.as_ref() else {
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
        Some((binding, Err(m.args[0].clone())))
    }

    /// `com!(entity, T)` in the `let` statements of a `#[compose]`: the
    /// component it reads (without subscribing) and the entity.
    pub(crate) fn component_read(&mut self, e: &syn::Expr) -> Option<(CompRef, syn::Expr)> {
        let syn::Expr::Macro(mac) = e else {
            return None;
        };
        if !self.composing || !mac.mac.path.is_ident("com") {
            return None;
        }
        let span = self.span(e);
        let read = match syn::parse2::<crate::expr_macro::ComponentRead>(mac.mac.tokens.clone()) {
            Ok(read) => read,
            Err(err) => {
                self.error(codes::MACRO_EXPANSION, span, err.to_string());
                return None;
            }
        };
        let comp = self.component(&read.component)?;
        Some((comp, read.entity))
    }

    /// `com!(entity, T).is_some()` / `.is_none()` or `opt.is_some()` /
    /// `opt.is_none()` on an `optional` query row item: whether the entity has
    /// the component.
    pub(crate) fn component_read_test(&mut self, m: &syn::ExprMethodCall) -> Option<Expr> {
        let negate = match m.method.to_string().as_str() {
            "is_some" => false,
            "is_none" => true,
            _ => return None,
        };
        if !m.args.is_empty() {
            return None;
        }
        let span = self.span(m);
        if let Some(row) = self.optional_row(&m.receiver) {
            let has = mk(
                ExprKind::HasComponent {
                    entity: row.entity,
                    comp: row.comp,
                },
                Ty::Bool,
                span,
            );
            return Some(if negate {
                mk(ExprKind::Unary(UnOp::Not, Box::new(has)), Ty::Bool, span)
            } else {
                has
            });
        }
        let (comp, arg) = self.component_read(&m.receiver)?;
        let filter = QueryFilter {
            required: vec![QueryComponent { comp, span }],
            excluded: Vec::new(),
        };
        let (stmt, _, cond) = self.query_get_test(&filter, Err(&arg), span)?;
        let cond = if negate {
            mk(ExprKind::Unary(UnOp::Not, Box::new(cond)), Ty::Bool, span)
        } else {
            cond
        };
        Some(match stmt {
            Some(stmt) => mk(
                ExprKind::Block(Block {
                    stmts: vec![stmt],
                    tail: Some(Box::new(cond)),
                }),
                Ty::Bool,
                span,
            ),
            None => cond,
        })
    }

    /// `q.get(entity).copied()`, `q.get(entity).cloned()`, `q.get(entity).is_some()`,
    /// or `q.get(entity).is_none()` on a single-component query.
    pub(crate) fn query_get_value(&mut self, m: &syn::ExprMethodCall) -> Option<Expr> {
        if !m.args.is_empty() || m.turbofish.is_some() {
            return None;
        }
        let method = m.method.to_string();
        let is_bool_check = matches!(method.as_str(), "is_some" | "is_none");
        let is_copy_clone = matches!(method.as_str(), "copied" | "cloned");
        if !is_bool_check && !is_copy_clone {
            return None;
        }
        let (binding, source) = self.query_get(&m.receiver)?;
        let span = self.span(m);
        let src_ref = match &source {
            Ok(id) => Ok(*id),
            Err(expr) => Err(expr),
        };
        let (stmt, entity, cond) = self.query_get_test(&binding.filter, src_ref, span)?;
        if is_bool_check {
            let out = if method == "is_none" {
                mk(ExprKind::Unary(UnOp::Not, Box::new(cond)), Ty::Bool, span)
            } else {
                cond
            };
            return Some(match stmt {
                Some(stmt) => mk(
                    ExprKind::Block(Block {
                        stmts: vec![stmt],
                        tail: Some(Box::new(out)),
                    }),
                    Ty::Bool,
                    span,
                ),
                None => out,
            });
        }
        let [Some(item)] = binding.items.as_slice() else {
            return None;
        };
        if item.optional {
            return None;
        }
        let comp_ty = self.component_ty(item.comp);
        if method == "copied" && !self.cx.is_copy(&comp_ty) {
            let shown = self.show(&comp_ty);
            self.push_diag(
                Diagnostic::error(
                    codes::TRAIT_BOUND,
                    span,
                    format!("`copied()` requires `{shown}: Copy`, which is not implemented"),
                )
                .help(
                    "use `.cloned()` to clone non-`Copy` components, or derive `Copy` if all \
                     fields are `Copy`",
                ),
            );
            return Some(err_expr(span));
        }
        if method == "cloned" && !self.cx.implements(&comp_ty, "Clone") {
            let shown = self.show(&comp_ty);
            self.push_diag(
                Diagnostic::error(
                    codes::TRAIT_BOUND,
                    span,
                    format!("`cloned()` requires `{shown}: Clone`, which is not implemented"),
                )
                .help("derive `Clone` on the component struct"),
            );
            return Some(err_expr(span));
        }
        let opt_ty = Ty::Option(Box::new(comp_ty.clone()));
        let row_ty = Ty::Ref(false, Box::new(comp_ty.clone()));
        let row_expr = mk(
            ExprKind::ComponentRow {
                entity,
                comp: item.comp,
            },
            row_ty,
            span,
        );
        let val = match item.comp {
            CompRef::Local(adt) => {
                let fields_info: Vec<Ty> = match self.cx.adt(adt) {
                    Some(def) if def.kind == AdtKind::Struct => def.variants[0]
                        .fields
                        .iter()
                        .map(|f| f.ty.clone())
                        .collect(),
                    _ => return None,
                };
                let mut fields = Vec::with_capacity(fields_info.len());
                for (i, fty) in fields_info.into_iter().enumerate() {
                    let fexpr = mk(
                        ExprKind::Field(Box::new(row_expr.clone()), i as u32),
                        fty.clone(),
                        span,
                    );
                    if method == "cloned" && !self.cx.is_copy(&fty) {
                        let tmp = self.fresh_ident("comp_field");
                        let body: syn::Expr = syn::parse_quote!(Clone::clone(&#tmp));
                        let cloned =
                            self.with_bindings(vec![(tmp, fexpr, false)], &body, Some(&fty), span);
                        fields.push(cloned);
                    } else {
                        fields.push(fexpr);
                    }
                }
                mk(
                    ExprKind::Adt {
                        ty: comp_ty,
                        variant: 0,
                        fields,
                    },
                    Ty::Adt(adt),
                    span,
                )
            }
            CompRef::Native(_) => mk(ExprKind::Deref(Box::new(row_expr)), comp_ty, span),
        };
        let some_expr = mk(
            ExprKind::LangVariant {
                variant: 1,
                value: Some(Box::new(val)),
            },
            opt_ty.clone(),
            span,
        );
        let none_expr = mk(
            ExprKind::LangVariant {
                variant: 0,
                value: None,
            },
            opt_ty.clone(),
            span,
        );
        let branch = mk(
            ExprKind::If {
                cond: Box::new(cond),
                then: Box::new(some_expr),
                otherwise: Some(Box::new(none_expr)),
            },
            opt_ty.clone(),
            span,
        );
        Some(match stmt {
            Some(stmt) => mk(
                ExprKind::Block(Block {
                    stmts: vec![stmt],
                    tail: Some(Box::new(branch)),
                }),
                opt_ty,
                span,
            ),
            None => branch,
        })
    }

    /// The row pattern `p` of `Some(p)` matched against `q.get(entity)`.
    fn query_get_row<'p>(&mut self, pat: &'p syn::Pat) -> Option<&'p syn::Pat> {
        if let syn::Pat::TupleStruct(t) = pat
            && t.qself.is_none()
            && t.path.is_ident("Some")
            && t.elems.len() == 1
        {
            return t.elems.first();
        }
        let span = self.span(pat);
        self.error(
            codes::UNSUPPORTED_PATTERN,
            span,
            "`query.get(entity)` is matched with `Some(row)`",
        );
        None
    }

    /// Optional `let <entity> = arg;` and whether that entity matches the
    /// query's filter (`bool`).
    fn query_get_test(
        &mut self,
        filter: &QueryFilter,
        source: Result<LocalId, &syn::Expr>,
        span: Span,
    ) -> Option<(Option<Stmt>, LocalId, Expr)> {
        let (stmt, entity) = match source {
            Ok(entity) => (None, entity),
            Err(arg) => {
                let entity_ty = self.entity_ty(span)?;
                let value = self.expr(arg, Some(&entity_ty));
                let value = self.coerce(value, &entity_ty);
                let name = self.fresh_ident("entity");
                let (stmt, entity) = self.temp_stmt(&name, value, false);
                (Some(stmt), entity)
            }
        };
        let has = |&QueryComponent { comp, span }: &QueryComponent| {
            mk(ExprKind::HasComponent { entity, comp }, Ty::Bool, span)
        };
        let tests = filter.required.iter().map(has).chain(
            filter
                .excluded
                .iter()
                .map(|c| mk(ExprKind::Unary(UnOp::Not, Box::new(has(c))), Ty::Bool, span)),
        );
        let cond = tests
            .reduce(|a, b| {
                mk(
                    ExprKind::Logic(LogicOp::And, Box::new(a), Box::new(b)),
                    Ty::Bool,
                    span,
                )
            })
            .unwrap_or_else(|| mk(ExprKind::Lit(Lit::Bool(true)), Ty::Bool, span));
        Some((stmt, entity, cond))
    }

    /// `if let Some(row) = q.get(entity) { .. } else { .. }`, if `l` matches
    /// a `query!` parameter's `get`: the row names the entity's components
    /// as a loop row does.
    pub(crate) fn if_query_get(
        &mut self,
        l: &syn::ExprLet,
        then: &syn::Block,
        els: Option<&syn::Expr>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Option<Expr> {
        let (binding, source) = self.query_get(&l.expr)?;
        let Some(row) = self.query_get_row(&l.pat) else {
            return Some(err_expr(span));
        };
        self.scopes.push(Vec::new());
        let Some((stmt, entity, cond)) =
            self.query_get_test(&binding.filter, source.as_ref().copied(), span)
        else {
            self.scopes.pop();
            return Some(err_expr(span));
        };
        self.scopes.push(Vec::new());
        self.bind_row(row, &binding.items, entity);
        let then_e = self.block(
            then,
            if els.is_some() {
                expected
            } else {
                Some(&Ty::Unit)
            },
        );
        self.scopes.pop();
        let (other, ty) = match els {
            Some(e) => {
                let o = self.expr(e, expected.or(Some(&then_e.ty.clone())));
                let ty = self.join(&then_e.ty, &o.ty, o.span);
                (Some(Box::new(o)), ty)
            }
            None => (None, Ty::Unit),
        };
        let then_e = if other.is_none() {
            self.coerce(then_e, &Ty::Unit)
        } else {
            then_e
        };
        self.scopes.pop();
        let test = mk(
            ExprKind::If {
                cond: Box::new(cond),
                then: Box::new(then_e),
                otherwise: other,
            },
            ty.clone(),
            span,
        );
        Some(match stmt {
            Some(stmt) => mk(
                ExprKind::Block(Block {
                    stmts: vec![stmt],
                    tail: Some(Box::new(test)),
                }),
                ty,
                span,
            ),
            None => test,
        })
    }

    /// `let Some(row) = q.get(entity) else { .. };`, if `local` matches a
    /// `query!` parameter's `get`: the row stays bound after it.
    pub(crate) fn let_else_query_get(
        &mut self,
        local: &syn::LocalInit,
        pat: &syn::Pat,
    ) -> Option<Vec<Stmt>> {
        let (binding, source) = self.query_get(&local.expr)?;
        let span = self.span(&local.expr);
        let Some((_, diverge)) = &local.diverge else {
            self.error(
                codes::UNSUPPORTED_PATTERN,
                span,
                "`let Some(row) = query.get(entity)` needs an `else` block",
            );
            return Some(vec![Stmt::Expr(err_expr(span))]);
        };
        let row = self.query_get_row(pat)?;
        let (stmt, entity, cond) =
            self.query_get_test(&binding.filter, source.as_ref().copied(), span)?;
        let otherwise = self.expr(diverge, None);
        if !matches!(self.shallow(&otherwise.ty), Ty::Never | Ty::Error) {
            self.error(
                codes::TYPE_MISMATCH,
                otherwise.span,
                "the `else` block of `let .. else` must diverge (`return`, `break`, `continue` or panic)",
            );
        }
        let otherwise = self.coerce(otherwise, &Ty::Unit);
        let test = mk(
            ExprKind::If {
                cond: Box::new(mk(
                    ExprKind::Unary(UnOp::Not, Box::new(cond)),
                    Ty::Bool,
                    span,
                )),
                then: Box::new(otherwise),
                otherwise: None,
            },
            Ty::Unit,
            span,
        );
        self.bind_row(row, &binding.items, entity);
        let mut out = Vec::new();
        if let Some(stmt) = stmt {
            out.push(stmt);
        }
        out.push(Stmt::Expr(test));
        Some(out)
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

    pub(super) fn entity_ty(&mut self, span: Span) -> Option<Ty> {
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
    fn bind_row(&mut self, pat: &syn::Pat, items: &[Option<QueryRowItem>], entity: LocalId) {
        let span = self.span(pat);
        match (pat, items) {
            (syn::Pat::Wild(_), _) => {}
            // `&_` / `&mut _` on a component the row borrows that way.
            (syn::Pat::Reference(r), [Some(item)])
                if !item.optional && matches!(r.pat.as_ref(), syn::Pat::Wild(_)) =>
            {
                if r.mutability.is_some() != item.mutable {
                    let found = if r.mutability.is_some() {
                        "&mut _"
                    } else {
                        "&_"
                    };
                    let want = Ty::Ref(item.mutable, Box::new(self.component_ty(item.comp)));
                    let want = self.show(&want);
                    self.error(
                        codes::TYPE_MISMATCH,
                        span,
                        format!("mismatched types: expected `{want}`, found `{found}`"),
                    );
                }
            }
            (syn::Pat::Tuple(t), _) if t.elems.len() == items.len() && items.len() > 1 => {
                for (p, item) in t.elems.iter().zip(items) {
                    self.bind_row(p, std::slice::from_ref(item), entity);
                }
            }
            (syn::Pat::Ident(pi), [item]) if pi.subpat.is_none() && pi.by_ref.is_none() => {
                let name = pi.ident.unraw().to_string();
                match item {
                    None => self.bind_name(&name, entity),
                    Some(item) => {
                        let ref_ty = Ty::Ref(item.mutable, Box::new(self.component_ty(item.comp)));
                        let ty = if item.optional {
                            Ty::Option(Box::new(ref_ty))
                        } else {
                            ref_ty
                        };
                        let id = self.new_local(&name, ty, false, span);
                        self.rows.insert(
                            id,
                            RowAlias {
                                entity,
                                comp: item.comp,
                                mutable: item.mutable,
                                optional: item.optional,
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
        if let Some(&(namespace, get)) = self.resources.get(&id) {
            return Some(mk(
                ExprKind::ResourceRow { namespace, get },
                self.locals[id.0 as usize].ty.clone(),
                span,
            ));
        }
        let row = self.rows.get(&id)?;
        if row.optional {
            return None;
        }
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

/// A described component's staged `commands` callable: `insert` sits one
/// past the component's builders, `remove` two.
fn native_command(
    c: NativeComp,
    item: mirui_schema::api::CallableRef,
    offset: u16,
    args: Vec<Expr>,
    span: Span,
) -> Expr {
    mk(
        ExprKind::Call {
            callee: Callee::Native {
                namespace: c.namespace,
                id: c.id + c.desc.builders.len() as u16 + offset,
                item,
            },
            args,
        },
        Ty::Unit,
        span,
    )
}
