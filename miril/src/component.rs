//! `#[component]` declaration rules shared by `mirui-macros` and `mircc`.

use proc_macro2::TokenStream;

pub mod constraint;

#[derive(Default)]
pub struct Options {
    pub required: Vec<syn::Type>,
    pub default_style: Option<mirui_schema::widget::DefaultStyle>,
}

/// Parse the direct same-entity dependencies on the declaration. Both
/// front ends subsequently check the resolved identities of these types.
pub fn options(
    arguments: TokenStream,
    name: &syn::Ident,
    generics: &syn::Generics,
) -> syn::Result<Options> {
    use quote::{ToTokens, quote};
    use syn::{Meta, Type, parse::Parser, punctuated::Punctuated};
    let mut required = Vec::new();
    let mut default_style = None;
    for option in Punctuated::<Meta, syn::Token![,]>::parse_terminated.parse2(arguments)? {
        if option.path().is_ident("default_style") {
            use mirui_schema::widget::DefaultStyle;
            if default_style.is_some() {
                return Err(syn::Error::new_spanned(option, "duplicate default style"));
            }
            let value = &option.require_name_value()?.value;
            let invalid =
                || syn::Error::new_spanned(value, "expected a common StylePreset constant");
            let syn::Expr::Path(v) = value else {
                return Err(invalid());
            };
            let path = &v.path;
            if v.qself.is_some()
                || path.leading_colon.is_some()
                || path.segments.len() != 2
                || path.segments[0].ident != "StylePreset"
                || path.segments.iter().any(|s| !s.arguments.is_empty())
            {
                return Err(invalid());
            }
            default_style = Some(
                DefaultStyle::preset(&path.segments[1].ident.to_string()).ok_or_else(invalid)?,
            );
            continue;
        }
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
        return Ok(Options {
            required,
            default_style,
        });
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
    Ok(Options {
        required,
        default_style,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;
    use syn::parse_quote;

    #[test]
    fn checks_requirement_declarations_at_the_type() {
        let parse =
            |tokens| options(tokens, &parse_quote!(Test), &parse_quote!(<T>)).map(|o| o.required);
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
