//! The `ui!` tree of a typed `#[compose]`: parsed with the shared `ui!`
//! grammar, each widget and prop resolved through the API catalog and each
//! attribute value checked against its prop's type.

use mirui_schema::api::CallableRef;

use super::expr::{FnCx, ValueTarget, err_expr, mk};
use crate::compose::{ComposeParamKind, parse_role_type};
use crate::diag::Span;
use crate::diag::codes;
use crate::hir::ItemNode;
use crate::resolve::Class;
use crate::resolve_names::Res;
use crate::thir::{
    Expr, ExprKind, IntTy, NativeRef, Ty, UiBranches, UiEvent, UiNode, UiProp, UiTree, WidgetNode,
};
use crate::ui::{EventHandlerIr, IfNodeIr, UiNodeIr, WidgetNodeIr};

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
                UiNodeIr::If(i) => out.push(UiNode::Branches(self.ui_if(i))),
                _ => unreachable!("the typed `#[compose]` predicate admits only widgets and `if`s"),
            }
        }
        out
    }

    /// An `if`: its conditions in a cascade giving the index of the first
    /// arm whose condition holds, as the native expansion tests them, or
    /// `-1` when no arm does.
    fn ui_if(&mut self, i: &IfNodeIr) -> UiBranches {
        let mut select: syn::Expr = syn::parse_quote!(-1);
        for (index, branch) in i.branches.iter().enumerate().rev() {
            let index = syn::LitInt::new(&index.to_string(), proc_macro2::Span::call_site());
            select = match &branch.condition {
                Some(cond) => syn::parse_quote!(if #cond { #index } else { #select }),
                None => syn::parse_quote!(#index),
            };
        }
        let select = self.expr(&select, Some(&Ty::Int(IntTy::I32)));
        let select = self.coerce(select, &Ty::Int(IntTy::I32));
        let arms = i.branches.iter().map(|b| self.ui_nodes(&b.body)).collect();
        UiBranches {
            reactive: i.reactive,
            select,
            arms,
        }
    }

    /// The widget of the first namespace that describes `name`.
    fn find_widget(&self, name: &str) -> Option<NativeRef> {
        let catalog = self.cx.catalog;
        catalog.descriptions().iter().find_map(|d| {
            let entry = catalog.find_widget(d.namespace, name)?;
            Some(NativeRef {
                namespace: entry.namespace,
                id: entry.id?,
                item: CallableRef::WidgetSpawn(entry.item),
            })
        })
    }

    fn ui_widget(&mut self, w: &WidgetNodeIr) -> Option<WidgetNode> {
        let name = w.name.to_string();
        let span = self.span(&w.name);
        let Some(spawn) = self.find_widget(&name) else {
            self.error(
                codes::UNRESOLVED_NAME,
                span,
                format!("no widget `{name}` in the API catalog"),
            );
            return None;
        };
        let plan = w.resolve();
        let mut props = Vec::new();
        // The widget's defaults (`Kind::Default`) come with its spawn.
        for (authored, at) in plan.authored() {
            let at = Span::of(self.file, at);
            let reactive = match authored.class {
                Class::Property(_) => false,
                Class::Bound(_) => true,
                _ => unreachable!("the typed `#[compose]` predicate admits only properties"),
            };
            let prop = &authored.name;
            let catalog = self.cx.catalog;
            let Some((entry, item)) = catalog
                .find_prop(spawn.namespace, &name, prop)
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
            let value = self.ui_value(authored.value, &ty);
            props.push(UiProp {
                apply: NativeRef {
                    namespace: entry.namespace,
                    id: entry.id.expect("callable has an id"),
                    item,
                },
                value,
                reactive,
            });
        }
        let events = w.events.iter().filter_map(|e| self.ui_event(e)).collect();
        let children = self.ui_nodes(&w.children);
        Some(WidgetNode {
            spawn,
            id: None,
            props,
            events,
            children,
            span,
        })
    }

    /// `on E(handler::callback(args))` (see [`crate::hir::compose`]).
    fn ui_event(&mut self, e: &EventHandlerIr) -> Option<UiEvent> {
        let name = e.name.to_string();
        let span = self.span(&e.name);
        let catalog = self.cx.catalog;
        let Some(bind) = catalog.descriptions().iter().find_map(|d| {
            let entry = catalog.find_callable(
                d.namespace,
                &mut |c| matches!(c, CallableRef::EventBind(desc) if desc.name == name),
            )?;
            Some(NativeRef {
                namespace: entry.namespace,
                id: entry.id?,
                item: entry.item,
            })
        }) else {
            self.error(
                codes::UNRESOLVED_NAME,
                span,
                format!("no event `{name}` in the API catalog"),
            );
            return None;
        };
        let (syn::Expr::Call(call), Some(handler_path)) = (&e.callback, handler_path(&e.callback))
        else {
            unreachable!("the typed `#[compose]` predicate admits only `handler::callback(..)`");
        };
        let at = self.span(&call.func);
        let Some(ValueTarget::Res(Res::Def(def))) = self.resolve_value_path(&handler_path, at)
        else {
            return None;
        };
        let sig = self.cx.fn_sig(def, None);
        let handler = self.cx.instance(def, None);
        let deferred = match &self.cx.def(def).node {
            ItemNode::Fn { sig, .. } => sig.inputs.iter().any(|input| {
                matches!(input, syn::FnArg::Typed(pt)
                    if matches!(parse_role_type(&pt.ty), Ok(ComposeParamKind::Commands)))
            }),
            _ => false,
        };
        // The installation parameters: all but the entity.
        let entity = self.entity_ty(span);
        let installs = sig.params.iter().filter(|t| Some(*t) != entity.as_ref());
        let mut args = Vec::new();
        for (arg, ty) in call.args.iter().zip(installs) {
            let value = match crate::hir::compose::model_arg(arg) {
                Some(model) if matches!(ty, Ty::Ref(..)) => {
                    let path: syn::Expr = syn::parse_str(&model).expect("an identifier");
                    self.expr(&path, Some(ty))
                }
                _ => self.expr(arg, Some(ty)),
            };
            args.push(self.coerce(value, ty));
        }
        Some(UiEvent {
            bind,
            handler,
            args,
            deferred,
        })
    }

    /// An attribute value as the prop type `ty`, converted as `ui!` does
    /// with `Into::into`: through a described `From` impl of the prop type,
    /// and from `&str` to `String`.
    fn ui_value(&mut self, value: &syn::Expr, ty: &Ty) -> Expr {
        let e = self.expr(value, None);
        let found = self.shallow(&e.ty);
        let target = self.shallow(ty);
        if target == Ty::String && matches!(&found, Ty::Ref(_, inner) if **inner == Ty::Str) {
            let span = e.span;
            let v = self.fresh_ident("text");
            let body: syn::Expr = syn::parse_quote!(#v.to_string());
            return self.with_bindings(vec![(v, e, false)], &body, Some(ty), span);
        }
        if let Ty::Extern(x) = &target
            && found != target
        {
            let span = e.span;
            return self.described_into(e, x, span);
        }
        self.coerce(e, ty)
    }
}

/// `handler` of `handler::callback(..)`.
fn handler_path(callback: &syn::Expr) -> Option<syn::Path> {
    let syn::Expr::Call(call) = callback else {
        return None;
    };
    let syn::Expr::Path(func) = call.func.as_ref() else {
        return None;
    };
    Some(syn::Path::from(func.path.segments.first()?.ident.clone()))
}
