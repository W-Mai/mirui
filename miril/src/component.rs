//! `#[component]` declaration rules shared by `mirui-macros` and `mircc`.

use proc_macro2::TokenStream;

pub mod constraint;

/// Parse the direct same-entity dependencies on the declaration. Both
/// front ends subsequently check the resolved identities of these types.
pub fn requirements(
    arguments: TokenStream,
    name: &syn::Ident,
    generics: &syn::Generics,
) -> syn::Result<Vec<syn::Type>> {
    use quote::{ToTokens, quote};
    use syn::{Meta, Type, parse::Parser, punctuated::Punctuated};
    let mut required = Vec::new();
    for option in Punctuated::<Meta, syn::Token![,]>::parse_terminated.parse2(arguments)? {
        if !option.path().is_ident("requires") {
            return Err(syn::Error::new_spanned(
                option.path(),
                "unknown component option",
            ));
        }
        if !required.is_empty() {
            return Err(syn::Error::new_spanned(
                option,
                "duplicate component requirements",
            ));
        }
        let types = option
            .require_list()?
            .parse_args_with(Punctuated::<Type, syn::Token![,]>::parse_terminated)?;
        if types.is_empty() {
            return Err(syn::Error::new_spanned(
                option,
                "expected at least one required component type",
            ));
        }
        required.extend(types);
    }
    if required.is_empty() {
        return Ok(required);
    }
    let (_, args, _) = generics.split_for_impl();
    let own = quote!(#name #args).to_string();
    let mut seen = std::collections::BTreeSet::new();
    for ty in &required {
        let key = ty.to_token_stream().to_string();
        if key == "Self" || key == own {
            return Err(syn::Error::new_spanned(
                ty,
                "a component cannot require itself",
            ));
        }
        if !seen.insert(key) {
            return Err(syn::Error::new_spanned(ty, "duplicate required component"));
        }
    }
    Ok(required)
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;
    use syn::parse_quote;

    #[test]
    fn checks_requirement_declarations_at_the_type() {
        let parse = |tokens| requirements(tokens, &parse_quote!(Test), &parse_quote!(<T>));
        for invalid in [
            quote!(requires()),
            quote!(requires(Self)),
            quote!(requires(Test<T>)),
            quote!(requires(A, A)),
            quote!(requires(A), requires(B)),
            quote!(requires = A),
            quote!(other(A)),
        ] {
            assert!(parse(invalid).is_err());
        }
        assert!(parse(quote!()).unwrap().is_empty());
        assert_eq!(
            parse(quote!(requires(another::Test, State<T>),))
                .unwrap()
                .len(),
            2
        );
    }
}
