//! Which `#[system]` functions the typed pipeline owns: those whose
//! parameters are queries over components declared in the same file and
//! models declared there. The role lowering keeps the others.

use std::collections::BTreeSet;

use syn::{Item, ItemFn};

use crate::compose::{ComposeParamKind, QueryItemIr, parse_role_type};

/// The `#[component]` and `#[model]` structs of one file, by name.
#[derive(Default)]
pub struct Locals {
    components: BTreeSet<String>,
    models: BTreeSet<String>,
}

/// The structs of `items` a typed `#[system]` may name.
pub fn locals(items: &[Item]) -> Locals {
    let mut locals = Locals::default();
    for item in items {
        if let Item::Struct(s) = item {
            let name = s.ident.to_string();
            if super::has_attr(&s.attrs, "component") {
                locals.components.insert(name.clone());
            }
            if super::has_attr(&s.attrs, "model") {
                locals.models.insert(name);
            }
        }
    }
    locals
}

/// Whether `f` is a `#[system]` typed code compiles: no generics, no
/// result, and every parameter a `query!` over local components or a
/// `model!` of a local model.
pub fn typed(f: &ItemFn, locals: &Locals) -> bool {
    let named = |ty: &syn::Type, set: &BTreeSet<String>| {
        matches!(ty, syn::Type::Path(p) if p.qself.is_none()
            && p.path.segments.len() == 1
            && set.contains(&p.path.segments[0].ident.to_string()))
    };
    let local = |ty: &syn::Type| named(ty, &locals.components);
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
            match parse_role_type(&pt.ty) {
                Ok(ComposeParamKind::Query(q)) => {
                    q.items.iter().all(|item| match item {
                        QueryItemIr::Entity(_) => true,
                        QueryItemIr::Component { ty, optional, .. } => !optional && local(ty),
                    }) && q.filters.iter().all(|f| local(&f.ty))
                }
                Ok(ComposeParamKind::ModelRead(ty)) => named(&ty, &locals.models),
                _ => false,
            }
        })
}

/// Whether a parameter of a typed `#[system]` is a `query!`, which is no
/// parameter of the compiled function.
pub fn is_query(input: &syn::FnArg) -> bool {
    matches!(input, syn::FnArg::Typed(pt)
        if matches!(parse_role_type(&pt.ty), Ok(ComposeParamKind::Query(_))))
}
