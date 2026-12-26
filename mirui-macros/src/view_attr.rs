use std::collections::HashSet;

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Expr, FnArg, Ident, ItemFn, LitStr, Pat, ReturnType, Token, Type, bracketed};

use crate::callback_lowering;
use crate::child_scope::ChildScope;
use crate::function_attrs::{FunctionAttributes, classify_function_attributes};
use miril::binding::{
    BindingAccess, BindingCapability, BindingCardinality, BindingInvalidation, BindingSource,
    BindingSpec, BindingSyntax, ComponentSource, LogicalType, ModelSource, RoleKind, VIEW_ROLES,
    parse_query_role, parse_resource_role,
};

#[derive(Clone, Copy)]
enum PaintPhaseKind {
    BeforeChildren,
    AfterChildren,
}

struct ViewArgs {
    component: Type,
    name: Option<LitStr>,
    priority: Expr,
    phase: PaintPhaseKind,
    invalidation: BindingInvalidation,
    attach: Option<Expr>,
    input: Option<Expr>,
    systems: Vec<Expr>,
}

impl Parse for ViewArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut component = None;
        let mut name = None;
        let mut priority = None;
        let mut phase = None;
        let mut invalidation = None;
        let mut attach = None;
        let mut input_hooks = None;
        let mut systems = None;

        while !input.is_empty() {
            let key = input.parse::<Ident>()?;
            match key.to_string().as_str() {
                "component" => {
                    input.parse::<Token![=]>()?;
                    if component.replace(input.parse()?).is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `component`"));
                    }
                }
                "name" => {
                    input.parse::<Token![=]>()?;
                    if name.replace(input.parse()?).is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `name`"));
                    }
                }
                "priority" => {
                    input.parse::<Token![=]>()?;
                    if priority.replace(input.parse()?).is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `priority`"));
                    }
                }
                "phase" => {
                    input.parse::<Token![=]>()?;
                    let value = input.parse::<Ident>().map_err(|_| {
                        syn::Error::new(
                            input.span(),
                            "`phase` expects `BeforeChildren` or `AfterChildren`",
                        )
                    })?;
                    if input.peek(Token![::]) {
                        return Err(syn::Error::new(
                            input.span(),
                            "`phase` expects the bare name `BeforeChildren` or `AfterChildren`",
                        ));
                    }
                    let parsed = match value.to_string().as_str() {
                        "BeforeChildren" => PaintPhaseKind::BeforeChildren,
                        "AfterChildren" => PaintPhaseKind::AfterChildren,
                        _ => {
                            return Err(syn::Error::new(
                                value.span(),
                                "unknown View paint phase; expected `BeforeChildren` or `AfterChildren`",
                            ));
                        }
                    };
                    if phase.replace(parsed).is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `phase`"));
                    }
                }
                "invalidation" => {
                    input.parse::<Token![=]>()?;
                    let policy = input.parse::<Ident>().map_err(|_| {
                        syn::Error::new(input.span(), "`invalidation` expects `Visual` or `Layout`")
                    })?;
                    if input.peek(Token![::]) {
                        return Err(syn::Error::new(
                            input.span(),
                            "`invalidation` expects the bare name `Visual` or `Layout`",
                        ));
                    }
                    let policy = match policy.to_string().as_str() {
                        "Visual" => BindingInvalidation::Visual,
                        "Layout" => BindingInvalidation::Layout,
                        _ => {
                            return Err(syn::Error::new(
                                policy.span(),
                                "unknown View invalidation; expected `Visual` or `Layout`",
                            ));
                        }
                    };
                    if invalidation.replace(policy).is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `invalidation`"));
                    }
                }
                "attach" => {
                    input.parse::<Token![=]>()?;
                    if attach.replace(input.parse()?).is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `attach`"));
                    }
                }
                "input" => {
                    input.parse::<Token![=]>()?;
                    if input_hooks.replace(input.parse()?).is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `input`"));
                    }
                }
                "systems" => {
                    input.parse::<Token![=]>()?;
                    if systems.is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `systems`"));
                    }
                    let content;
                    bracketed!(content in input);
                    systems = Some(
                        content
                            .parse_terminated(Expr::parse, Token![,])?
                            .into_iter()
                            .collect(),
                    );
                }
                _ => {
                    return Err(syn::Error::new(
                        key.span(),
                        "unknown `#[view]` argument; expected `component`, `name`, `priority`, `phase`, `invalidation`, `attach`, `input`, or `systems`",
                    ));
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }

        Ok(Self {
            component: component.ok_or_else(|| {
                syn::Error::new(input.span(), "`#[view]` requires `component = T`")
            })?,
            name,
            priority: priority.unwrap_or_else(|| syn::parse_quote!(60u8)),
            phase: phase.unwrap_or(PaintPhaseKind::BeforeChildren),
            invalidation: invalidation.unwrap_or(BindingInvalidation::Visual),
            attach,
            input: input_hooks,
            systems: systems.unwrap_or_default(),
        })
    }
}

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let args = syn::parse2::<ViewArgs>(attr)?;
    let function = syn::parse2::<ItemFn>(item)?;
    validate_function(&function)?;
    let bindings = parse_parameters(&function.sig.inputs, &args.component, args.invalidation)?;
    lower(function, args, bindings)
}

