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
}
