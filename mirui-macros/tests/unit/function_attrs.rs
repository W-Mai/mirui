use super::*;
use quote::quote;

#[test]
fn separates_body_declaration_and_conditional_attributes() {
    let function: syn::ItemFn = syn::parse_quote! {
        #[cfg(all())]
        #[doc = "A callback."]
        #[inline]
        #[cfg_attr(all(), cfg(any()), doc = "Conditional docs.", inline)]
        fn callback() {}
    };
    let FunctionAttributes {
        helper,
        declaration,
        conditional,
    } = classify_function_attributes(function.attrs, "callbacks").unwrap();
    assert_eq!(
        quote!(#(#helper)*).to_string(),
        quote!(
            #[cfg(all())]
            #[inline]
            #[cfg_attr(all(), cfg(any()), inline)]
        )
        .to_string()
    );
    assert_eq!(
        quote!(#(#declaration)*).to_string(),
        quote!(
            #[doc = "A callback."]
            #[cfg_attr(all(), doc = "Conditional docs.")]
        )
        .to_string()
    );
    assert_eq!(
        quote!(#(#conditional)*).to_string(),
        quote!(
            #[cfg(all())]
            #[cfg_attr(all(), cfg(any()))]
        )
        .to_string()
    );
}

#[test]
fn rejects_invalid_conditional_attributes_in_every_callback_lane() {
    for context in [
        "systems",
        "event callbacks",
        "timers",
        "views",
        "animations",
    ] {
        for function in [
            syn::parse_quote!(
                #[cfg_attr()]
                fn callback() {}
            ),
            syn::parse_quote!(
                #[cfg_attr(all())]
                fn callback() {}
            ),
            syn::parse_quote!(
                #[cfg_attr(all(), cfg_attr(all(), inline))]
                fn callback() {}
            ),
        ] {
            let function: syn::ItemFn = function;
            assert!(classify_function_attributes(function.attrs, context).is_err());
        }
    }
}