fn validate_function(function: &ItemFn) -> syn::Result<()> {
    let signature = &function.sig;
    if let Some(token) = signature.constness {
        return Err(syn::Error::new(token.span(), "views cannot be `const`"));
    }
    if let Some(token) = signature.asyncness {
        return Err(syn::Error::new(token.span(), "views cannot be async"));
    }
    if let Some(token) = signature.unsafety {
        return Err(syn::Error::new(token.span(), "views cannot be unsafe"));
    }
    if let Some(abi) = &signature.abi {
        return Err(syn::Error::new_spanned(abi, "views cannot declare an ABI"));
    }
    if let Some(variadic) = &signature.variadic {
        return Err(syn::Error::new_spanned(
            variadic,
            "views cannot be variadic",
        ));
    }
    if !matches!(signature.output, ReturnType::Default) {
        return Err(syn::Error::new_spanned(
            &signature.output,
            "views return `()` implicitly",
        ));
    }
    Ok(())
}

fn parse_parameters(
    inputs: &Punctuated<FnArg, Token![,]>,
    component_type: &Type,
    invalidation: BindingInvalidation,
) -> syn::Result<Vec<BindingSpec>> {
    let mut bindings = Vec::with_capacity(inputs.len());
    let mut names = HashSet::with_capacity(inputs.len());
    let mut watches = HashSet::new();
    let mut component_binding = None;
    let mut capabilities = Vec::new();

    for input in inputs {
        let binding = parse_parameter(input, component_type, invalidation)?;
        if !names.insert(binding.name.to_string()) {
            return Err(syn::Error::new(
                binding.name.span(),
                format!("view binding `{}` is declared more than once", binding.name),
            ));
        }
        match &binding.source {
            BindingSource::Component(_) => {
                if component_binding.replace(binding.name.clone()).is_some() {
                    return Err(syn::Error::new(
                        binding.syntax.span(),
                        "`#[view]` accepts at most one `component!()` parameter",
                    ));
                }
            }
            BindingSource::Capability(capability) => {
                if capabilities.contains(capability) {
                    return Err(syn::Error::new(
                        binding.syntax.span(),
                        format!(
                            "`#[view]` accepts at most one `{}!()` parameter",
                            capability_name(*capability),
                        ),
                    ));
                }
                capabilities.push(*capability);
            }
            _ => {}
        }
        if let BindingSource::Model(ModelSource::ViewComponentField { field }) = &binding.source {
            let field = field.to_token_stream().to_string();
            for selector in &binding.watch_selectors {
                let key = (field.clone(), selector.to_string());
                if !watches.insert(key) {
                    return Err(syn::Error::new(
                        selector.span(),
                        format!("View watch `{field}.{selector}` is declared more than once"),
                    ));
                }
            }
        }
        bindings.push(binding);
    }

    Ok(bindings)
}

