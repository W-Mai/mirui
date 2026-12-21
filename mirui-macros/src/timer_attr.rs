use crate::child_scope::ChildScope;
use crate::function_attrs::{FunctionAttributes, classify_function_attributes};
use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{Expr, Ident, ItemFn};

use miril::binding::{BindingCapability, BindingSource, BindingSpec, ModelSource};
use miril::signature::validate_role_signature;
use miril::timer::{TimerArgs, TimerScheduleIr};

fn lower_schedule(schedule: &TimerScheduleIr) -> TokenStream {
    match schedule {
        TimerScheduleIr::After(period) => {
            quote!(::mirui::__macro_support::TimerSchedule::after(#period))
        }
        TimerScheduleIr::Every(period) => {
            quote!(::mirui::__macro_support::TimerSchedule::every(#period))
        }
        TimerScheduleIr::Repeat { count, period } => {
            quote!(::mirui::__macro_support::TimerSchedule::repeat(#count, #period))
        }
        TimerScheduleIr::Until { deadline, period } => {
            quote!(::mirui::__macro_support::TimerSchedule::until(#deadline, #period))
        }
    }
}

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let args = syn::parse2::<TimerArgs>(attr)?;
    let function = syn::parse2::<ItemFn>(item)?;
    validate_role_signature(&function, "timers")?;
    let bindings = BindingSpec::parse_timer_parameters(&function.sig.inputs)?;
    lower(function, args, bindings)
}

fn lower(
    function: ItemFn,
    args: TimerArgs,
    bindings: Vec<BindingSpec>,
) -> syn::Result<TokenStream> {
    let function_name = function.sig.ident;
    let visibility = function.vis;
    let attributes = classify_function_attributes(function.attrs, "timers")?;
    let body = function.block;
    let schedule: Expr = syn::parse2(lower_schedule(&args.schedule))?;
    let schedule = ChildScope::expression(&schedule);
    let helper_name = format_ident!(
        "__mirui_timer_body_{function_name}",
        span = Span::mixed_site()
    );
    let helper_parameters = bindings
        .iter()
        .map(lower_helper_parameter)
        .collect::<syn::Result<Vec<_>>>()?;
    let helper_arguments = bindings
        .iter()
        .map(|binding| binding.name.clone())
        .collect::<Vec<_>>();

    let mut models = Vec::new();
    let mut entity = None;
    let mut commands = None;
    for binding in &bindings {
        match &binding.source {
            BindingSource::Model(ModelSource::Registered { ty }) => {
                models.push((binding.name.clone(), ChildScope::ty(ty)));
            }
            BindingSource::Capability(BindingCapability::Entity) => {
                entity = Some(binding.name.clone());
            }
            BindingSource::Capability(BindingCapability::Commands) => {
                commands = Some(binding.name.clone());
            }
            _ => {
                return Err(syn::Error::new(
                    binding.syntax.span(),
                    "binding role is not available in `#[timer]`",
                ));
            }
        }
    }

    let registration_inputs = models
        .iter()
        .map(|(name, ty)| quote!(#name: <#ty as ::mirui::core::model::BindType>::Shared));
    let captures = models.iter().map(|(name, _)| {
        let captured = capture_name(name);
        quote!(let #captured = ::mirui::core::model::SharedValue::share(&#name);)
    });
    let model_aliases = models.iter().map(|(name, _)| {
        let captured = capture_name(name);
        quote!(let #name = &#captured;)
    });
    let callback_entity = internal_ident("entity");
    let deferred_commands = internal_ident("commands");
    let entity_alias = entity
        .as_ref()
        .map(|name| quote!(let #name = #callback_entity;));
    let commands_alias = commands
        .as_ref()
        .map(|name| quote!(let #name = #deferred_commands;));

    let output = if models.is_empty() {
        quote! {
            fn __run(
                #callback_entity: ::mirui::ecs::Entity,
                #deferred_commands: ::mirui::__macro_support::DeferredCommands<'_>,
            ) {
                #entity_alias
                #commands_alias
                super::#helper_name(#(#helper_arguments),*);
            }

            pub fn timer() -> ::mirui::core::timer::Timer {
                ::mirui::__macro_support::static_timer(#schedule, __run)
            }
        }
    } else {
        let first_model = &models[0].0;
        let callback = quote! {
            move |
                #callback_entity: ::mirui::ecs::Entity,
                #deferred_commands: ::mirui::__macro_support::DeferredCommands<'_>,
            | {
                #(#model_aliases)*
                #entity_alias
                #commands_alias
                super::#helper_name(#(#helper_arguments),*);
            }
        };
        let constructor = quote!(::mirui::__macro_support::bound_timer(
            #schedule,
            &#first_model,
            callback,
        ));
        let constructor = models.iter().skip(1).fold(constructor, |timer, (name, _)| {
            quote!(::mirui::__macro_support::require_timer_model(#timer, &#name))
        });
        quote! {
            pub fn timer(#(#registration_inputs),*) -> ::mirui::core::timer::Timer {
                #(#captures)*
                let callback = #callback;
                #constructor
            }
        }
    };

    let FunctionAttributes {
        helper,
        declaration,
        conditional,
    } = attributes;
    Ok(quote! {
        #(#helper)*
        #[doc(hidden)]
        fn #helper_name(#(#helper_parameters),*) {
            #body
        }

        #(#conditional)*
        #(#declaration)*
        #[allow(non_snake_case, non_camel_case_types)]
        #visibility mod #function_name {
            #[allow(unused_imports)]
            use super::*;

            #output
        }
    })
}

fn lower_helper_parameter(binding: &BindingSpec) -> syn::Result<TokenStream> {
    let name = &binding.name;
    match &binding.source {
        BindingSource::Model(ModelSource::Registered { ty }) => {
            Ok(quote!(#name: &<#ty as ::mirui::core::model::BindType>::Shared))
        }
        BindingSource::Capability(BindingCapability::Entity) => {
            Ok(quote!(#name: ::mirui::ecs::Entity))
        }
        BindingSource::Capability(BindingCapability::Commands) => Ok(quote!(
            mut #name: ::mirui::__macro_support::DeferredCommands<'_>
        )),
        _ => Err(syn::Error::new(
            binding.syntax.span(),
            "binding role is not available in `#[timer]`",
        )),
    }
}

fn capture_name(name: &Ident) -> Ident {
    format_ident!("__mirui_model_{name}", span = Span::mixed_site())
}

fn internal_ident(name: &str) -> Ident {
    format_ident!("__mirui_{name}", span = Span::mixed_site())
}

#[cfg(test)]
#[path = "../tests/unit/timer_attr/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/unit/timer_attr/export_arg_tests.rs"]
mod export_arg_tests;
