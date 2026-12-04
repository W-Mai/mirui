//! Signature shape shared by the attribute roles that expand to a plain function.

use syn::spanned::Spanned;
use syn::{ItemFn, ReturnType};

/// Reject qualifiers, generics and a declared return type; `noun` is the plural
/// role name used in the diagnostics.
pub fn validate_role_signature(function: &ItemFn, noun: &str) -> syn::Result<()> {
    let signature = &function.sig;
    let qualifier = signature
        .constness
        .map(|token| (token.span(), "`const`"))
        .or_else(|| signature.asyncness.map(|token| (token.span(), "async")))
        .or_else(|| signature.unsafety.map(|token| (token.span(), "unsafe")));
    if let Some((span, qualifier)) = qualifier {
        return Err(syn::Error::new(
            span,
            format!("{noun} cannot be {qualifier}"),
        ));
    }
    if let Some(abi) = &signature.abi {
        return Err(syn::Error::new_spanned(
            abi,
            format!("{noun} cannot declare an ABI"),
        ));
    }
    if !signature.generics.params.is_empty() || signature.generics.where_clause.is_some() {
        return Err(syn::Error::new_spanned(
            &signature.generics,
            format!("{noun} cannot be generic"),
        ));
    }
    if let Some(variadic) = &signature.variadic {
        return Err(syn::Error::new_spanned(
            variadic,
            format!("{noun} cannot be variadic"),
        ));
    }
    if !matches!(signature.output, ReturnType::Default) {
        return Err(syn::Error::new_spanned(
            &signature.output,
            format!("{noun} return `()` implicitly"),
        ));
    }
    Ok(())
}