fn parse_parameter(
    input: &FnArg,
    component_type: &Type,
    invalidation: BindingInvalidation,
) -> syn::Result<BindingSpec> {
    let FnArg::Typed(parameter) = input else {
        return Err(syn::Error::new_spanned(
            input,
            "views cannot have a receiver; use a named binding parameter",
        ));
    };
    if let Some(attribute) = parameter.attrs.first() {
        return Err(syn::Error::new_spanned(
            attribute,
            "View binding parameters do not accept attributes",
        ));
    }
    let Pat::Ident(pattern) = &*parameter.pat else {
        return Err(syn::Error::new_spanned(
            &parameter.pat,
            "View binding parameters must use a plain identifier",
        ));
    };
    if pattern.by_ref.is_some() || pattern.mutability.is_some() || pattern.subpat.is_some() {
        return Err(syn::Error::new_spanned(
            &parameter.pat,
            "View binding parameters must use a plain identifier",
        ));
    }
    let (role, type_role) =
        VIEW_ROLES.parse_required(&parameter.ty, "#[view]", "View parameters")?;
    let name = pattern.ident.clone();

    match role {
        RoleKind::Component => {
            parse_component(name, type_role, component_type.clone(), invalidation)
        }
        RoleKind::Model => {
            let Some(mut binding) = BindingSpec::parse_model_type_role(name, &parameter.ty)? else {
                unreachable!("the role path was checked above")
            };
            if !matches!(
                binding.source,
                BindingSource::Model(ModelSource::ViewComponentField { .. })
            ) {
                return Err(syn::Error::new(
                    binding.syntax.span(),
                    "View Model bindings project from the View component; use `model!(component.field)`",
                ));
            }
            binding.invalidation = Some(invalidation);
            Ok(binding)
        }
        RoleKind::Res => parse_resource(name, type_role),
        RoleKind::Query => parse_query(name, type_role),
        RoleKind::Entity => parse_capability(name, type_role, BindingCapability::Entity),
        RoleKind::Paint => parse_capability(name, type_role, BindingCapability::Paint),
        _ => unreachable!("RoleSet admitted an unsupported View role"),
    }
}

fn parse_component(
    name: Ident,
    type_role: syn::TypeMacro,
    ty: Type,
    invalidation: BindingInvalidation,
) -> syn::Result<BindingSpec> {
    type_role.mac.parse_body::<EmptyRole>().map_err(|error| {
        syn::Error::new(
            error.span(),
            "View `component!()` does not accept a type; declare `component = T` in `#[view(...)]`",
        )
    })?;
    Ok(BindingSpec {
        name,
        syntax: BindingSyntax::TypeRole(type_role),
        logical_type: LogicalType::Explicit(Box::new(ty.clone())),
        source: BindingSource::Component(ComponentSource { ty }),
        access: BindingAccess::Read,
        cardinality: BindingCardinality::Required,
        watch_selectors: Vec::new(),
        invalidation: Some(invalidation),
    })
}

fn parse_resource(name: Ident, type_role: syn::TypeMacro) -> syn::Result<BindingSpec> {
    let binding = parse_resource_role(name, type_role)?;
    if binding.access != BindingAccess::Read {
        return Err(syn::Error::new(
            binding.syntax.span(),
            "views cannot mutably borrow a resource",
        ));
    }
    Ok(binding)
}

fn parse_query(name: Ident, type_role: syn::TypeMacro) -> syn::Result<BindingSpec> {
    let binding = parse_query_role(name, type_role)?;
    if binding.access != BindingAccess::Read {
        return Err(syn::Error::new(
            binding.syntax.span(),
            "views cannot mutably borrow query components",
        ));
    }
    Ok(binding)
}

fn parse_capability(
    name: Ident,
    type_role: syn::TypeMacro,
    capability: BindingCapability,
) -> syn::Result<BindingSpec> {
    type_role.mac.parse_body::<EmptyRole>()?;
    Ok(BindingSpec {
        name,
        syntax: BindingSyntax::TypeRole(type_role),
        logical_type: LogicalType::SourceDefined,
        source: BindingSource::Capability(capability),
        access: if capability == BindingCapability::Paint {
            BindingAccess::Write
        } else {
            BindingAccess::Read
        },
        cardinality: BindingCardinality::Required,
        watch_selectors: Vec::new(),
        invalidation: None,
    })
}

struct EmptyRole;

impl Parse for EmptyRole {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        if input.is_empty() {
            Ok(Self)
        } else {
            Err(input.error("capability roles do not accept arguments"))
        }
    }
}

