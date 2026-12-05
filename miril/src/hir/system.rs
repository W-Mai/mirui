//! Which `#[system]` functions the typed pipeline owns: those whose
//! parameters are queries over components declared in the same file. The
//! role lowering keeps the others.

use std::collections::BTreeSet;

use syn::{Item, ItemFn};

use crate::compose::{ComposeParamKind, QueryItemIr, parse_role_type};

/// Names of the `#[component]` structs among `items`.
pub fn components(items: &[Item]) -> BTreeSet<String> {
    items
        .iter()
        .filter_map(|item| match item {
            Item::Struct(s) if super::has_attr(&s.attrs, "component") => Some(s.ident.to_string()),
            _ => None,
        })
        .collect()
}

/// Whether `f` is a `#[system]` typed code compiles: no generics, no
/// result, and every parameter a `query!` over `components`.
pub fn typed(f: &ItemFn, components: &BTreeSet<String>) -> bool {
    let local = |ty: &syn::Type| {
        matches!(ty, syn::Type::Path(p) if p.qself.is_none()
            && p.path.segments.len() == 1
            && components.contains(&p.path.segments[0].ident.to_string()))
    };
    super::has_attr(&f.attrs, "system")
        && super::ROLE_ATTRS
            .iter()
            .filter(|r| **r != "system")
            .all(|r| !super::has_attr(&f.attrs, r))
        && f.sig.generics.params.is_empty()
        && matches!(f.sig.output, syn::ReturnType::Default)
        && f.sig.inputs.iter().all(|input| {
            let syn::FnArg::Typed(pt) = input else {
                return false;
            };
            let Ok(ComposeParamKind::Query(q)) = parse_role_type(&pt.ty) else {
                return false;
            };
            q.items.iter().all(|item| match item {
                QueryItemIr::Entity(_) => true,
                QueryItemIr::Component { ty, optional, .. } => !optional && local(ty),
            }) && q.filters.iter().all(|f| local(&f.ty))
        })
}
