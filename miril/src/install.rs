//! `#[install]` declaration rules shared by `mirui-macros` and `mircc`.

use proc_macro2::TokenStream;
use syn::{FnArg, Ident, ItemFn, Type};

use crate::compose::{ComposeParamKind, parse_role_type};

/// Parse the attribute arguments, returning whether the installer is exported.
pub fn parse_install_export(arguments: &TokenStream) -> syn::Result<bool> {
    if arguments.is_empty() {
        return Ok(false);
    }
    if syn::parse2::<Ident>(arguments.clone()).is_ok_and(|arg| arg == "export") {
        return Ok(true);
    }
    Err(syn::Error::new_spanned(arguments, "expected bare `export`"))
}

pub fn validate_install_signature(function: &ItemFn) -> syn::Result<()> {
    if function.sig.asyncness.is_some() || function.sig.unsafety.is_some() {
        return Err(syn::Error::new_spanned(
            &function.sig,
            "installers must be synchronous and safe",
        ));
    }
    Ok(())
}

/// A parameter following `Setup`: a captured value or Model binding.
pub fn parse_install_capture(ty: &Type) -> syn::Result<ComposeParamKind> {
    let kind = parse_role_type(ty)?;
    match kind {
        ComposeParamKind::ModelRead(_)
        | ComposeParamKind::ModelOptional(_)
        | ComposeParamKind::Plain(_) => Ok(kind),
        _ => Err(syn::Error::new_spanned(
            ty,
            "installer captures must be values or Model bindings",
        )),
    }
}

/// Check every parameter after the leading `Setup` one.
pub fn validate_install_captures(function: &ItemFn) -> syn::Result<()> {
    for input in function.sig.inputs.iter().skip(1) {
        let FnArg::Typed(parameter) = input else {
            return Err(syn::Error::new_spanned(input, "unexpected receiver"));
        };
        parse_install_capture(&parameter.ty)?;
    }
    Ok(())
}
