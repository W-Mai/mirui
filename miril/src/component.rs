//! `#[component]` declaration rules shared by `mirui-macros` and `mircc`.

use proc_macro2::TokenStream;

pub fn reject_component_arguments(arguments: &TokenStream) -> syn::Result<()> {
    if arguments.is_empty() {
        return Ok(());
    }
    Err(syn::Error::new_spanned(
        arguments,
        "`#[component]` does not accept arguments; declare Model fields with `model!(T)`",
    ))
}

/// Parse the data dependencies of a component. The native macro and the
/// module compiler must consume the same helper attribute.
pub fn take_requirements(
    attrs: &mut Vec<syn::Attribute>,
    name: &syn::Ident,
    generics: &syn::Generics,
) -> syn::Result<Vec<syn::Type>> {
    use quote::{ToTokens, quote};
    use syn::{Type, punctuated::Punctuated};

    let Some(index) = attrs.iter().position(|a| a.path().is_ident("requires")) else {
        return Ok(Vec::new());
    };
    let attr = attrs.remove(index);
    if let Some(duplicate) = attrs.iter().find(|a| a.path().is_ident("requires")) {
        return Err(syn::Error::new_spanned(
            duplicate,
            "list all required components in one `#[requires(...)]` attribute",
        ));
    }
    let types = attr.parse_args_with(Punctuated::<Type, syn::Token![,]>::parse_terminated)?;
    if types.is_empty() {
        return Err(syn::Error::new_spanned(
            attr,
            "expected at least one required component type",
        ));
    }
    let (_, args, _) = generics.split_for_impl();
    let own = quote!(#name #args).to_string();
    let mut seen = std::collections::BTreeSet::new();
    for ty in &types {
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
    Ok(types.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::{ItemStruct, parse_quote};

    #[test]
    fn checks_requirement_declarations_at_the_type() {
        let invalid: [ItemStruct; 5] = [
            parse_quote!(
                #[requires()]
                struct Test;
            ),
            parse_quote!(
                #[requires(Self)]
                struct Test;
            ),
            parse_quote!(
                #[requires(Test<T>)]
                struct Test<T>(T);
            ),
            parse_quote!(
                #[requires(A, A)]
                struct Test;
            ),
            parse_quote!(
                #[requires(A)]
                #[requires(B)]
                struct Test;
            ),
        ];
        for mut item in invalid {
            assert!(take_requirements(&mut item.attrs, &item.ident, &item.generics).is_err());
        }
        let mut item: ItemStruct = parse_quote!(
            #[requires(another::Test, State<T>,)]
            #[derive(Default)]
            struct Test<T>(T);
        );
        assert_eq!(
            take_requirements(&mut item.attrs, &item.ident, &item.generics)
                .unwrap()
                .len(),
            2
        );
        assert!(item.attrs[0].path().is_ident("derive"));
    }
}
