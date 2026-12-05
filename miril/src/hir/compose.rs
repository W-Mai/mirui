//! Which `#[compose]` functions the typed pipeline owns: those whose
//! parameters are models declared in the same file and scalars, and whose
//! body is one `ui!` tree of layout widgets the API catalog describes and
//! `if`s, where every entry the shared resolver gives a widget lowers to a
//! described native call. The role lowering keeps the others.

use std::collections::{BTreeMap, BTreeSet};

use syn::ItemFn;

use super::system::{Described, Locals};
use crate::compose::{ComposeParamKind, parse_role_type};
use crate::resolve::{Binding, Class, Kind, WidgetPlan};
use crate::ui::{UiNodeIr, UiWidgetKind};

/// A widget as typed `ui!` code sees it.
#[derive(Clone, Debug, Default)]
pub struct WidgetShape {
    /// The widget's own props and the common props of its namespace.
    pub props: BTreeSet<String>,
}

/// Whether `f` is a `#[compose]` typed code compiles (see the module docs).
pub fn typed(f: &ItemFn, locals: &Locals, described: &Described) -> bool {
    let scalar = |ty: &syn::Type| {
        matches!(ty, syn::Type::Path(p) if p.qself.is_none()
            && p.path.get_ident().is_some_and(|i| ["bool", "i32", "u32", "Fixed"].iter().any(|s| i == s)))
    };
    let local_model = |ty: &syn::Type| {
        matches!(ty, syn::Type::Path(p) if p.qself.is_none()
            && p.path.segments.len() == 1
            && locals.is_model(&p.path.segments[0].ident.to_string()))
    };
    let entity = |ty: &syn::Type| matches!(ty, syn::Type::Path(p) if p.qself.is_none() && p.path.is_ident("Entity"));
    super::has_attr(&f.attrs, "compose")
        && super::ROLE_ATTRS
            .iter()
            .filter(|r| **r != "compose")
            .all(|r| !super::has_attr(&f.attrs, r))
        && f.sig.generics.params.is_empty()
        && match &f.sig.output {
            syn::ReturnType::Default => true,
            syn::ReturnType::Type(_, ty) => entity(ty),
        }
        && f.sig.inputs.iter().all(|input| {
            let syn::FnArg::Typed(pt) = input else {
                return false;
            };
            matches!(pt.pat.as_ref(), syn::Pat::Ident(_))
                && match parse_role_type(&pt.ty) {
                    Ok(ComposeParamKind::ModelRead(ty)) => local_model(&ty),
                    Ok(ComposeParamKind::Plain(ty)) => scalar(&ty),
                    _ => false,
                }
        })
        && ui_body(&f.block).is_some_and(|tokens| {
            let params = f
                .sig
                .inputs
                .iter()
                .filter_map(|input| match input {
                    syn::FnArg::Typed(pt) => match pt.pat.as_ref() {
                        syn::Pat::Ident(i) => Some(i.ident.to_string()),
                        _ => None,
                    },
                    syn::FnArg::Receiver(_) => None,
                })
                .collect();
            crate::ui::parse_ui(tokens).is_ok_and(|tree| {
                tree.root.is_none() && nodes(&tree.nodes, &described.widgets, &params)
            })
        })
}

/// The tokens of the single `ui!` the block consists of.
pub fn ui_body(block: &syn::Block) -> Option<proc_macro2::TokenStream> {
    let [stmt] = block.stmts.as_slice() else {
        return None;
    };
    let mac = match stmt {
        syn::Stmt::Macro(m) => &m.mac,
        syn::Stmt::Expr(syn::Expr::Macro(m), _) => &m.mac,
        _ => return None,
    };
    mac.path.is_ident("ui").then(|| mac.tokens.clone())
}

fn nodes(
    nodes: &[UiNodeIr],
    widgets: &BTreeMap<String, WidgetShape>,
    params: &BTreeSet<String>,
) -> bool {
    nodes.iter().all(|node| match node {
        UiNodeIr::Widget(w) => {
            let Some(shape) = widgets.get(&w.name.to_string()) else {
                return false;
            };
            w.kind == UiWidgetKind::Layout
                && w.events.is_empty()
                && w.enchants.is_empty()
                && w.transitions.is_empty()
                && w.enter.is_none()
                && w.exit.is_none()
                && lowered(&w.resolve(), shape, params)
                && self::nodes(&w.children, widgets, params)
        }
        // The native expansion rejects `$` control flow directly inside a
        // `$ if` arm, and reads a bare-path `$` condition as a signal.
        UiNodeIr::If(i) => i.branches.iter().all(|b| {
            b.condition
                .as_ref()
                .is_none_or(|c| !i.reactive || !matches!(c, syn::Expr::Path(_)))
                && (!i.reactive || !reactive_control(&b.body))
                && self::nodes(&b.body, widgets, params)
        }),
        _ => false,
    })
}

/// Whether `nodes` hold `$` control flow outside any widget.
fn reactive_control(nodes: &[UiNodeIr]) -> bool {
    nodes.iter().any(|node| match node {
        UiNodeIr::If(i) => i.reactive || i.branches.iter().any(|b| reactive_control(&b.body)),
        UiNodeIr::Match(m) => m.reactive || m.arms.iter().any(|a| reactive_control(&a.body)),
        UiNodeIr::Walk(w) => w.reactive || reactive_control(&w.body),
        UiNodeIr::Niche(n) => reactive_control(&n.body),
        _ => false,
    })
}

/// Whether every entry of `plan` has a native lowering the catalog
/// describes: the widget's defaults come with its spawn callable, a static
/// property value goes through the prop's apply callable, and a `$` value
/// of a reactive property through the same callable in an effect.
fn lowered(plan: &WidgetPlan<'_>, shape: &WidgetShape, params: &BTreeSet<String>) -> bool {
    plan.errors.is_empty()
        && plan.entries.iter().all(|entry| match &entry.kind {
            Kind::Default(_) => true,
            Kind::Authored(a) => {
                shape.props.contains(&a.name)
                    && match (&a.binding, &a.class) {
                        (Binding::Static, Class::Property(_)) => true,
                        (Binding::Reactive, Class::Bound(prop)) => {
                            bound(prop.rust_name, a.value, params)
                        }
                        _ => false,
                    }
            }
            Kind::Inferred(_) => false,
        })
}

/// A `$` value the native expansion applies with `Into::into` in a plain
/// widget effect. A bare path reads a signal, a compose input may install
/// once, and text and page bindings have their own lowerings.
fn bound(property: &str, value: &syn::Expr, params: &BTreeSet<String>) -> bool {
    !["TextContent", "Page", "PageTransition"].contains(&property)
        && !matches!(value, syn::Expr::Path(_))
        && !direct_param(value, params)
}

/// Whether `value` is one of the compose's parameters, possibly in
/// parentheses or a block of its own.
fn direct_param(value: &syn::Expr, params: &BTreeSet<String>) -> bool {
    match value {
        syn::Expr::Path(p) => p
            .path
            .get_ident()
            .is_some_and(|i| params.contains(&i.to_string())),
        syn::Expr::Paren(p) => direct_param(&p.expr, params),
        syn::Expr::Group(g) => direct_param(&g.expr, params),
        syn::Expr::Block(b) => match b.block.stmts.as_slice() {
            [syn::Stmt::Expr(e, None)] => direct_param(e, params),
            _ => false,
        },
        _ => false,
    }
}
