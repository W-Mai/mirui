//! Which `#[compose]` functions the typed pipeline owns: those whose
//! parameters are models declared in the same file and scalars, and whose
//! body is one `ui!` tree of widgets the API catalog describes, each
//! attribute a static value of a prop the catalog lists for the widget.
//! The role lowering keeps the others.

use std::collections::{BTreeMap, BTreeSet};

use syn::ItemFn;

use super::system::{Described, Locals};
use crate::compose::{ComposeParamKind, parse_role_type};
use crate::ui::UiNodeIr;

/// A widget as typed `ui!` code sees it.
#[derive(Clone, Debug, Default)]
pub struct WidgetShape {
    /// The prop a positional argument sets.
    pub primary: Option<String>,
    /// The widget's own props and the common props of its namespace whose
    /// values `ui!` passes as written.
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
            crate::ui::parse_ui(tokens)
                .is_ok_and(|tree| tree.root.is_none() && nodes(&tree.nodes, &described.widgets))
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

fn nodes(nodes: &[UiNodeIr], widgets: &BTreeMap<String, WidgetShape>) -> bool {
    nodes.iter().all(|node| match node {
        UiNodeIr::Widget(w) => {
            let Some(shape) = widgets.get(&w.name.to_string()) else {
                return false;
            };
            w.events.is_empty()
                && w.enchants.is_empty()
                && w.transitions.is_empty()
                && w.enter.is_none()
                && w.exit.is_none()
                && w.attrs.iter().all(|attr| {
                    !attr.reactive
                        && match &attr.name {
                            Some(name) if name == "id" => matches!(
                                &attr.value,
                                syn::Expr::Lit(syn::ExprLit {
                                    lit: syn::Lit::Str(_),
                                    ..
                                })
                            ),
                            Some(name) => shape.props.contains(&name.to_string()),
                            None => shape
                                .primary
                                .as_ref()
                                .is_some_and(|p| shape.props.contains(p)),
                        }
                })
                && self::nodes(&w.children, widgets)
        }
        _ => false,
    })
}
