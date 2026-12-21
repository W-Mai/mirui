use proc_macro2::{Group, Span, TokenStream, TokenTree};
use quote::{format_ident, quote};
use syn::{Expr, ExprMacro, FnArg, Ident, ItemFn, LitStr, Pat, ReturnType, Type};

use crate::callback_lowering::{lower_fetched_parameter, lower_helper_parameter};
use crate::child_scope::ChildScope;
use crate::function_attrs::{FunctionAttributes, classify_function_attributes};
use miril::binding::{BindingCapability, BindingSource, BindingSpec, LogicalType, ModelSource};
use miril::event::{
    EventParameter, parse_event_parameters, reject_event_arguments, validate_event_signature,
};

struct InvocationParameter {
    name: Ident,
    helper: TokenStream,
    source: InvocationSource,
}

enum InvocationSource {
    Value(Box<Type>),
    Event(Box<Type>),
    Entity,
    Model { ty: Type, capture: Ident },
    Fetch { marker: Type, access: Vec<Expr> },
    Commands,
}

struct InvocationPlan {
    parameters: Vec<InvocationParameter>,
}

impl InvocationPlan {
    fn new(parameters: Vec<EventParameter>) -> syn::Result<Self> {
        let parameters = parameters
            .into_iter()
            .map(|parameter| {
                let (name, helper, source) = match parameter {
                    EventParameter::Value { name, ty } => {
                        let helper = quote!(#name: #ty);
                        (name, helper, InvocationSource::Value(ty))
                    }
                    EventParameter::Binding(binding) => {
                        let name = &binding.name;
                        let (helper, source) = match &binding.source {
                            BindingSource::Event => {
                                let LogicalType::Explicit(ty) = &binding.logical_type else {
                                    unreachable!(
                                        "authored event parameters declare their payload type"
                                    );
                                };
                                (quote!(#name: &#ty), InvocationSource::Event(ty.clone()))
                            }
                            BindingSource::Capability(BindingCapability::Entity) => (
                                quote!(#name: ::mirui::ecs::Entity),
                                InvocationSource::Entity,
                            ),
                            BindingSource::Model(ModelSource::Registered { ty }) => (
                                lower_helper_parameter(&binding, "#[event]")?,
                                InvocationSource::Model {
                                    ty: ty.clone(),
                                    capture: format_ident!(
                                        "__mirui_model_{name}",
                                        span = Span::mixed_site()
                                    ),
                                },
                            ),
                            BindingSource::Resource(_) | BindingSource::Query(_) => {
                                let (marker, access) = lower_fetched_parameter(&binding)?;
                                (
                                    lower_helper_parameter(&binding, "#[event]")?,
                                    InvocationSource::Fetch {
                                        marker: syn::parse2(marker)?,
                                        access: access
                                            .into_iter()
                                            .map(syn::parse2)
                                            .collect::<syn::Result<_>>()?,
                                    },
                                )
                            }
                            BindingSource::Capability(BindingCapability::Commands) => (
                                lower_helper_parameter(&binding, "#[event]")?,
                                InvocationSource::Commands,
                            ),
                            _ => unreachable!("event parsing only admits event callback roles"),
                        };
                        (binding.name, helper, source)
                    }
                };
                Ok(InvocationParameter {
                    name,
                    helper,
                    source,
                })
            })
            .collect::<syn::Result<_>>()?;
        Ok(Self { parameters })
    }

    fn values(&self) -> impl Iterator<Item = &Ident> {
        self.parameters.iter().filter_map(|parameter| {
            if matches!(parameter.source, InvocationSource::Value(_)) {
                Some(&parameter.name)
            } else {
                None
            }
        })
    }

    fn models(&self) -> impl Iterator<Item = (&Ident, &Ident)> {
        self.parameters.iter().filter_map(|parameter| {
            if let InvocationSource::Model { capture, .. } = &parameter.source {
                Some((&parameter.name, capture))
            } else {
                None
            }
        })
    }

    fn fetches(&self) -> impl Iterator<Item = (&Ident, &Type, &[Expr])> {
        self.parameters.iter().filter_map(|parameter| {
            if let InvocationSource::Fetch { marker, access } = &parameter.source {
                Some((&parameter.name, marker, access.as_slice()))
            } else {
                None
            }
        })
    }

    fn payload(&self) -> Option<&Type> {
        self.parameters.iter().find_map(|parameter| {
            if let InvocationSource::Event(ty) = &parameter.source {
                Some(&**ty)
            } else {
                None
            }
        })
    }

    fn has_entity(&self) -> bool {
        self.parameters
            .iter()
            .any(|parameter| matches!(parameter.source, InvocationSource::Entity))
    }

    fn has_commands(&self) -> bool {
        self.parameters
            .iter()
            .any(|parameter| matches!(parameter.source, InvocationSource::Commands))
    }

    fn commands_name(&self) -> Option<&Ident> {
        self.parameters.iter().find_map(|parameter| {
            matches!(parameter.source, InvocationSource::Commands).then_some(&parameter.name)
        })
    }

    fn add_commands(&mut self, name: Ident) -> syn::Result<()> {
        let ty: Type = syn::parse_quote!(commands!());
        let binding = BindingSpec::parse_event_parameter(name, &ty)?
            .expect("commands is an event parameter role");
        let mut command = Self::new(vec![EventParameter::Binding(Box::new(binding))])?;
        self.parameters.append(&mut command.parameters);
        Ok(())
    }

    fn aliases<'a>(
        &'a self,
        payload: &'a Ident,
        target: &'a Ident,
        commands: &'a Ident,
    ) -> impl Iterator<Item = TokenStream> + 'a {
        self.parameters.iter().filter_map(move |parameter| {
            let name = &parameter.name;
            match &parameter.source {
                InvocationSource::Event(_) => Some(quote!(let #name = #payload;)),
                InvocationSource::Entity => Some(quote!(let #name = #target;)),
                InvocationSource::Model { capture, .. } => Some(quote!(let #name = &#capture;)),
                InvocationSource::Commands => Some(quote!(let #name = #commands;)),
                InvocationSource::Value(_) | InvocationSource::Fetch { .. } => None,
            }
        })
    }
}

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    reject_event_arguments(&attr)?;
    if let Ok(declared) = syn::parse2::<syn::ItemStruct>(item.clone()) {
        return Ok(declare_event(&declared));
    }
    let function = syn::parse2::<ItemFn>(item)?;
    validate_event_signature(&function)?;

    let plan = InvocationPlan::new(parse_event_parameters(&function.sig.inputs)?)?;
    lower_callback(function, plan)
}

/// `#[event] struct Ping { .. }` declares a user event as a dynamic module
/// does: an entity notification with no options, which handlers install
/// with `on Ping` and callbacks emit with `commands.emit`.
fn declare_event(item: &syn::ItemStruct) -> TokenStream {
    let name = &item.ident;
    let (impl_generics, ty_generics, where_clause) = item.generics.split_for_impl();
    quote! {
        #item

        impl #impl_generics ::mirui::input::event::contract::Event for #name #ty_generics #where_clause {
            type Route = ::mirui::input::event::contract::EntityNotification;
            type Source = ::mirui::input::event::contract::EntitySource;
            type Options = ();
        }
    }
}

fn lower_callback(function: ItemFn, mut plan: InvocationPlan) -> syn::Result<TokenStream> {
    let name = &function.sig.ident;
    let helper_name = format_ident!("__mirui_event_body_{name}", span = Span::mixed_site());
    let context = format_ident!("__MiruiContext", span = Span::mixed_site());
    let generic_event = format_ident!("__MiruiEvent", span = Span::mixed_site());
    let payload_name = format_ident!("__mirui_payload", span = Span::mixed_site());
    let target_name = format_ident!("__mirui_target", span = Span::mixed_site());
    let commands_name = format_ident!("__mirui_commands", span = Span::mixed_site());
    let body_commands = plan
        .commands_name()
        .cloned()
        .unwrap_or_else(|| format_ident!("__mirui_body_commands", span = Span::mixed_site()));
    let (body, uses_commands) = lower_body(
        &function.block,
        &body_commands,
        plan.models().map(|(name, _)| name.clone()).collect(),
    )?;
    if uses_commands && !plan.has_commands() {
        plan.add_commands(body_commands)?;
    }
    let helper_parameters = plan.parameters.iter().map(|parameter| &parameter.helper);
    let inputs = plan.parameters.iter().filter_map(|parameter| {
        let name = &parameter.name;
        match &parameter.source {
            InvocationSource::Value(ty) => {
                let ty = ChildScope::ty(ty);
                Some(quote!(#name: #ty))
            }
            InvocationSource::Model { ty, .. } => {
                let ty = ChildScope::ty(ty);
                Some(quote!(#name: <#ty as ::mirui::core::model::BindType>::Shared))
            }
            _ => None,
        }
    });
    let checks = plan
        .values()
        .map(|name| quote!(self::__require_copy(&#name);));
    let captures = plan.models().map(
        |(name, capture)| quote!(let #capture = ::mirui::core::model::SharedValue::share(&#name);),
    );
    let aliases = plan.aliases(&payload_name, &target_name, &commands_name);
    let fetched_names = plan.fetches().map(|(name, _, _)| name);
    let fetched_types: Vec<_> = plan
        .fetches()
        .map(|(_, marker, _)| ChildScope::ty(marker))
        .collect();
    let metadata = plan
        .fetches()
        .flat_map(|(_, _, access)| access)
        .map(ChildScope::expression);
    let generics = if plan.payload().is_some() {
        quote!(<#context>)
    } else {
        quote!(<#generic_event, #context>)
    };
    let payload = plan
        .payload()
        .map(ChildScope::ty)
        .map_or_else(|| quote!(#generic_event), |ty| quote!(#ty));
    let helper_payload = plan
        .payload()
        .map_or_else(|| quote!(#generic_event), |ty| quote!(#ty));
    let helper_generics = plan
        .payload()
        .is_none()
        .then(|| quote!(<#generic_event: ::mirui::input::event::contract::Event>));
    let helper_arguments = plan.payload().is_none().then(|| quote!(::<#payload>));
    let result = match &function.sig.output {
        ReturnType::Default => quote!(()),
        ReturnType::Type(_, ty) => {
            let ty = ChildScope::ty(ty);
            quote!(#ty)
        }
    };
    let entity_bound = plan
        .has_entity()
        .then(|| quote!(Target = ::mirui::ecs::Entity));
    let constructor = if plan.has_commands() {
        quote!(::mirui::__macro_support::deferred_event_callback)
    } else {
        quote!(::mirui::__macro_support::event_callback)
    };
    let commands_argument = plan.has_commands().then(|| quote!(, #commands_name));
    let arguments = plan.parameters.iter().map(|parameter| &parameter.name);
    let callback_name = LitStr::new(&name.to_string(), name.span());
    let callback = quote! {
        // SAFETY: the generated parameter set matches the complete access plan;
        // all declared Model bindings are checked before installation.
        unsafe {
            #constructor::<#payload, #context, (#(#fetched_types,)*), #result>(
                #callback_name,
                const { &[#(#metadata),*] },
                move |(#(#fetched_names,)*), #payload_name, #target_name, cx #commands_argument| {
                    #(#aliases)*
                    super::#helper_name #helper_arguments (cx, #(#arguments),*)
                },
            )
        }
    };
    let callback = plan.models().fold(
        callback,
        |callback, (model, _)| quote!(#callback.require_binding(&#model)),
    );
    let copy_check = plan.values().next().map(|_| {
        quote!(
            fn __require_copy<T: ::core::marker::Copy + 'static>(_: &T) {}
        )
    });
    let visibility = &function.vis;
    let output = &function.sig.output;
    let FunctionAttributes {
        helper,
        declaration,
        conditional,
    } = classify_function_attributes(function.attrs, "event callbacks")?;
    Ok(quote! {
        #(#helper)*
        #[doc(hidden)]
        #[allow(clippy::too_many_arguments)]
        fn #helper_name #helper_generics (
            #[allow(unused_variables)] cx: &mut <<#helper_payload as ::mirui::input::event::contract::Event>::Route as ::mirui::input::event::contract::EventRoute>::Scope<'_>,
            #(#helper_parameters),*
        ) #output #body

        #(#conditional)*
        #(#declaration)*
        #[allow(non_snake_case, non_camel_case_types)]
        #visibility mod #name {
            #[allow(unused_imports)]
            use super::*;

            #copy_check

            #[allow(clippy::too_many_arguments)]
            pub fn callback #generics (#(#inputs),*) -> ::mirui::__macro_support::EventCallback<#payload, #context>
            where
                #payload: ::mirui::input::event::contract::Event,
                #context: ::mirui::__macro_support::CallbackContext<#payload, #entity_bound>,
                #result: ::mirui::input::event::contract::EventResult<<#payload as ::mirui::input::event::contract::Event>::Route>,
                <#payload as ::mirui::input::event::contract::Event>::Route: ::mirui::__macro_support::CallbackInvocation<(#(#fetched_types,)*), <#context as ::mirui::__macro_support::CallbackContext<#payload>>::Target>,
            {
                #(#checks)*
                #(#captures)*
                #callback
            }
        }
    })
}
pub(crate) fn lower_inline_callback(
    expression: &syn::Expr,
    key: &Ident,
    name: &LitStr,
) -> syn::Result<TokenStream> {
    let mut literal = expression;
    loop {
        literal = match literal {
            syn::Expr::Paren(paren) if paren.attrs.is_empty() => &paren.expr,
            syn::Expr::Group(group) if group.attrs.is_empty() => &group.expr,
            _ => break,
        };
    }
    let syn::Expr::Closure(closure) = literal else {
        return Ok(quote!(#key.__bind_callback(#name, #expression)));
    };
    if closure.asyncness.is_some() || closure.constness.is_some() || closure.movability.is_some() {
        return Err(syn::Error::new_spanned(
            closure,
            "event closures are safe synchronous closures",
        ));
    }
    let mut role_closure = false;
    for input in &closure.inputs {
        if let Pat::Type(parameter) = input {
            role_closure |= BindingSpec::parse_event_parameter(
                format_ident!("__mirui_role", span = Span::mixed_site()),
                &parameter.ty,
            )?
            .is_some();
        }
    }
    let commands = format_ident!("__mirui_inline_commands", span = Span::mixed_site());
    let body: syn::Block = match &*closure.body {
        syn::Expr::Block(block) => block.block.clone(),
        body => syn::parse_quote!({ #body }),
    };
    if !role_closure {
        if closure.inputs.len() != 1 {
            return Err(syn::Error::new_spanned(
                &closure.inputs,
                "plain event closures take one borrowed payload parameter",
            ));
        }
        let (body, deferred) = lower_body(&body, &commands, Vec::new())?;
        let mut closure = closure.clone();
        closure.capture = Some(syn::token::Move {
            span: Span::mixed_site(),
        });
        *closure.body = syn::parse_quote!({ let _ = &cx; #body });
        closure.inputs.push(syn::parse_quote!(cx));
        let method = if deferred {
            closure.inputs.push(syn::parse_quote!(mut #commands));
            quote!(__bind_deferred)
        } else {
            quote!(__bind_plain)
        };
        return Ok(quote! {
            unsafe {
                #key.#method::<::mirui::__macro_support::NodeContext, _>(#name, #closure)
            }
        });
    }
    let inputs = closure
        .inputs
        .iter()
        .map(|input| {
            let Pat::Type(parameter) = input else {
                return Err(syn::Error::new_spanned(
                    input,
                    "role event closures declare every parameter with an explicit role type",
                ));
            };
            Ok(FnArg::Typed(parameter.clone()))
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let mut plan = InvocationPlan::new(parse_event_parameters(inputs.iter())?)?;
    if let Some(value) = plan.values().next() {
        return Err(syn::Error::new_spanned(
            value,
            "role event closures use role parameters; ordinary values are lexical captures",
        ));
    }
    if let Some((model, _)) = plan.models().next() {
        return Err(syn::Error::new_spanned(
            model,
            "anonymous event Models use lexical captures; declare Model parameters in a named event factory",
        ));
    }
    let body_commands = plan
        .commands_name()
        .cloned()
        .unwrap_or_else(|| commands.clone());
    let (body, uses_commands) = lower_body(&body, &body_commands, Vec::new())?;
    if uses_commands && !plan.has_commands() {
        plan.add_commands(body_commands)?;
    }
    let payload = format_ident!("__mirui_payload", span = Span::mixed_site());
    let target = format_ident!("__mirui_target", span = Span::mixed_site());
    let payload_type = plan.payload().map(|ty| quote!(: &#ty));
    let fetched_names = plan.fetches().map(|(name, _, _)| name);
    let fetched_types = plan.fetches().map(|(_, marker, _)| marker);
    let metadata = plan.fetches().flat_map(|(_, _, access)| access);
    let aliases = plan.parameters.iter().filter_map(|parameter| {
        let name = &parameter.name;
        match &parameter.source {
            InvocationSource::Event(_) => Some(quote!(let #name = #payload;)),
            InvocationSource::Entity => Some(quote!(let #name = #target;)),
            InvocationSource::Model { .. } => unreachable!("anonymous Model roles were rejected"),
            InvocationSource::Commands => {
                Some(quote!(#[allow(unused_mut)] let mut #name = #commands;))
            }
            InvocationSource::Fetch { .. } => {
                let helper = syn::parse2::<FnArg>(parameter.helper.clone())
                    .expect("lowered helper parameter is a function argument");
                let FnArg::Typed(helper) = helper else {
                    unreachable!("typed helper parameter")
                };
                let Pat::Ident(pattern) = *helper.pat else {
                    unreachable!("plain helper parameter")
                };
                pattern
                    .mutability
                    .map(|_| quote!(#[allow(unused_mut)] let mut #name = #name;))
            }
            InvocationSource::Value(_) => unreachable!("role closure values were rejected"),
        }
    });
    let output = &closure.output;
    let commands_argument = plan.has_commands().then(|| quote!(, #commands));
    let method = if plan.has_commands() {
        quote!(__bind_params_deferred)
    } else {
        quote!(__bind_params)
    };
    let callback = quote! {
        unsafe {
            #key.#method::<::mirui::__macro_support::NodeContext, (#(#fetched_types,)*), _>(
                #name,
                const { &[#(#metadata),*] },
                move |(#(#fetched_names,)*), #payload #payload_type, #target, cx #commands_argument| #output {
                    let _ = &cx;
                    #(#aliases)*
                    #body
                },
            )
        }
    };
    Ok(callback)
}

fn lower_body(
    body: &syn::Block,
    commands: &Ident,
    captures: Vec<Ident>,
) -> syn::Result<(syn::Block, bool)> {
    let mut deferred = false;
    let tokens = lower_tokens(quote! { #body }, commands, &mut deferred)?;
    let mut body = syn::parse2(tokens)?;
    crate::compose_attr::prepare_event_composition(&mut body, captures)?;
    Ok((body, deferred))
}

fn lower_tokens(
    input: TokenStream,
    commands: &Ident,
    deferred: &mut bool,
) -> syn::Result<TokenStream> {
    let tokens: Vec<_> = input.into_iter().collect();
    let mut output = TokenStream::new();
    let mut cursor = 0;
    while cursor < tokens.len() {
        if let Some((end, expression)) = event_expression(&tokens, cursor)
            && let Some(binding) = BindingSpec::parse_event_expression(expression)?
        {
            match binding.source {
                BindingSource::Capability(BindingCapability::Commands) => {
                    *deferred = true;
                    output.extend(quote! { (&mut #commands) });
                }
                _ => unreachable!("event expression role"),
            }
            cursor = end;
            continue;
        }
        match &tokens[cursor] {
            TokenTree::Group(group) => {
                let mut lowered = Group::new(
                    group.delimiter(),
                    lower_tokens(group.stream(), commands, deferred)?,
                );
                lowered.set_span(group.span());
                output.extend([TokenTree::Group(lowered)]);
            }
            token => output.extend([token.clone()]),
        }
        cursor += 1;
    }
    Ok(output)
}

fn event_expression(tokens: &[TokenTree], start: usize) -> Option<(usize, ExprMacro)> {
    if start > 0 {
        match &tokens[start - 1] {
            TokenTree::Ident(_) => return None,
            TokenTree::Punct(punct) if punct.as_char() == ':' => return None,
            _ => {}
        }
    }
    let mut cursor = start;
    if matches!(&tokens[cursor], TokenTree::Punct(punct) if punct.as_char() == ':') {
        if !matches!(tokens.get(cursor + 1), Some(TokenTree::Punct(punct)) if punct.as_char() == ':')
        {
            return None;
        }
        cursor += 2;
    }
    if !matches!(tokens.get(cursor), Some(TokenTree::Ident(_))) {
        return None;
    }
    cursor += 1;
    while cursor + 2 < tokens.len()
        && matches!(&tokens[cursor], TokenTree::Punct(punct) if punct.as_char() == ':')
        && matches!(&tokens[cursor + 1], TokenTree::Punct(punct) if punct.as_char() == ':')
        && matches!(&tokens[cursor + 2], TokenTree::Ident(_))
    {
        cursor += 3;
    }
    if cursor + 1 >= tokens.len()
        || !matches!(&tokens[cursor], TokenTree::Punct(punct) if punct.as_char() == '!')
        || !matches!(&tokens[cursor + 1], TokenTree::Group(_))
    {
        return None;
    }
    let end = cursor + 2;
    let expression = syn::parse2(tokens[start..end].iter().cloned().collect()).ok()?;
    Some((end, expression))
}
#[cfg(test)]
#[path = "../tests/unit/event_attr.rs"]
mod tests;
