use miril::binding::{
    BindingAccess, BindingCardinality, BindingSource, BindingSpec, ComposeResourceExpression,
};
use miril::compose_decl::{
    ComposeInput, parse_compose_export, parse_compose_input, validate_compose_signature,
};
use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::visit_mut::VisitMut;

pub fn expand(attr: TokenStream, item: TokenStream) -> TokenStream {
    let is_export = match parse_compose_export(&attr) {
        Ok(is_export) => is_export,
        Err(error) => return error.to_compile_error(),
    };

    let parsed: syn::Item = match syn::parse2(item) {
        Ok(item) => item,
        Err(error) => return error.to_compile_error(),
    };
    let mut function = match parsed {
        syn::Item::Fn(function) => function,
        other => {
            return syn::Error::new(
                other.span(),
                "`#[compose]` applies to functions only; use `ui!(compose Name { ... })` for Niche Views",
            )
            .to_compile_error();
        }
    };

    if let Err(error) = validate_compose_signature(&function) {
        return error.to_compile_error();
    }
    let original_block = function.block.clone();
    let describable = is_export
        && function.sig.generics.params.is_empty()
        && function.sig.inputs.iter().all(|input| {
            matches!(input, syn::FnArg::Typed(p) if crate::native_attr::compose_passable(&p.ty))
        });
    let raw_param_tys: Vec<Option<syn::Type>> = function
        .sig
        .inputs
        .iter()
        .map(|input| match input {
            syn::FnArg::Typed(p) => Some((*p.ty).clone()),
            _ => None,
        })
        .collect();
    let mut native_params = Vec::new();
    for (index, parameter) in function.sig.inputs.iter_mut().enumerate() {
        if let syn::FnArg::Typed(parameter) = parameter {
            let mut lowering = ArgumentImplTraits {
                index,
                parameters: Vec::new(),
                attributes: crate::function_attrs::cfg_attrs(&parameter.attrs),
            };
            lowering.visit_type_mut(&mut parameter.ty);
            function.sig.generics.params.extend(lowering.parameters);
        }
    }
    let mut captures = Vec::new();
    let mut models = Vec::new();
    let mut props = Vec::new();
    for (index, input) in function.sig.inputs.iter_mut().enumerate() {
        let role = match parse_compose_input(input) {
            Ok(role) => role,
            Err(error) => return error.to_compile_error(),
        };
        let syn::FnArg::Typed(parameter) = input else {
            unreachable!("receivers are rejected");
        };
        let param_name = match &*parameter.pat {
            syn::Pat::Ident(p) => p.ident.to_string(),
            _ => format!("arg{index}"),
        };
        match &role {
            ComposeInput::Plain => native_params.push((
                param_name,
                crate::native_attr::ComposeArg::Value(
                    raw_param_tys
                        .get(index)
                        .and_then(|t| t.clone())
                        .unwrap_or_else(|| (*parameter.ty).clone()),
                ),
            )),
            ComposeInput::Prop { ty, .. } => native_params.push((
                param_name,
                crate::native_attr::ComposeArg::Prop((**ty).clone()),
            )),
            ComposeInput::Model { ty, optional, .. } => native_params.push((
                param_name,
                crate::native_attr::ComposeArg::Model {
                    handle: syn::parse_quote!(<#ty as ::mirui::core::model::BindType>::Shared),
                    optional: *optional,
                },
            )),
        }
        match role {
            ComposeInput::Plain => {}
            ComposeInput::Prop { name, ty } => {
                *parameter.ty = syn::parse_quote!(::mirui::ui::Prop<#ty>);
                props.push(index);
                captures.push(name);
            }
            ComposeInput::Model { name, ty, optional } => {
                *parameter.ty = if optional {
                    syn::parse_quote!(
                        ::core::option::Option<<#ty as ::mirui::core::model::BindType>::Shared>
                    )
                } else {
                    syn::parse_quote!(<#ty as ::mirui::core::model::BindType>::Shared)
                };
                models.push(name.clone());
                captures.push(name);
            }
        }
    }

    if !captures.is_empty() {
        let checks = models
            .iter()
            .map(|name| syn::parse_quote!(cx.assert_binding(&#name);))
            .collect::<Vec<syn::Stmt>>();
        let props = props
            .iter()
            .map(|index| {
                let syn::FnArg::Typed(parameter) = &function.sig.inputs[*index] else {
                    unreachable!()
                };
                let syn::Pat::Ident(pattern) = &*parameter.pat else {
                    unreachable!()
                };
                pattern.ident.clone()
            })
            .collect();
        BoundUiCalls { captures, props }.visit_block_mut(&mut function.block);
        function.block.stmts.splice(0..0, checks);
    }

    let mut resources = ResourceExpressions {
        error: None,
        lower_projections: true,
        has_projection: false,
        models,
    };
    resources.visit_block_mut(&mut function.block);
    if let Some(error) = resources.error {
        return error.to_compile_error();
    }

    let begin_projections = resources
        .has_projection
        .then(|| quote!(cx.__begin_composed_root();));
    let inputs = function.sig.inputs.clone();
    let output = function.sig.output.clone();
    let block = &function.block;
    let block = if function.sig.unsafety.is_some() {
        quote!({ unsafe { #block } })
    } else {
        quote!(#block)
    };
    let execution = quote! {
        |cx: &mut ::mirui::ui::scope::UiScope<'_>, #inputs| #output #block
    };

    let mut arguments = Vec::with_capacity(function.sig.inputs.len());
    let mut conversions = Vec::new();
    for (index, input) in function.sig.inputs.iter_mut().enumerate() {
        let syn::FnArg::Typed(parameter) = input else {
            unreachable!("compose receiver validation already completed");
        };
        let argument = format_ident!(
            "__mirui_compose_arg_{index}",
            span = proc_macro2::Span::mixed_site(),
        );
        parameter.pat = syn::parse_quote!(#argument);
        let attributes = crate::function_attrs::cfg_attrs(&parameter.attrs);
        if props.contains(&index) {
            let ty = &parameter.ty;
            conversions.push(quote! {
                #(#attributes)*
                let #argument = ::core::convert::Into::<#ty>::into(#argument);
            });
            *parameter.ty = syn::parse_quote!(impl ::core::convert::Into<#ty>);
        }
        arguments.push(quote!(#(#attributes)* #argument));
    }
    function.sig.output = syn::parse_quote! {
        -> impl ::core::ops::FnOnce(&mut ::mirui::ui::scope::UiScope<'_>) #output
    };
    let run = quote!((#execution)(cx, #(#arguments),*));
    let run = begin_projections.map_or_else(|| run.clone(), |begin| quote!({ #begin #run }));
    function.block = syn::parse_quote! {
        {
            #(#conversions)*
            move |cx| #run
        }
    };
    let native = describable.then(|| {
        crate::native_attr::compose_export(&function.sig.ident, &original_block, &native_params)
    });
    if is_export {
        function.attrs.push(syn::parse_quote!(#[allow(dead_code)]));
    }
    quote! { #function #native }
}

struct ArgumentImplTraits {
    index: usize,
    parameters: Vec<syn::GenericParam>,
    attributes: Vec<syn::Attribute>,
}

impl VisitMut for ArgumentImplTraits {
    fn visit_type_mut(&mut self, ty: &mut syn::Type) {
        if let syn::Type::ImplTrait(implementation) = ty {
            let name = format_ident!(
                "__MiruiComposeInput{}_{}",
                self.index,
                self.parameters.len(),
                span = proc_macro2::Span::mixed_site()
            );
            let bounds = &implementation.bounds;
            let attributes = &self.attributes;
            self.parameters
                .push(syn::parse_quote!(#(#attributes)* #name: #bounds));
            *ty = syn::parse_quote!(#name);
        } else {
            syn::visit_mut::visit_type_mut(self, ty);
        }
    }
}

struct ResourceExpressions {
    error: Option<syn::Error>,
    lower_projections: bool,
    has_projection: bool,
    models: Vec<syn::Ident>,
}

pub(crate) fn prepare_event_composition(
    body: &mut syn::Block,
    captures: Vec<syn::Ident>,
) -> syn::Result<()> {
    if !captures.is_empty() {
        BoundUiCalls {
            captures,
            props: Vec::new(),
        }
        .visit_block_mut(body);
    }
    let mut resources = ResourceExpressions {
        error: None,
        lower_projections: false,
        has_projection: false,
        models: Vec::new(),
    };
    resources.visit_block_mut(body);
    resources.error.map_or(Ok(()), Err)
}

impl VisitMut for ResourceExpressions {
    fn visit_block_mut(&mut self, block: &mut syn::Block) {
        let saved = self.models.clone();
        for statement in &mut block.stmts {
            syn::visit_mut::visit_stmt_mut(self, statement);
            if let syn::Stmt::Local(local) = statement {
                self.models
                    .retain(|name| !crate::FreeCaptureUse::bound_by(name, &local.pat));
            }
        }
        self.models = saved;
    }

    fn visit_expr_closure_mut(&mut self, closure: &mut syn::ExprClosure) {
        let saved = self.models.clone();
        self.models.retain(|name| {
            !closure
                .inputs
                .iter()
                .any(|pat| crate::FreeCaptureUse::bound_by(name, pat))
        });
        syn::visit_mut::visit_expr_closure_mut(self, closure);
        self.models = saved;
    }

    fn visit_expr_mut(&mut self, expression: &mut syn::Expr) {
        if self.error.is_some() {
            return;
        }
        if self.lower_projections
            && let syn::Expr::Macro(call) = expression
            && call.mac.path.is_ident("animated")
        {
            match miril::expr_macro::parse_animated(&call.mac) {
                Ok(miril::expr_macro::Animated {
                    transition,
                    value: getter,
                }) => {
                    self.has_projection = true;
                    let attrs = &call.attrs;
                    let models = self
                        .models
                        .iter()
                        .filter(|name| crate::FreeCaptureUse::contains(&getter, name));
                    let capture = models.map(|name| quote!(let #name = ::mirui::core::model::SharedValue::share(&#name);));
                    *expression = syn::parse_quote!(#(#attrs)* cx.animated_value(#transition, {
                        #(#capture)*
                        move || { #getter }
                    }));
                }
                Err(error) => {
                    self.error = Some(error);
                    return;
                }
            }
        }
        if let syn::Expr::MethodCall(call) = expression
            && let Err(error) = lower_resource_receiver(&mut call.receiver)
        {
            self.error = Some(error);
            return;
        }
        syn::visit_mut::visit_expr_mut(self, expression);
    }

    fn visit_item_mut(&mut self, _item: &mut syn::Item) {}

    fn visit_macro_mut(&mut self, _macro_call: &mut syn::Macro) {}
}

fn lower_resource_receiver(receiver: &mut syn::Expr) -> syn::Result<()> {
    match receiver {
        syn::Expr::Paren(parenthesized) => lower_resource_receiver(&mut parenthesized.expr),
        syn::Expr::Group(grouped) => lower_resource_receiver(&mut grouped.expr),
        syn::Expr::Macro(expression) => {
            let Some(resource) =
                BindingSpec::parse_compose_resource_expression(expression.clone())?
            else {
                return Ok(());
            };
            let attributes = &expression.attrs;
            let lowered = match resource {
                ComposeResourceExpression::Gateway(syntax) => {
                    quote_spanned!(syntax.span()=> #(#attributes)* cx.__resources())
                }
                ComposeResourceExpression::Resource(binding) => {
                    let BindingSource::Resource(source) = &binding.source else {
                        unreachable!("Compose resource parsing produced a non-resource binding");
                    };
                    let ty = &source.ty;
                    let method = match (binding.access, binding.cardinality) {
                        (BindingAccess::Read, BindingCardinality::Required) => "__res_read",
                        (BindingAccess::Read, BindingCardinality::Optional) => "__res_optional",
                        (BindingAccess::Write, BindingCardinality::Required) => "__res_write",
                        _ => unreachable!("ResourceRole admitted unsupported Compose access"),
                    };
                    let method = syn::Ident::new(method, binding.syntax.span());
                    quote_spanned!(binding.syntax.span()=> #(#attributes)* cx.#method::<#ty>())
                }
            };
            *receiver = syn::parse2(lowered)?;
            Ok(())
        }
        _ => Ok(()),
    }
}

struct BoundUiCalls {
    captures: Vec<syn::Ident>,
    props: Vec<syn::Ident>,
}

impl VisitMut for BoundUiCalls {
    fn visit_block_mut(&mut self, block: &mut syn::Block) {
        let saved = (self.captures.clone(), self.props.clone());
        for statement in &mut block.stmts {
            syn::visit_mut::visit_stmt_mut(self, statement);
            if let syn::Stmt::Local(local) = statement {
                self.captures
                    .retain(|name| !crate::FreeCaptureUse::bound_by(name, &local.pat));
                self.props
                    .retain(|name| !crate::FreeCaptureUse::bound_by(name, &local.pat));
            }
        }
        (self.captures, self.props) = saved;
    }

    fn visit_expr_closure_mut(&mut self, closure: &mut syn::ExprClosure) {
        let saved = (self.captures.clone(), self.props.clone());
        self.captures.retain(|name| {
            !closure
                .inputs
                .iter()
                .any(|pat| crate::FreeCaptureUse::bound_by(name, pat))
        });
        self.props.retain(|name| {
            !closure
                .inputs
                .iter()
                .any(|pat| crate::FreeCaptureUse::bound_by(name, pat))
        });
        syn::visit_mut::visit_expr_closure_mut(self, closure);
        (self.captures, self.props) = saved;
    }

    fn visit_macro_mut(&mut self, macro_call: &mut syn::Macro) {
        if !is_ui_macro(&macro_call.path) {
            return;
        }
        if let Some(mut call) = parse_compose_call(&macro_call.tokens) {
            for argument in &mut call.args {
                let syn::Expr::Path(path) = argument else {
                    continue;
                };
                let Some(name) = path.path.get_ident() else {
                    continue;
                };
                if self.captures.contains(name) {
                    *argument = syn::parse_quote!(
                        ::mirui::core::model::SharedValue::share(&#name)
                    );
                }
            }
            macro_call.tokens = quote!(#call);
            return;
        }
        let original = macro_call.tokens.clone();
        let captures = self.captures.iter().map(|name| {
            if self.props.contains(name) {
                quote!(prop(#name))
            } else {
                quote!(#name)
            }
        });
        macro_call.tokens = quote! {
            __mirui_bind(#(#captures),*); #original
        };
    }
}

fn is_ui_macro(path: &syn::Path) -> bool {
    let mut segments = path.segments.iter();
    match (segments.next(), segments.next(), segments.next()) {
        (Some(ui), None, None) => path.leading_colon.is_none() && ui.ident == "ui",
        (Some(root), Some(ui), None) if ui.ident == "ui" => {
            root.ident == "mirui" || (root.ident == "crate" && path.leading_colon.is_none())
        }
        _ => false,
    }
}

fn parse_compose_call(tokens: &TokenStream) -> Option<syn::ExprCall> {
    let syn::Expr::Call(call) = syn::parse2::<syn::Expr>(tokens.clone()).ok()? else {
        return None;
    };
    let syn::Expr::Path(path) = &*call.func else {
        return None;
    };
    path.path
        .segments
        .last()
        .and_then(|segment| segment.ident.to_string().chars().next())
        .filter(|first| first.is_ascii_lowercase() || *first == '_')
        .map(|_| call)
}

#[cfg(test)]
#[path = "../tests/unit/compose_attr.rs"]
mod tests;
