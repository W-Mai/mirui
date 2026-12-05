//! `impl Trait` in argument position: each one is an anonymous type
//! parameter of the function with the written bounds, as in Rust
//! (`fn f(g: impl Fn(i32) -> i32)` is `fn f<G: Fn(i32) -> i32>(g: G)`).

use syn::visit_mut::VisitMut;

/// Replace each `impl Trait` in the parameter types of `sig` by a new
/// type parameter.
pub(super) fn desugar_impl_args(sig: &mut syn::Signature) {
    struct Collect {
        params: Vec<syn::TypeParam>,
    }
    impl VisitMut for Collect {
        fn visit_type_mut(&mut self, t: &mut syn::Type) {
            if let syn::Type::ImplTrait(it) = t {
                let span = proc_macro2::Span::call_site();
                let ident = syn::Ident::new(&format!("__impl_{}", self.params.len()), span);
                let bounds = it.bounds.clone();
                self.params.push(syn::TypeParam {
                    attrs: Vec::new(),
                    ident: ident.clone(),
                    colon_token: Some(Default::default()),
                    bounds,
                    eq_token: None,
                    default: None,
                });
                *t = syn::parse_quote!(#ident);
                return;
            }
            // Not inside `fn(..)` types: `impl Trait` is not allowed there.
            if matches!(t, syn::Type::BareFn(_)) {
                return;
            }
            syn::visit_mut::visit_type_mut(self, t);
        }
    }
    let mut c = Collect { params: Vec::new() };
    for input in &mut sig.inputs {
        if let syn::FnArg::Typed(pt) = input {
            c.visit_type_mut(&mut pt.ty);
        }
    }
    for p in c.params {
        sig.generics.params.push(syn::GenericParam::Type(p));
    }
    desugar_std_iterators(sig);
}

/// A returned `std::vec::Drain<'a, T>` is the iterator it is: `impl
/// DoubleEndedIterator<Item = T> + 'a`, an iterator value whose chain the
/// body decides and the caller consumes.
fn desugar_std_iterators(sig: &mut syn::Signature) {
    let syn::ReturnType::Type(_, t) = &mut sig.output else {
        return;
    };
    let syn::Type::Path(tp) = t.as_ref() else {
        return;
    };
    if tp.qself.is_some() {
        return;
    }
    let names: Vec<String> = tp
        .path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    if !matches!(
        names[..],
        ["std" | "alloc", "vec", "Drain"] | ["vec", "Drain"]
    ) {
        return;
    }
    let Some(syn::PathArguments::AngleBracketed(a)) = tp.path.segments.last().map(|s| &s.arguments)
    else {
        return;
    };
    let mut item = None;
    let mut lifetime = None;
    for arg in &a.args {
        match arg {
            syn::GenericArgument::Type(t) => item = Some(t.clone()),
            syn::GenericArgument::Lifetime(l) => lifetime = Some(l.clone()),
            _ => {}
        }
    }
    let Some(item) = item else {
        return;
    };
    **t = match lifetime {
        Some(l) => syn::parse_quote!(impl DoubleEndedIterator<Item = #item> + #l),
        None => syn::parse_quote!(impl DoubleEndedIterator<Item = #item>),
    };
}
