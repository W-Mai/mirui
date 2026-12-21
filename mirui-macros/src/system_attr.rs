use miril::signature::validate_role_signature;
use miril::system::SystemArgs;
use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{Ident, ItemFn, LitStr, Type};

use crate::callback_lowering::{lower_fetched_parameter, lower_helper_parameter};
use crate::child_scope::ChildScope;
use crate::function_attrs::{FunctionAttributes, classify_function_attributes};
use miril::binding::{BindingCapability, BindingSource, BindingSpec, ModelSource};

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let args = syn::parse2::<SystemArgs>(attr)?;
    let function = syn::parse2::<ItemFn>(item)?;
    validate_role_signature(&function, "systems")?;
    let bindings = BindingSpec::parse_system_parameters(&function.sig.inputs)?;
    lower(function, args, bindings)
}

fn lower(
    function: ItemFn,
    args: SystemArgs,
    bindings: Vec<BindingSpec>,
) -> syn::Result<TokenStream> {
    let function_name = function.sig.ident;
    let visibility = function.vis;
    let attributes = classify_function_attributes(function.attrs, "systems")?;
    let body = function.block;
    let system_name = args
        .name
        .unwrap_or_else(|| LitStr::new(&function_name.to_string(), function_name.span()));
    let slot = args.order;
    let helper_name = format_ident!(
        "__mirui_system_body_{function_name}",
        span = Span::mixed_site()
    );
    let helper_parameters = bindings
        .iter()
        .map(|binding| lower_helper_parameter(binding, "#[system]"))
        .collect::<syn::Result<Vec<_>>>()?;
    let helper_arguments = bindings
        .iter()
        .map(|binding| binding.name.clone())
        .collect::<Vec<_>>();

    let mut models = Vec::new();
    let mut fetched_names = Vec::new();
    let mut fetched_types = Vec::new();
    let mut metadata = args
        .expect
        .iter()
        .map(|ty| {
            let ty = ChildScope::ty(ty);
            quote!(::mirui::__macro_support::SystemAccess::expect_component::<#ty>())
        })
        .collect::<Vec<_>>();
    let mut commands = None;

    for binding in &bindings {
        match &binding.source {
            BindingSource::Model(ModelSource::Registered { ty }) => {
                models.push((binding.name.clone(), ChildScope::ty(ty)));
            }
            BindingSource::Resource(_) | BindingSource::Query(_) => {
                let (marker, access) = lower_fetched_parameter(binding)?;
                fetched_names.push(binding.name.clone());
                let marker: Type = syn::parse2(marker)?;
                let marker = ChildScope::ty(&marker);
                fetched_types.push(quote!(#marker));
                for access in access {
                    let expression: syn::Expr = syn::parse2(access)?;
                    let expression = ChildScope::expression(&expression);
                    metadata.push(quote!(#expression));
                }
            }
            BindingSource::Capability(BindingCapability::Commands) => {
                commands = Some(binding.name.clone());
            }
            _ => {
                return Err(syn::Error::new(
                    binding.syntax.span(),
                    "binding role is not available in `#[system]`",
                ));
            }
        }
    }

    let registration_inputs = models
        .iter()
        .map(|(name, ty)| quote!(#name: <#ty as ::mirui::core::model::BindType>::Shared));
    let captures = models.iter().map(|(name, _)| {
        let captured = capture_name(name);
        quote!(
            let #captured = ::mirui::core::model::SharedValue::share(&#name);
        )
    });
    let model_aliases = models.iter().map(|(name, _)| {
        let captured = capture_name(name);
        quote!(let #name = &#captured;)
    });
    let world = internal_ident("world");
    let deferred_commands = internal_ident("commands");
    let fetch = lower_fetch(&fetched_names, &fetched_types, &system_name, &world);
    let commands_alias = commands
        .as_ref()
        .map(|name| quote!(let mut #name = #deferred_commands;));
    let metadata_const = quote! {
        const __ACCESS: &[::mirui::__macro_support::SystemAccess] = &[#(#metadata),*];
    };
    let has_metadata = !metadata.is_empty();
    let has_commands = commands.is_some();

    let output = if models.is_empty() {
        let callback = if has_commands {
            quote! {
                fn __run(
                    #world: &mut ::mirui::ecs::World,
                    #deferred_commands: ::mirui::__macro_support::DeferredCommands<'_>,
                ) -> ::core::result::Result<(), ::mirui::ecs::CommandError> {
                    #fetch
                    #commands_alias
                    super::#helper_name(#(#helper_arguments),*);
                    ::core::result::Result::Ok(())
                }
            }
        } else {
            quote! {
                fn __run(#world: &mut ::mirui::ecs::World)
                    -> ::core::result::Result<(), ::mirui::ecs::CommandError>
                {
                    #fetch
                    super::#helper_name(#(#helper_arguments),*);
                    ::core::result::Result::Ok(())
                }
            }
        };
        let constructor = if has_commands {
            unsafe_constructor(quote!(::mirui::__macro_support::deferred_system(
                #system_name,
                ::mirui::ecs::SystemSlot::#slot.priority(),
                __run,
            )))
        } else {
            unsafe_constructor(quote!(::mirui::__macro_support::static_system(
                #system_name,
                ::mirui::ecs::SystemSlot::#slot.priority(),
                __run,
            )))
        };
        let constructor = with_metadata(constructor, has_metadata);
        quote! {
            #callback

            pub const fn system() -> ::mirui::ecs::System {
                #constructor
            }
        }
    } else {
        let first_model = &models[0].0;
        let callback = if has_commands {
            quote! {
                move |
                    #world: &mut ::mirui::ecs::World,
                    #deferred_commands: ::mirui::__macro_support::DeferredCommands<'_>,
                | -> ::core::result::Result<(), ::mirui::ecs::CommandError> {
                    #(#model_aliases)*
                    #fetch
                    #commands_alias
                    super::#helper_name(#(#helper_arguments),*);
                    ::core::result::Result::Ok(())
                }
            }
        } else {
            quote! {
                move |#world: &mut ::mirui::ecs::World|
                    -> ::core::result::Result<(), ::mirui::ecs::CommandError>
                {
                    #(#model_aliases)*
                    #fetch
                    super::#helper_name(#(#helper_arguments),*);
                    ::core::result::Result::Ok(())
                }
            }
        };
        let constructor = if has_commands {
            unsafe_constructor(quote!(::mirui::__macro_support::bound_deferred_system(
                #system_name,
                ::mirui::ecs::SystemSlot::#slot.priority(),
                &#first_model,
                callback,
            )))
        } else {
            unsafe_constructor(quote!(::mirui::__macro_support::bound_system(
                #system_name,
                ::mirui::ecs::SystemSlot::#slot.priority(),
                &#first_model,
                callback,
            )))
        };
        let constructor = models.iter().skip(1).fold(constructor, |system, (name, _)| {
            quote!(::mirui::__macro_support::require_same_owner(#system, &#name))
        });
        let constructor = with_metadata(constructor, has_metadata);
        quote! {
            pub fn system(#(#registration_inputs),*) -> ::mirui::ecs::System {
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
        #[allow(clippy::too_many_arguments)]
        fn #helper_name(#(#helper_parameters),*) {
            #body
        }

        #(#conditional)*
        #(#declaration)*
        #[allow(non_snake_case, non_camel_case_types)]
        #visibility mod #function_name {
            #[allow(unused_imports)]
            use super::*;

            #metadata_const
            #output
        }
    })
}

fn unsafe_constructor(constructor: TokenStream) -> TokenStream {
    quote!({
        // SAFETY: the callback is generated from the validated binding list and
        // can access World only through the matching typed fetch operations.
        unsafe { #constructor }
    })
}

fn capture_name(name: &Ident) -> Ident {
    format_ident!("__mirui_model_{name}", span = Span::mixed_site())
}

fn internal_ident(name: &str) -> Ident {
    format_ident!("__mirui_{name}", span = Span::mixed_site())
}

fn with_metadata(constructor: TokenStream, has_metadata: bool) -> TokenStream {
    if has_metadata {
        quote! {
            // SAFETY: the generated metadata contains every typed resource and
            // component access performed by this generated callback.
            unsafe { ::mirui::__macro_support::with_metadata(#constructor, __ACCESS) }
        }
    } else {
        constructor
    }
}

fn lower_fetch(
    names: &[Ident],
    types: &[TokenStream],
    system_name: &LitStr,
    world: &Ident,
) -> TokenStream {
    if names.is_empty() {
        return TokenStream::new();
    }
    quote! {
        let (#(#names,)*) = unsafe {
            ::mirui::__macro_support::fetch_system_params::<(#(#types,)*)>(#world, #system_name)
        };
    }
}

#[cfg(test)]
#[path = "../tests/unit/system_attr.rs"]
mod tests;