fn capability_name(capability: BindingCapability) -> &'static str {
    match capability {
        BindingCapability::Entity => "entity",
        BindingCapability::Paint => "paint",
        BindingCapability::Commands => "commands",
        BindingCapability::Motion => "motion",
    }
}

fn lower(function: ItemFn, args: ViewArgs, bindings: Vec<BindingSpec>) -> syn::Result<TokenStream> {
    let function_name = function.sig.ident;
    let visibility = function.vis;
    let attributes = classify_function_attributes(function.attrs, "views")?;
    let body = function.block;
    let has_paint = !body.stmts.is_empty();
    let helper_name = format_ident!(
        "__mirui_view_body_{function_name}",
        span = Span::mixed_site()
    );
    let component_type = args.component;
    let view_name = args.name.map_or_else(
        || quote!(stringify!(#function_name)),
        |literal| quote!(#literal),
    );
    let priority = ChildScope::expression(&args.priority);
    let paint_phase = match args.phase {
        PaintPhaseKind::BeforeChildren => quote!(::mirui::ui::view::PaintPhase::BeforeChildren),
        PaintPhaseKind::AfterChildren => quote!(::mirui::ui::view::PaintPhase::AfterChildren),
    };
    let invalidation = match args.invalidation {
        BindingInvalidation::Visual => quote!(::mirui::ui::view::ViewInvalidation::Visual),
        BindingInvalidation::Layout => quote!(::mirui::ui::view::ViewInvalidation::Layout),
    };
    let component_local = format_ident!("__mirui_component", span = Span::mixed_site());
    let has_model_projection = bindings.iter().any(|binding| {
        matches!(
            &binding.source,
            BindingSource::Model(ModelSource::ViewComponentField { .. })
        )
    });
    let mut helper_parameters = bindings
        .iter()
        .filter_map(lower_helper_parameter)
        .collect::<syn::Result<Vec<_>>>()?;
    let mut helper_arguments = bindings
        .iter()
        .filter_map(|binding| lower_helper_argument(binding, &component_local))
        .collect::<syn::Result<Vec<_>>>()?;
    if has_model_projection {
        helper_parameters.insert(0, quote!(#component_local: &#component_type));
        helper_arguments.insert(0, quote!(#component_local));
    }
    let helper_body = lower_model_reads(&bindings, &component_local, quote!(#body))?;
    let factory_component = ChildScope::ty(&component_type);
    let needs_component = bindings.iter().any(|binding| {
        matches!(
            &binding.source,
            BindingSource::Component(_)
                | BindingSource::Model(ModelSource::ViewComponentField { .. })
        )
    });
    let render_component_fetch = needs_component.then(|| {
        quote! {
            let #component_local = __mirui_world
                .get::<#factory_component>(__mirui_entity)
                .expect(concat!("View `", stringify!(#function_name), "` requires component `", stringify!(#component_type), "`"));
        }
    });
    let render_fetches = bindings
        .iter()
        .filter_map(|binding| lower_render_fetch(binding, &function_name))
        .collect::<syn::Result<Vec<_>>>()?;

    let generics = function.sig.generics;
    let (impl_generics, _, where_clause) = generics.split_for_impl();
    let factory_generics = ChildScope::generics(&generics);
    let (factory_impl_generics, _, factory_where_clause) = factory_generics.split_for_impl();
    let type_arguments = generics
        .params
        .iter()
        .filter_map(|parameter| match parameter {
            syn::GenericParam::Type(parameter) => Some(&parameter.ident),
            syn::GenericParam::Const(parameter) => Some(&parameter.ident),
            syn::GenericParam::Lifetime(_) => None,
        })
        .collect::<Vec<_>>();
    let call_generics = if type_arguments.is_empty() {
        TokenStream::new()
    } else {
        quote!(::<#(#type_arguments),*>)
    };
    let render_fn = quote!(render #call_generics);
    let helper_fn = quote!(super::#helper_name #call_generics);
    let query_dependencies = bindings
        .iter()
        .filter_map(|binding| match &binding.source {
            BindingSource::Query(query) => Some(query),
            _ => None,
        })
        .flat_map(callback_lowering::query_dependency_types)
        .map(ChildScope::ty)
        .collect::<Vec<_>>();
    let watch_count = bindings
        .iter()
        .map(|binding| binding.watch_selectors.len())
        .sum::<usize>();
    let observation = lower_observation(&bindings, &factory_component, &factory_generics)?;
    let observe_fn = quote!(observe #call_generics);
    let observation_slot = if watch_count == 0 {
        quote!(::core::option::Option::None)
    } else {
        quote!(::core::option::Option::Some((#observe_fn, #watch_count)))
    };
    let (attach_definition, attach) = args.attach.map_or_else(
        || (TokenStream::new(), quote!(::core::option::Option::None)),
        |callback| {
            let callback = ChildScope::expression(&callback);
            (
                quote! {
                    fn prepare_attachment #factory_impl_generics (
                        world: &mut ::mirui::ecs::World,
                    ) -> ::core::result::Result<::mirui::__macro_support::PreparedAttach, ::mirui::__macro_support::RuntimeInstallError>
                    #factory_where_clause {
                        ::mirui::__macro_support::prepare_attach(world, #callback)
                    }
                },
                quote!(::core::option::Option::Some(::mirui::__macro_support::AttachDefinition::Callback(prepare_attachment #call_generics))),
            )
        },
    );
    let system_array = (!args.systems.is_empty()).then(|| {
        let systems = args.systems.iter().map(ChildScope::expression);
        quote!(const SYSTEMS: &[::mirui::ecs::System] = &[#(#systems),*];)
    });
    let (input_definition, input_slot) = args.input.map_or_else(
        || (TokenStream::new(), quote!(::core::option::Option::None)),
        |input| {
            let input = ChildScope::expression(&input);
            (
                quote! {
                    fn prepare_input #factory_impl_generics (
                        world: &mut ::mirui::ecs::World,
                    ) -> ::core::result::Result<::mirui::__macro_support::PreparedInputs, ::mirui::__macro_support::RuntimeInstallError>
                    #factory_where_clause {
                        ::mirui::__macro_support::prepare_inputs(world, #input)
                    }
                },
                quote!(::core::option::Option::Some(prepare_input #call_generics)),
            )
        },
    );
    let systems = if args.systems.is_empty() {
        quote!(&[])
    } else {
        quote!(SYSTEMS)
    };
    let FunctionAttributes {
        helper,
        declaration,
        conditional,
    } = attributes;
    let helper_definition = has_paint.then(|| {
        quote! {
            #(#helper)*
            #[doc(hidden)]
            fn #helper_name #impl_generics (
                #(#helper_parameters),*
            ) #where_clause {
                #helper_body
            }
        }
    });
    let render_definition = has_paint.then(|| {
        quote! {
            #[allow(unused_variables)]
            fn render #factory_impl_generics (
                __mirui_world: &::mirui::ecs::World,
                __mirui_entity: ::mirui::ecs::Entity,
                __mirui_paint: &mut ::mirui::ui::view::PaintCtx<'_>,
            ) #factory_where_clause {
                let __mirui_query_reads = ::mirui::__macro_support::QueryReadScope::new(__mirui_entity);
                #render_component_fetch
                #(#render_fetches)*
                #helper_fn(#(#helper_arguments),*);
                ::mirui::__macro_support::report_query_reads(__mirui_paint, &__mirui_query_reads);
            }
        }
    });
    let paint = if has_paint {
        quote!(::core::option::Option::Some((#priority, #render_fn)))
    } else {
        quote!(::core::option::Option::None)
    };
    let type_checks = if !has_paint && !bindings.is_empty() {
        let resources = bindings.iter().filter_map(|binding| match &binding.source {
            BindingSource::Resource(resource) => {
                let ty = ChildScope::ty(&resource.ty);
                Some(quote!(let _ = ::core::any::TypeId::of::<#ty>;))
            }
            _ => None,
        });
        let type_witness: Expr = syn::parse2(quote!(|#(#helper_parameters),*| #helper_body))?;
        let type_witness = ChildScope::expression(&type_witness);
        quote! {
            #(#resources)*
            #[allow(unused_variables)]
            let _ = #type_witness;
        }
    } else {
        TokenStream::new()
    };

    Ok(quote! {
        #helper_definition

        #(#conditional)*
        #(#declaration)*
        #[allow(non_snake_case, non_camel_case_types)]
        #visibility mod #function_name {
            #[allow(unused_imports)]
            use super::*;

            #system_array
            #attach_definition
            #input_definition
            #render_definition

            #observation

            /// Request this View for the App when the component is spawned.
            pub fn bind #factory_impl_generics (value: #factory_component) ->
                ::mirui::ui::view::BoundView<
                    #factory_component,
                    impl ::core::ops::FnOnce() -> ::mirui::ui::view::Declaration<#factory_component>,
                > #factory_where_clause
            {
                ::mirui::ui::view::BoundView::new(value, declaration #call_generics)
            }

            #[doc(hidden)]
            pub fn declaration #factory_impl_generics () -> ::mirui::ui::view::Declaration<#factory_component> #factory_where_clause {
                struct Identity;
                ::mirui::ui::view::Declaration::of::<Identity>(view #call_generics)
            }
            pub fn view #factory_impl_generics () -> ::mirui::ui::view::View #factory_where_clause {
                #type_checks
                ::mirui::__macro_support::assemble_view::<#factory_component>(
                    ::mirui::__macro_support::ViewDescriptor {
                        name: #view_name,
                        paint: #paint,
                        paint_phase: #paint_phase,
                        attach: #attach,
                        input: #input_slot,
                        observation: #observation_slot,
                        query_dependencies: const {
                            &[#(::core::any::TypeId::of::<#query_dependencies> as fn() -> ::core::any::TypeId),*]
                        },
                        systems: #systems,
                        invalidation: #invalidation,
                    },
                ).declared(declaration #call_generics ())
            }
        }
    })
}

fn lower_helper_parameter(binding: &BindingSpec) -> Option<syn::Result<TokenStream>> {
    let name = &binding.name;
    match &binding.source {
        BindingSource::Model(_) => None,
        BindingSource::Component(component) => {
            let ty = &component.ty;
            Some(Ok(quote!(#name: &#ty)))
        }
        BindingSource::Resource(_) | BindingSource::Query(_) => Some(
            callback_lowering::lower_helper_parameter(binding, "#[view]"),
        ),
        BindingSource::Capability(capability) => Some(match capability {
            BindingCapability::Entity => Ok(quote!(#name: ::mirui::ecs::Entity)),
            BindingCapability::Paint => Ok(quote!(#name: &mut ::mirui::ui::view::PaintCtx<'_>)),
            _ => Err(syn::Error::new(
                binding.syntax.span(),
                "unsupported View capability binding",
            )),
        }),
        _ => Some(Err(syn::Error::new(
            binding.syntax.span(),
            "binding role is not available in `#[view]`",
        ))),
    }
}

fn lower_helper_argument(
    binding: &BindingSpec,
    component_local: &Ident,
) -> Option<syn::Result<TokenStream>> {
    match &binding.source {
        BindingSource::Model(_) => None,
        BindingSource::Component(_) => Some(Ok(quote!(#component_local))),
        BindingSource::Resource(_) | BindingSource::Query(_) => {
            let local = fetched_name(&binding.name);
            Some(Ok(quote!(#local)))
        }
        BindingSource::Capability(capability) => Some(Ok(match capability {
            BindingCapability::Entity => quote!(__mirui_entity),
            BindingCapability::Paint => quote!(__mirui_paint),
            _ => {
                return Some(Err(syn::Error::new(
                    binding.syntax.span(),
                    "unsupported View capability binding",
                )));
            }
        })),
        _ => Some(Err(syn::Error::new(
            binding.syntax.span(),
            "binding role is not available in `#[view]`",
        ))),
    }
}

fn lower_render_fetch(
    binding: &BindingSpec,
    function_name: &Ident,
) -> Option<syn::Result<TokenStream>> {
    match &binding.source {
        BindingSource::Component(_) => None,
        BindingSource::Resource(resource) => {
            let ty = ChildScope::ty(&resource.ty);
            let local = fetched_name(&binding.name);
            let fetch =
                quote!(::mirui::__macro_support::OptionalRes::<#ty>::read_for_view(__mirui_world));
            Some(Ok(match binding.cardinality {
                BindingCardinality::Required => quote! {
                    let #local = #fetch.expect(concat!("View `", stringify!(#function_name), "` requires resource `", stringify!(#ty), "`"));
                },
                BindingCardinality::Optional => quote!(let #local = #fetch;),
                BindingCardinality::Many => unreachable!("resources have singular cardinality"),
            }))
        }
        BindingSource::Query(_) => Some((|| {
            let marker = callback_lowering::lower_fetched_parameter(binding)?.0;
            let marker = ChildScope::ty(&syn::parse2::<Type>(marker)?);
            let local = fetched_name(&binding.name);
            Ok(quote!(let #local = <#marker>::read_for_view(__mirui_world, &__mirui_query_reads);))
        })()),
        BindingSource::Model(_) | BindingSource::Capability(_) => None,
        _ => Some(Err(syn::Error::new(
            binding.syntax.span(),
            "binding role is not available in `#[view]`",
        ))),
    }
}

fn lower_model_reads(
    bindings: &[BindingSpec],
    component_local: &Ident,
    mut body: TokenStream,
) -> syn::Result<TokenStream> {
    for binding in bindings.iter().rev() {
        let BindingSource::Model(ModelSource::ViewComponentField { field }) = &binding.source
        else {
            continue;
        };
        let name = &binding.name;
        body = match binding.cardinality {
            BindingCardinality::Required => quote! {
                ::mirui::core::model::ModelHandle::read(&#component_local.#field, |#name| {
                    #body
                })
            },
            BindingCardinality::Optional => quote! {
                ::mirui::core::model::OptionalModelHandle::read_optional(
                    &#component_local.#field,
                    |#name| { #body },
                )
            },
            BindingCardinality::Many => {
                return Err(syn::Error::new(
                    binding.syntax.span(),
                    "View Model projections cannot have `many` cardinality",
                ));
            }
        };
    }
    Ok(body)
}

fn lower_observation(
    bindings: &[BindingSpec],
    component: &Type,
    generics: &syn::Generics,
) -> syn::Result<TokenStream> {
    let subscriptions = bindings
        .iter()
        .flat_map(|binding| {
            let source = match &binding.source {
                BindingSource::Model(ModelSource::ViewComponentField { field }) => Some(field),
                _ => None,
            };
            binding.watch_selectors.iter().map(move |selector| {
                let field = source.expect("watch selectors belong to Model projections");
                let subscribe = format_ident!("__mirui_subscribe_{selector}");
                match binding.cardinality {
                    BindingCardinality::Required => quote! {
                        __mirui_bindings.watch(|__mirui_invalidation| {
                            __mirui_component.#field.#subscribe(
                                __mirui_world,
                                __mirui_entity,
                                __mirui_invalidation,
                            )
                        });
                    },
                    BindingCardinality::Optional => quote! {
                        __mirui_bindings.watch(|__mirui_invalidation| {
                            match __mirui_component.#field.as_ref() {
                                ::core::option::Option::Some(__mirui_handle) => {
                                    __mirui_handle.#subscribe(
                                        __mirui_world,
                                        __mirui_entity,
                                        __mirui_invalidation,
                                    )
                                }
                                ::core::option::Option::None => {
                                    ::mirui::core::model::ModelSubscription::inert()
                                }
                            }
                        });
                    },
                    BindingCardinality::Many => {
                        unreachable!("View Model projections cannot have many cardinality")
                    }
                }
            })
        })
        .collect::<Vec<_>>();
    if subscriptions.is_empty() {
        return Ok(TokenStream::new());
    }
    let (impl_generics, _, where_clause) = generics.split_for_impl();
    Ok(quote! {
        fn observe #impl_generics (
            __mirui_world: &::mirui::ecs::World,
            __mirui_entity: ::mirui::ecs::Entity,
            __mirui_bindings: &mut ::mirui::__macro_support::ViewObservationBindings,
        ) #where_clause {
            let __mirui_component = __mirui_world
                .get::<#component>(__mirui_entity)
                .expect("View observation requires its component filter");
            #(#subscriptions)*
        }
    })
}

fn fetched_name(name: &Ident) -> Ident {
    format_ident!("__mirui_resource_{name}", span = Span::mixed_site())
}

#[cfg(test)]
#[path = "../tests/unit/view_attr.rs"]
mod tests;
