//! `#[event]` declaration rules shared by `mirui-macros` and `mircc`.

use std::collections::HashSet;

use proc_macro2::TokenStream;
use syn::{FnArg, Ident, ItemFn, Pat, Type};

use crate::binding::{BindingCapability, BindingSource, BindingSpec, MAX_FETCH_ARITY};

/// One declared parameter of an event callback.
pub enum EventParameter {
    Binding(Box<BindingSpec>),
    /// A value supplied where the callback is bound.
    Value {
        name: Ident,
        ty: Box<Type>,
    },
}

pub fn reject_event_arguments(arguments: &TokenStream) -> syn::Result<()> {
    if arguments.is_empty() {
        return Ok(());
    }
    Err(syn::Error::new_spanned(
        arguments,
        "`#[event]` does not take arguments",
    ))
}

pub fn validate_event_signature(function: &ItemFn) -> syn::Result<()> {
    let signature = &function.sig;
    if signature.constness.is_some()
        || signature.asyncness.is_some()
        || signature.unsafety.is_some()
        || signature.abi.is_some()
        || signature.variadic.is_some()
        || !signature.generics.params.is_empty()
        || signature.generics.where_clause.is_some()
    {
        return Err(syn::Error::new_spanned(
            signature,
            "event callbacks use a non-generic safe synchronous function",
        ));
    }
    Ok(())
}

pub fn parse_event_parameters<'input>(
    inputs: impl IntoIterator<Item = &'input FnArg>,
) -> syn::Result<Vec<EventParameter>> {
    let mut parameters = Vec::new();
    let mut names = HashSet::new();
    let mut payload_seen = false;
    let mut entity_seen = false;
    let mut commands_seen = false;
    let mut fetch_count = 0;
    for input in inputs {
        let FnArg::Typed(parameter) = input else {
            return Err(syn::Error::new_spanned(
                input,
                "event callbacks cannot have a receiver",
            ));
        };
        if let Some(attribute) = parameter.attrs.first() {
            return Err(syn::Error::new_spanned(
                attribute,
                "event parameters do not accept attributes",
            ));
        }
        let Pat::Ident(pattern) = &*parameter.pat else {
            return Err(syn::Error::new_spanned(
                &parameter.pat,
                "event parameters use plain identifiers",
            ));
        };
        if pattern.by_ref.is_some() || pattern.mutability.is_some() || pattern.subpat.is_some() {
            return Err(syn::Error::new_spanned(
                pattern,
                "event parameters use plain identifiers",
            ));
        }
        let name = pattern.ident.clone();
        if !names.insert(name.to_string()) {
            return Err(syn::Error::new(name.span(), "duplicate event parameter"));
        }
        let Some(binding) = BindingSpec::parse_event_parameter(name.clone(), &parameter.ty)? else {
            parameters.push(EventParameter::Value {
                name,
                ty: parameter.ty.clone(),
            });
            continue;
        };
        let unique = match &binding.source {
            BindingSource::Event => Some((&mut payload_seen, "event")),
            BindingSource::Capability(BindingCapability::Entity) => {
                Some((&mut entity_seen, "entity"))
            }
            BindingSource::Capability(BindingCapability::Commands) => {
                Some((&mut commands_seen, "commands"))
            }
            BindingSource::Resource(_) | BindingSource::Query(_) => {
                if fetch_count == MAX_FETCH_ARITY {
                    return Err(syn::Error::new(
                        binding.syntax.span(),
                        format!(
                            "event callbacks support at most {MAX_FETCH_ARITY} resource/query parameters"
                        ),
                    ));
                }
                fetch_count += 1;
                None
            }
            _ => None,
        };
        if let Some((seen, role)) = unique {
            if *seen {
                return Err(syn::Error::new(
                    binding.syntax.span(),
                    format!("event callbacks accept at most one `{role}!` parameter"),
                ));
            }
            *seen = true;
        }
        parameters.push(EventParameter::Binding(Box::new(binding)));
    }
    Ok(parameters)
}
