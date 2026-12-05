//! The `ui!` tree of a typed `#[compose]`: parsed with the shared `ui!`
//! grammar, each widget and prop resolved through the API catalog and each
//! attribute value checked against its prop's type.

use mirui_schema::api::{CallableRef, WidgetDesc};

use super::expr::{FnCx, err_expr, mk};
use crate::diag::Span;
use crate::diag::codes;
use crate::thir::{Expr, ExprKind, NativeRef, Ty, UiNode, UiProp, UiTree, WidgetNode};
use crate::ui::{UiNodeIr, WidgetNodeIr};

impl FnCx<'_, '_> {
    /// The value of a `#[compose]` body (a single `ui!`), of type `ret`.
    pub fn compose_body(&mut self, block: &syn::Block, ret: &Ty) -> Expr {
        let span = self.span(block);
        let Some(tokens) = crate::hir::compose::ui_body(block) else {
            self.error(
                codes::UNSUPPORTED_EXPR,
                span,
                "a `#[compose]` body is one `ui!`",
            );
            return err_expr(span);
        };
        let tree = match crate::ui::parse_ui(tokens) {
            Ok(tree) => tree,
            Err(e) => {
                let at = Span::of(self.file, e.span());
                self.error(codes::MACRO_EXPANSION, at, e.to_string());
                return err_expr(span);
            }
        };
        let nodes = self.ui_nodes(&tree.nodes);
        mk(ExprKind::Ui(Box::new(UiTree { nodes })), ret.clone(), span)
    }

    fn ui_nodes(&mut self, nodes: &[UiNodeIr]) -> Vec<UiNode> {
        let mut out = Vec::new();
        for node in nodes {
            match node {
                UiNodeIr::Widget(w) => {
                    if let Some(w) = self.ui_widget(w) {
                        out.push(UiNode::Widget(w));
                    }
                }
                _ => unreachable!("the typed `#[compose]` predicate admits only widgets"),
            }
        }
        out
    }

    /// The widget of the first namespace that describes `name`.
    fn find_widget(&self, name: &str) -> Option<(NativeRef, &'static WidgetDesc)> {
        let catalog = self.cx.catalog;
        catalog.descriptions().iter().find_map(|d| {
            let entry = catalog.find_widget(d.namespace, name)?;
            Some((
                NativeRef {
                    namespace: entry.namespace,
                    id: entry.id?,
                    item: CallableRef::WidgetSpawn(entry.item),
                },
                entry.item,
            ))
        })
    }

    fn ui_widget(&mut self, w: &WidgetNodeIr) -> Option<WidgetNode> {
        let name = w.name.to_string();
        let span = self.span(&w.name);
        let Some((spawn, desc)) = self.find_widget(&name) else {
            self.error(
                codes::UNRESOLVED_NAME,
                span,
                format!("no widget `{name}` in the API catalog"),
            );
            return None;
        };
        let mut id = None;
        let mut props = Vec::new();
        for attr in w.attrs.iter() {
            let at = match &attr.name {
                Some(n) => self.span(n),
                None => self.span(&attr.value),
            };
            let prop = match (&attr.name, desc.primary_prop) {
                (Some(n), _) if n == "id" => {
                    match &attr.value {
                        syn::Expr::Lit(syn::ExprLit {
                            lit: syn::Lit::Str(s),
                            ..
                        }) => id = Some(s.value()),
                        _ => self.error(codes::TYPE_MISMATCH, at, "an `id` is a string literal"),
                    }
                    continue;
                }
                (Some(n), _) => n.to_string(),
                (None, Some(primary)) => primary.to_string(),
                (None, None) => {
                    self.error(
                        codes::WRONG_ARG_COUNT,
                        at,
                        format!("`{name}` takes no positional argument"),
                    );
                    continue;
                }
            };
            let catalog = self.cx.catalog;
            let Some((entry, item)) = catalog
                .find_prop(spawn.namespace, &name, &prop)
                .and_then(|e| Some((e, catalog.callable(e.namespace, e.id?)?)))
            else {
                self.error(
                    codes::UNRESOLVED_NAME,
                    at,
                    format!("widget `{name}` has no prop `{prop}`"),
                );
                continue;
            };
            let ty = self.cx.ty_from_ref(&entry.item.ty, at);
            let value = self.ui_value(&attr.value, &ty);
            props.push(UiProp {
                apply: NativeRef {
                    namespace: entry.namespace,
                    id: entry.id.expect("callable has an id"),
                    item,
                },
                value,
            });
        }
        let children = self.ui_nodes(&w.children);
        Some(WidgetNode {
            spawn,
            id,
            props,
            children,
            span,
        })
    }

    /// An attribute value as the prop type `ty`; a string prop also takes a
    /// `&str`, as `ui!` converts it.
    fn ui_value(&mut self, value: &syn::Expr, ty: &Ty) -> Expr {
        if *ty != Ty::String {
            return self.expr_coerce(value, ty);
        }
        let e = self.expr(value, None);
        if matches!(self.shallow(&e.ty), Ty::Ref(_, inner) if *inner == Ty::Str) {
            let span = e.span;
            let v = self.fresh_ident("text");
            let body: syn::Expr = syn::parse_quote!(#v.to_string());
            return self.with_bindings(vec![(v, e, false)], &body, Some(ty), span);
        }
        self.coerce(e, ty)
    }
}
