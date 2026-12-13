//! `#[view]` function parameter lowering and Section 20 metadata extraction.

use syn::ext::IdentExt;
use syn::spanned::Spanned;

use super::expr::{FnCx, mk};
use super::system::{QueryBinding, QueryRowItem, RowAlias};
use crate::compose::QueryItemIr;
use crate::diag::{Diagnostic, Span, codes};
use crate::hir::view::{ParsedView, ViewParamKind};
use crate::hir::{DefId, ItemNode, has_attr};
use crate::thir::*;

/// Lowered view metadata returned by [`FnCx::bind_view_params`] before
/// attaching the function's [`FnId`].
pub(crate) struct LoweredViewMeta {
    pub name: String,
    pub component: DefId,
    pub priority: u8,
    pub layout_invalidation: bool,
    pub query_deps: Vec<QueryComponent>,
    pub watches: Vec<ViewWatch>,
}

impl FnCx<'_, '_> {
    /// Bind all non-ABI parameters of a `#[view]` (`component!()`, `res!`,
    /// `query!`, and `model!` projections/module handles), returning the
    /// prologue statements and Section 20 registration metadata.
    pub(crate) fn bind_view_params(
        &mut self,
        parsed: &ParsedView,
        entity: LocalId,
    ) -> (Vec<Stmt>, Option<LoweredViewMeta>) {
        let mut prologue = Vec::new();
        let mut ok = true;

        let comp_span = self.span(&parsed.component);
        let comp_ty = self.lower_ty(&parsed.component);
        let comp_def = match comp_ty {
            Ty::Adt(id) if self.cx.def(id).attrs.component => Some(id),
            Ty::Extern(x) => {
                self.push_diag(
                    Diagnostic::error(
                        codes::UNSUPPORTED_ITEM,
                        comp_span,
                        format!(
                            "`#[view(component = {})]` targets a native component; dynamic modules only attach views to module `#[component]` structs",
                            x.desc.name
                        ),
                    )
                    .help("declare a `#[component] struct` in this module and attach it to the widget"),
                );
                ok = false;
                None
            }
            Ty::Error => {
                ok = false;
                None
            }
            other => {
                let shown = self.show(&other);
                self.push_diag(
                    Diagnostic::error(
                        codes::UNSUPPORTED_ITEM,
                        comp_span,
                        format!(
                            "`#[view(component = {shown})]` is not a `#[component]` struct of this module"
                        ),
                    )
                    .help(format!(
                        "add `#[component]` to `{shown}` or pass a module component struct"
                    )),
                );
                ok = false;
                None
            }
        };

        let comp_adt = comp_def.and_then(|id| self.cx.adt(id).cloned());
        if comp_def.is_some() && comp_adt.is_none() {
            ok = false;
        }

        let prio_span = self.span(&parsed.priority);
        let errors_before = self.cx.diags.error_count();
        let priority = match self.cx.eval_const_expr(
            self.module,
            None,
            &parsed.priority,
            self.file,
            Some(Ty::Int(IntTy::U8)),
        ) {
            Some(ConstValue::Int(n)) if (0..=255).contains(&n) => n as u8,
            _ => {
                if self.cx.diags.error_count() == errors_before {
                    self.push_diag(
                        Diagnostic::error(
                            codes::CONST_EVAL,
                            prio_span,
                            "`#[view]` `priority` must evaluate to a `u8` constant (`0..=255`)",
                        )
                        .help("pass a `u8` literal or `const` expression such as `priority = 70`"),
                    );
                }
                ok = false;
                60
            }
        };

        let mut query_deps: Vec<QueryComponent> = Vec::new();
        let mut watches: Vec<ViewWatch> = Vec::new();

        for param in &parsed.params {
            let pspan = Span::of(self.file, param.span);
            let pname = param.name.unraw().to_string();
            match &param.kind {
                ViewParamKind::Paint | ViewParamKind::Entity => {}
                ViewParamKind::Component => {
                    if let Some(cdef) = comp_def {
                        let ty = Ty::Ref(false, Box::new(Ty::Adt(cdef)));
                        let id = self.new_local(&pname, ty, false, pspan);
                        self.rows
                            .insert(id, RowAlias::lent(entity, CompRef::Local(cdef)));
                        self.bind_name(&pname, id);
                    }
                }
                ViewParamKind::Resource { ty, optional } => {
                    let pat = syn::Pat::Ident(syn::PatIdent {
                        attrs: Vec::new(),
                        by_ref: None,
                        mutability: None,
                        ident: param.name.clone(),
                        subpat: None,
                    });
                    prologue.extend(self.read_resource(&pat, ty, *optional, pspan));
                }
                ViewParamKind::Query(q) => {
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
                                    ok = false;
                                    continue;
                                };
                                if !*optional && !required.iter().any(|c| c.comp == comp) {
                                    required.push(QueryComponent {
                                        comp,
                                        span: self.span(ty),
                                    });
                                }
                                query_deps.push(QueryComponent {
                                    comp,
                                    span: self.span(ty),
                                });
                                items.push(Some(QueryRowItem {
                                    comp,
                                    mutable: *mutable,
                                    optional: *optional,
                                }));
                            }
                        }
                    }
                    for ty in q.with_types() {
                        if let Some(comp) = self.component(ty) {
                            if !required.iter().any(|c| c.comp == comp) {
                                required.push(QueryComponent {
                                    comp,
                                    span: self.span(ty),
                                });
                            }
                            query_deps.push(QueryComponent {
                                comp,
                                span: self.span(ty),
                            });
                        } else {
                            ok = false;
                        }
                    }
                    let mut excluded = Vec::new();
                    for ty in q.without_types() {
                        if let Some(comp) = self.component(ty) {
                            excluded.push(QueryComponent {
                                comp,
                                span: self.span(ty),
                            });
                            query_deps.push(QueryComponent {
                                comp,
                                span: self.span(ty),
                            });
                        } else {
                            ok = false;
                        }
                    }
                    if required.is_empty() {
                        self.error(
                            codes::UNSUPPORTED_ITEM,
                            pspan,
                            "a query names at least one component it requires",
                        );
                        ok = false;
                        continue;
                    }
                    self.queries.push((
                        pname,
                        QueryBinding {
                            items,
                            filter: QueryFilter { required, excluded },
                        },
                    ));
                }
                ViewParamKind::ModelField {
                    field,
                    optional,
                    watches: watch_idents,
                } => {
                    let (Some(cdef), Some(cadt)) = (comp_def, comp_adt.as_ref()) else {
                        continue;
                    };
                    let fields = &cadt.variants[0].fields;
                    let found = match field {
                        syn::Member::Named(ident) => {
                            let target = ident.unraw().to_string();
                            fields.iter().enumerate().find(|(_, f)| {
                                f.name.strip_prefix("r#").unwrap_or(&f.name) == target
                            })
                        }
                        syn::Member::Unnamed(idx) => fields
                            .get(idx.index as usize)
                            .map(|f| (idx.index as usize, f)),
                    };
                    let Some((field_idx, fdef)) = found else {
                        let fname = quote::ToTokens::to_token_stream(field).to_string();
                        self.push_diag(
                            Diagnostic::error(
                                codes::NO_FIELD,
                                Span::of(self.file, field.span()),
                                format!("component `{}` has no field `{fname}`", cadt.name),
                            )
                            .help(format!(
                                "name a `model!(M)` or `model!(optional M)` field declared on `{}`",
                                cadt.name
                            )),
                        );
                        ok = false;
                        continue;
                    };
                    let field_ty = fdef.ty.clone();
                    let model_def = self.check_component_model_field(
                        &cadt.name, field, &field_ty, *optional, pspan,
                    );
                    let Some(model_def) = model_def else {
                        ok = false;
                        continue;
                    };
                    let local = self.new_local(&pname, field_ty.clone(), false, pspan);
                    self.bind_name(&pname, local);
                    let row = mk(
                        ExprKind::ComponentRow {
                            entity,
                            comp: CompRef::Local(cdef),
                        },
                        Ty::Ref(false, Box::new(Ty::Adt(cdef))),
                        pspan,
                    );
                    let init = mk(
                        ExprKind::Field(Box::new(row), field_idx as u32),
                        field_ty.clone(),
                        pspan,
                    );
                    prologue.push(Stmt::Let {
                        pat: Pat {
                            kind: PatKind::Binding {
                                local,
                                by_ref: None,
                                sub: None,
                            },
                            ty: field_ty,
                            span: pspan,
                        },
                        init: Some(init),
                        otherwise: None,
                    });
                    for sel in watch_idents {
                        if let Some(wf) = self.resolve_view_watch(model_def, sel) {
                            watches.push(ViewWatch {
                                component_field: Some(field_idx as u32),
                                optional: *optional,
                                model: model_def,
                                field: wf,
                            });
                        } else {
                            ok = false;
                        }
                    }
                }
                ViewParamKind::ModuleModel {
                    ty,
                    watches: watch_idents,
                } => {
                    let mty = self.lower_ty(ty);
                    let model_def = match mty {
                        Ty::Adt(id) if self.cx.def(id).attrs.model => Some(id),
                        Ty::Error => {
                            ok = false;
                            None
                        }
                        other => {
                            let shown = self.show(&other);
                            self.push_diag(
                                Diagnostic::error(
                                    codes::UNSUPPORTED_ITEM,
                                    Span::of_node(self.file, ty),
                                    format!("`model!({shown})` in `#[view]` must name a `#[model]` struct of this module"),
                                )
                                .help("declare the type with `#[model]` in this module, or project a component field with `model!(component.field, watch(..))`"),
                            );
                            ok = false;
                            None
                        }
                    };
                    let Some(model_def) = model_def else {
                        continue;
                    };
                    let handle_ty = Ty::Ref(false, Box::new(Ty::Adt(model_def)));
                    let local = self.new_local(&pname, handle_ty.clone(), false, pspan);
                    self.bind_name(&pname, local);
                    let init = mk(ExprKind::ModelHandle(model_def), handle_ty.clone(), pspan);
                    prologue.push(Stmt::Let {
                        pat: Pat {
                            kind: PatKind::Binding {
                                local,
                                by_ref: None,
                                sub: None,
                            },
                            ty: handle_ty,
                            span: pspan,
                        },
                        init: Some(init),
                        otherwise: None,
                    });
                    for sel in watch_idents {
                        if let Some(wf) = self.resolve_view_watch(model_def, sel) {
                            watches.push(ViewWatch {
                                component_field: None,
                                optional: false,
                                model: model_def,
                                field: wf,
                            });
                        } else {
                            ok = false;
                        }
                    }
                }
            }
        }

        let meta = if ok {
            comp_def.map(|component| LoweredViewMeta {
                name: parsed.name.clone(),
                component,
                priority,
                layout_invalidation: parsed.layout_invalidation,
                query_deps,
                watches,
            })
        } else {
            None
        };
        (prologue, meta)
    }

    fn check_component_model_field(
        &mut self,
        comp_name: &str,
        field: &syn::Member,
        field_ty: &Ty,
        optional: bool,
        span: Span,
    ) -> Option<DefId> {
        let fname = quote::ToTokens::to_token_stream(field).to_string();
        if optional {
            match field_ty {
                Ty::Option(inner) => match inner.as_ref() {
                    Ty::Ref(false, m) => match m.as_ref() {
                        Ty::Adt(id) if self.cx.def(*id).attrs.model => Some(*id),
                        Ty::Error => None,
                        _ => {
                            let shown = self.show(field_ty);
                            self.push_diag(
                                Diagnostic::error(
                                    codes::TYPE_MISMATCH,
                                    span,
                                    format!("field `{comp_name}.{fname}` has type `{shown}`, not `model!(optional M)`"),
                                )
                                .help("declare the field as `model!(optional MyModel)` where `MyModel` is a module `#[model]`"),
                            );
                            None
                        }
                    },
                    _ => {
                        let shown = self.show(field_ty);
                        self.push_diag(
                            Diagnostic::error(
                                codes::TYPE_MISMATCH,
                                span,
                                format!("field `{comp_name}.{fname}` has type `{shown}`, not `model!(optional M)`"),
                            )
                            .help("declare the field as `model!(optional MyModel)`"),
                        );
                        None
                    }
                },
                Ty::Ref(false, m) if matches!(m.as_ref(), Ty::Adt(id) if self.cx.def(*id).attrs.model) =>
                {
                    self.push_diag(
                        Diagnostic::error(
                            codes::TYPE_MISMATCH,
                            span,
                            format!("field `{comp_name}.{fname}` is a required `model!(M)`, not optional"),
                        )
                        .help(format!("bind it with `model!(component.{fname}, watch(..))` instead")),
                    );
                    None
                }
                Ty::Error => None,
                _ => {
                    let shown = self.show(field_ty);
                    self.push_diag(
                        Diagnostic::error(
                            codes::TYPE_MISMATCH,
                            span,
                            format!("field `{comp_name}.{fname}` has type `{shown}`, not `model!(optional M)`"),
                        )
                        .help("declare the field as `model!(optional MyModel)`"),
                    );
                    None
                }
            }
        } else {
            match field_ty {
                Ty::Ref(false, m) => match m.as_ref() {
                    Ty::Adt(id) if self.cx.def(*id).attrs.model => Some(*id),
                    Ty::Error => None,
                    _ => {
                        let shown = self.show(field_ty);
                        self.push_diag(
                            Diagnostic::error(
                                codes::TYPE_MISMATCH,
                                span,
                                format!("field `{comp_name}.{fname}` has type `{shown}`, not `model!(M)`"),
                            )
                            .help("declare the field as `model!(MyModel)` where `MyModel` is a module `#[model]`"),
                        );
                        None
                    }
                },
                Ty::Option(inner) if matches!(inner.as_ref(), Ty::Ref(false, m) if matches!(m.as_ref(), Ty::Adt(id) if self.cx.def(*id).attrs.model)) =>
                {
                    self.push_diag(
                        Diagnostic::error(
                            codes::TYPE_MISMATCH,
                            span,
                            format!(
                                "field `{comp_name}.{fname}` is optional (`model!(optional M)`)"
                            ),
                        )
                        .help(format!(
                            "bind it with `model!(optional component.{fname}, watch(..))`"
                        )),
                    );
                    None
                }
                Ty::Error => None,
                _ => {
                    let shown = self.show(field_ty);
                    self.push_diag(
                        Diagnostic::error(
                            codes::TYPE_MISMATCH,
                            span,
                            format!("field `{comp_name}.{fname}` has type `{shown}`, not `model!(M)`"),
                        )
                        .help("declare the field as `model!(MyModel)` where `MyModel` is a module `#[model]`"),
                    );
                    None
                }
            }
        }
    }

    fn resolve_view_watch(
        &mut self,
        model_def: DefId,
        selector: &syn::Ident,
    ) -> Option<ViewWatchField> {
        let sel_span = Span::of(self.file, selector.span());
        let sel_name = selector.unraw().to_string();
        let adt = self.cx.adt(model_def)?.clone();
        if let Some((idx, _)) = adt.variants[0]
            .fields
            .iter()
            .enumerate()
            .find(|(_, f)| f.name.strip_prefix("r#").unwrap_or(&f.name) == sel_name)
        {
            let observed = match &self.cx.def(model_def).node {
                ItemNode::Struct(s) => s
                    .fields
                    .iter()
                    .nth(idx)
                    .is_some_and(|f| has_attr(&f.attrs, "observe")),
                _ => false,
            };
            if observed {
                return Some(ViewWatchField::Field(idx as u32));
            }
            self.push_diag(
                Diagnostic::error(
                    codes::UNSUPPORTED_ITEM,
                    sel_span,
                    format!(
                        "field `{sel_name}` on `{}` is not marked `#[observe]`",
                        adt.name
                    ),
                )
                .help(format!(
                    "add `#[observe]` to `{}::{sel_name}`, or watch an observed field or `#[model(watch(..))]` revision",
                    adt.name
                )),
            );
            return None;
        }
        if let Some(watch_name) = sel_name.strip_suffix("_revision")
            && let Some(widx) = adt.watches.iter().position(|w| w == watch_name)
        {
            return Some(ViewWatchField::WatchRevision(widx as u32));
        }
        self.push_diag(
            Diagnostic::error(
                codes::UNSUPPORTED_ITEM,
                sel_span,
                format!(
                    "`{}` has no watchable field or revision getter `{sel_name}`",
                    adt.name
                ),
            )
            .help(format!(
                "watch an `#[observe]` field of `{}` or a `{{name}}_revision` getter from `#[model(watch(..))]`",
                adt.name
            )),
        );
        None
    }
}
