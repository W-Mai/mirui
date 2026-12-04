//! `#[compose]` declaration rules shared by `mirui-macros` and `mircc`.

use proc_macro2::TokenStream;
use syn::spanned::Spanned;
use syn::{FnArg, Ident, ItemFn, Pat, Type};

use crate::binding::{
    BindingCardinality, BindingSource, BindingSpec, COMPOSE_ROLES, LogicalType, ModelSource,
    RoleKind,
};

/// Role of one `#[compose]` parameter.
pub enum ComposeInput {
    Plain,
    Prop {
        name: Ident,
        ty: Box<Type>,
    },
    Model {
        name: Ident,
        ty: Box<Type>,
        optional: bool,
    },
}

/// Parse the attribute arguments, returning whether the function is exported.
pub fn parse_compose_export(arguments: &TokenStream) -> syn::Result<bool> {
    if arguments.is_empty() {
        return Ok(false);
    }
    if syn::parse2::<Ident>(arguments.clone()).is_ok_and(|arg| arg == "export") {
        return Ok(true);
    }
    Err(syn::Error::new_spanned(
        arguments,
        "`#[compose]` only accepts `export`; declare Model parameters as `name: model!(T)`",
    ))
}

pub fn validate_compose_signature(function: &ItemFn) -> syn::Result<()> {
    if function.sig.asyncness.is_some() {
        return Err(syn::Error::new(
            function.sig.asyncness.span(),
            "`#[compose]` does not support async functions",
        ));
    }
    Ok(())
}

pub fn parse_compose_input(input: &FnArg) -> syn::Result<ComposeInput> {
    let FnArg::Typed(parameter) = input else {
        return Err(syn::Error::new_spanned(
            input,
            "`#[compose]` functions cannot have a receiver; use a named parameter",
        ));
    };

    if let Pat::Ident(pattern) = &*parameter.pat
        && pattern.ident == "cx"
    {
        return Err(syn::Error::new(
            pattern.ident.span(),
            "`#[compose]` cannot have a parameter named `cx`; the attribute provides it",
        ));
    }

    let Some((role, type_role)) = COMPOSE_ROLES.classify(&parameter.ty, "#[compose]")? else {
        return Ok(ComposeInput::Plain);
    };
    if role == RoleKind::Prop {
        let ty = syn::parse2::<Type>(type_role.mac.tokens)?;
        let identifier = match &*parameter.pat {
            Pat::Ident(pattern) if pattern.by_ref.is_none() && pattern.subpat.is_none() => {
                pattern.ident.clone()
            }
            _ => {
                return Err(syn::Error::new_spanned(
                    &parameter.pat,
                    "Prop parameters must use an identifier",
                ));
            }
        };
        return Ok(ComposeInput::Prop {
            name: identifier,
            ty: Box::new(ty),
        });
    }
    debug_assert_eq!(role, RoleKind::Model);

    if let Some(attribute) = parameter.attrs.first() {
        return Err(syn::Error::new_spanned(
            attribute,
            "Compose Model parameters do not accept attributes",
        ));
    }
    let identifier = match &*parameter.pat {
        Pat::Ident(pattern)
            if pattern.by_ref.is_none()
                && pattern.mutability.is_none()
                && pattern.subpat.is_none() =>
        {
            pattern.ident.clone()
        }
        _ => {
            return Err(syn::Error::new_spanned(
                &parameter.pat,
                "Compose Model parameters must use a plain identifier",
            ));
        }
    };

    let Some(binding) = BindingSpec::parse_model_type_role(identifier, &parameter.ty)? else {
        return Err(syn::Error::new_spanned(
            &parameter.ty,
            "Compose Model parameters must use a direct `model!(...)` role",
        ));
    };
    let ty = match (&binding.source, &binding.logical_type) {
        (BindingSource::Model(ModelSource::Registered { .. }), LogicalType::Explicit(ty)) => {
            ty.clone()
        }
        (BindingSource::Model(ModelSource::ViewComponentField { .. }), _) => {
            return Err(syn::Error::new(
                binding.syntax.span(),
                "`#[compose]` Model parameters select registered instances; use `model!(T)` or `model!(optional T)`",
            ));
        }
        _ => {
            return Err(syn::Error::new(
                binding.syntax.span(),
                "Compose Model parameters must use `model!(T)` or `model!(optional T)`",
            ));
        }
    };
    let optional = match binding.cardinality {
        BindingCardinality::Required => false,
        BindingCardinality::Optional => true,
        BindingCardinality::Many => {
            return Err(syn::Error::new(
                binding.syntax.span(),
                "`#[compose]` Model parameters cannot have many cardinality",
            ));
        }
    };
    Ok(ComposeInput::Model {
        name: binding.name,
        ty,
        optional,
    })
}

/// Check every rule the native attribute applies to a declaration.
pub fn validate_compose_declaration(function: &ItemFn) -> syn::Result<()> {
    validate_compose_signature(function)?;
    for input in &function.sig.inputs {
        parse_compose_input(input)?;
    }
    Ok(())
}
