use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{FnArg, Ident, ItemFn, ReturnType, parse_quote};

pub fn expand(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let exported = !attr.is_empty();
    if exported && !syn::parse2::<Ident>(attr.clone()).is_ok_and(|arg| arg == "export") {
        return Err(syn::Error::new_spanned(attr, "expected bare `export`"));
    }
    let mut function: ItemFn = syn::parse2(item)?;
    if function.sig.asyncness.is_some() || function.sig.unsafety.is_some() {
        return Err(syn::Error::new_spanned(
            &function.sig,
            "installers must be synchronous and safe",
        ));
    }
    if exported {
        function.attrs.push(parse_quote!(#[allow(dead_code)]));
    }
    if function.sig.inputs.len() == 1 {
        return Ok(quote!(#function));
    }
    let mut original = function.sig.inputs.clone().into_iter();
    let Some(FnArg::Typed(setup)) = original.next() else {
        return Err(syn::Error::new_spanned(
            &function.sig,
            "expected a Setup parameter",
        ));
    };
    let mut args = Vec::new();
    let mut outer = syn::punctuated::Punctuated::<_, syn::Token![,]>::new();
    let mut original: Vec<_> = original.collect();
    let mut checks = Vec::new();
    for (index, arg) in original.iter_mut().enumerate() {
        let FnArg::Typed(parameter) = arg else {
            return Err(syn::Error::new_spanned(arg, "unexpected receiver"));
        };
        let name = format_ident!(
            "__mirui_install_arg_{index}",
            span = proc_macro2::Span::mixed_site()
        );
        let attrs = crate::function_attrs::cfg_attrs(&parameter.attrs);
        match miril::compose::parse_role_type(&parameter.ty)? {
            miril::compose::ComposeParamKind::ModelRead(ty)
            | miril::compose::ComposeParamKind::ModelMut(ty) => {
                *parameter.ty = parse_quote!(<#ty as ::mirui::core::model::BindType>::Shared);
                checks.push(quote!(#(#attrs)* setup.__assert_binding(&#name);));
            }
            miril::compose::ComposeParamKind::ModelOptional(ty) => {
                *parameter.ty = parse_quote!(::core::option::Option<<#ty as ::mirui::core::model::BindType>::Shared>);
                checks.push(quote!(#(#attrs)* if let Some(model) = &#name { setup.__assert_binding(model); }));
            }
            miril::compose::ComposeParamKind::Plain(_) => {}
            _ => {
                return Err(syn::Error::new_spanned(
                    &parameter.ty,
                    "installer captures must be values or Model bindings",
                ));
            }
        }
        let mut captured = parameter.clone();
        captured.pat = parse_quote!(#name);
        outer.push(FnArg::Typed(captured));
        args.push(quote!(#(#attrs)* #name));
    }
    let body = function.block;
    let output = function.sig.output;
    function.sig.inputs = outer;
    function.sig.output = parse_quote!(-> impl ::core::ops::FnOnce(&mut ::mirui::app::Setup<'_>));
    let output = match output {
        ReturnType::Default => quote!(),
        other => quote!(#other),
    };
    function.block = parse_quote!({
        move |setup| {
            #(#checks)*
            (|#setup, #(#original),*| #output #body)(setup, #(#args),*)
        }
    });
    Ok(quote!(#function))
}
