use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{ItemFn, ReturnType, Type};

use crate::child_scope::ChildScope;
use miril::compose_decl::{ComposeInput, parse_compose_input};
use miril::preview_decl::{PreviewAttrSpec, extract_preview_attrs, validate_preview_signature};

pub fn expand(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand_inner(attr, item).unwrap_or_else(|error| error.to_compile_error())
}

fn expand_inner(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let mut function: ItemFn = syn::parse2(item)?;
    let specs = extract_preview_attrs(&attr, &mut function.attrs)?;
    validate_preview_signature(&function)?;

    let fn_ident = function.sig.ident.clone();
    let fn_name_str = fn_ident.to_string();
    let visibility = function.vis.clone();
    let return_ty = match &function.sig.output {
        ReturnType::Default => quote!(()),
        ReturnType::Type(_, ty) => {
            let scoped = ChildScope::ty(ty);
            quote!(#scoped)
        }
    };

    let mut model_params: Vec<(syn::Ident, Type)> = Vec::new();
    for input in &function.sig.inputs {
        if let ComposeInput::Model {
            name,
            ty,
            optional: false,
        } = parse_compose_input(input)?
        {
            model_params.push((name, ChildScope::ty(&ty)));
        }
    }

    // Lower the authored function body through `#[compose]` into a hidden sibling helper
    // so every identifier inside the body resolves in the author's exact lexical scope.
    let helper_ident = format_ident!("__mirui_preview_body_{fn_ident}", span = Span::mixed_site());
    let mut helper_fn = function.clone();
    helper_fn.vis = syn::Visibility::Inherited;
    helper_fn.sig.ident = helper_ident.clone();
    helper_fn.attrs.push(syn::parse_quote!(#[doc(hidden)]));
    helper_fn.attrs.push(syn::parse_quote!(#[allow(dead_code)]));
    let lowered_helper = crate::compose_attr::expand(TokenStream::new(), quote!(#helper_fn));

    // Build `SPECS: &[PreviewSpec]` array literal.
    let spec_literals: Vec<TokenStream> = specs
        .iter()
        .map(|spec| render_spec_literal(&fn_name_str, spec))
        .collect();
    let spec_count = specs.len();

    // Build per-variant install dispatch arms.
    let install_arms: Vec<TokenStream> = specs
        .iter()
        .enumerate()
        .filter_map(|(idx, spec)| {
            let path = spec.install.as_ref()?;
            let mut scoped_expr: syn::Expr = syn::parse_quote!(#path);
            scoped_expr = ChildScope::expression(&scoped_expr);
            Some(quote! {
                #idx => {
                    app.install(#scoped_expr);
                }
            })
        })
        .collect();
    let apply_install = if install_arms.is_empty() {
        quote! { let _ = index; }
    } else {
        quote! {
            match index {
                #(#install_arms)*
                _ => {}
            }
        }
    };

    let module_body = if model_params.is_empty() {
        let registry_entries: Vec<TokenStream> = (0..spec_count)
            .map(|idx| {
                let entry_ident =
                    format_ident!("__MIRUI_PREVIEW_ENTRY_{idx}", span = Span::mixed_site());
                let build_ident =
                    format_ident!("__mirui_preview_build_{idx}", span = Span::mixed_site());
                quote! {
                    ::mirui::__mirui_preview_register! {
                        fn #build_ident() -> ::mirui::preview::PreviewApp {
                            preview_at(#idx)
                        }

                        #[::mirui::preview::__linkme::distributed_slice(::mirui::preview::REGISTRY)]
                        #[linkme(crate = ::mirui::preview::__linkme)]
                        static #entry_ident: ::mirui::preview::PreviewEntry =
                            ::mirui::preview::PreviewEntry {
                                spec: &SPECS[#idx],
                                build: #build_ident,
                            };
                    }
                }
            })
            .collect();

        quote! {
            pub const SPECS: &[::mirui::preview::PreviewSpec] = &[#(#spec_literals),*];
            pub const SPEC: &::mirui::preview::PreviewSpec = &SPECS[0];

            /// Mount this preview's widget tree into an existing [`App`][::mirui::app::App].
            pub fn mount<B, F>(app: &mut ::mirui::app::App<B, F>) -> #return_ty
            where
                B: ::mirui::surface::Surface,
                F: ::mirui::app::RendererFactory<B>,
            {
                let root = app.root().unwrap_or_else(|| app.spawn_root().id());
                app.compose(root, super::#helper_ident())
            }

            /// Build a ready-to-inspect [`PreviewApp`][::mirui::preview::PreviewApp] for variant `index`.
            pub fn preview_at(index: usize) -> ::mirui::preview::PreviewApp {
                let spec = &SPECS[index];
                let mut app = ::mirui::preview::PreviewApp::new(spec);
                #apply_install
                app.apply_spec();
                let root = app.root();
                app.compose(root, super::#helper_ident());
                app.step();
                app
            }

            /// Build a ready-to-inspect [`PreviewApp`][::mirui::preview::PreviewApp] for the first variant.
            pub fn preview() -> ::mirui::preview::PreviewApp {
                preview_at(0)
            }

            #(#registry_entries)*
        }
    } else {
        let mount_params: Vec<TokenStream> = model_params
            .iter()
            .map(|(name, ty)| quote!(#name: <#ty as ::mirui::core::model::BindType>::Shared))
            .collect();
        let raw_params: Vec<TokenStream> = model_params
            .iter()
            .map(|(name, ty)| quote!(#name: #ty))
            .collect();
        let param_names: Vec<&syn::Ident> = model_params.iter().map(|(name, _)| name).collect();
        let register_raw: Vec<TokenStream> = model_params
            .iter()
            .map(|(name, _)| {
                quote! {
                    let #name = app.add_model(#name).finish();
                }
            })
            .collect();
        let clone_for_compose: Vec<TokenStream> = model_params
            .iter()
            .map(|(name, _)| quote!(::mirui::core::model::SharedValue::share(&#name)))
            .collect();
        let shared_types: Vec<TokenStream> = model_params
            .iter()
            .map(|(_, ty)| quote!(<#ty as ::mirui::core::model::BindType>::Shared))
            .collect();

        let with_return_ty = if model_params.len() == 1 {
            let shared = &shared_types[0];
            quote!((::mirui::preview::PreviewApp, #shared))
        } else {
            quote!((::mirui::preview::PreviewApp, #(#shared_types),*))
        };

        quote! {
            pub const SPECS: &[::mirui::preview::PreviewSpec] = &[#(#spec_literals),*];
            pub const SPEC: &::mirui::preview::PreviewSpec = &SPECS[0];

            /// Mount this preview's widget tree into an existing [`App`][::mirui::app::App].
            pub fn mount<B, F>(
                app: &mut ::mirui::app::App<B, F>,
                #(#mount_params),*
            ) -> #return_ty
            where
                B: ::mirui::surface::Surface,
                F: ::mirui::app::RendererFactory<B>,
            {
                let root = app.root().unwrap_or_else(|| app.spawn_root().id());
                app.compose(root, super::#helper_ident(#(#param_names),*))
            }

            /// Build a ready-to-inspect [`PreviewApp`][::mirui::preview::PreviewApp] for variant `index`
            /// using caller-supplied initial model value(s), returning the app and registered model handle(s).
            pub fn preview_at_with(index: usize, #(#raw_params),*) -> #with_return_ty {
                let spec = &SPECS[index];
                let mut app = ::mirui::preview::PreviewApp::new(spec);
                #apply_install
                app.apply_spec();
                #(#register_raw)*
                let root = app.root();
                app.compose(root, super::#helper_ident(#(#clone_for_compose),*));
                app.step();
                (app, #(#param_names),*)
            }

            /// Build a ready-to-inspect [`PreviewApp`][::mirui::preview::PreviewApp] for the first variant
            /// using caller-supplied initial model value(s).
            pub fn preview_with(#(#raw_params),*) -> #with_return_ty {
                preview_at_with(0, #(#param_names),*)
            }
        }
    };

    let _ = function.sig.span();
    Ok(quote! {
        ::mirui::__mirui_preview_gate! {
            #lowered_helper

            #[allow(non_snake_case, non_camel_case_types, dead_code)]
            #visibility mod #fn_ident {
                #[allow(unused_imports)]
                use super::*;

                #module_body
            }
        }
    })
}

fn render_spec_literal(fn_name: &str, spec: &PreviewAttrSpec) -> TokenStream {
    let display_name = spec.name.as_deref().unwrap_or(fn_name);
    let width = spec.width;
    let height = spec.height;
    let theme = match &spec.theme {
        Some(t) => quote!(::core::option::Option::Some(#t)),
        None => quote!(::core::option::Option::None),
    };
    let locale = match &spec.locale {
        Some(l) => quote!(::core::option::Option::Some(#l)),
        None => quote!(::core::option::Option::None),
    };
    let scale_q8 = spec.scale_q8;
    let screen_radius = spec.screen_radius;
    let [si_t, si_r, si_b, si_l] = spec.screen_insets;
    let safe_insets = match spec.safe_insets {
        Some([t, r, b, l]) => quote!(::core::option::Option::Some([#t, #r, #b, #l])),
        None => quote!(::core::option::Option::None),
    };
    let format = match spec.format {
        Some(miril::preview_decl::PreviewFormat::Rgba8888) => {
            quote!(::core::option::Option::Some(
                ::mirui::render::texture::ColorFormat::RGBA8888
            ))
        }
        Some(miril::preview_decl::PreviewFormat::Bgra8888) => {
            quote!(::core::option::Option::Some(
                ::mirui::render::texture::ColorFormat::BGRA8888
            ))
        }
        Some(miril::preview_decl::PreviewFormat::Rgb888) => {
            quote!(::core::option::Option::Some(
                ::mirui::render::texture::ColorFormat::RGB888
            ))
        }
        Some(miril::preview_decl::PreviewFormat::Rgb565) => {
            quote!(::core::option::Option::Some(
                ::mirui::render::texture::ColorFormat::RGB565
            ))
        }
        Some(miril::preview_decl::PreviewFormat::Rgb565Swapped) => {
            quote!(::core::option::Option::Some(
                ::mirui::render::texture::ColorFormat::RGB565Swapped
            ))
        }
        None => quote!(::core::option::Option::None),
    };
    quote! {
        ::mirui::preview::PreviewSpec {
            fn_name: #fn_name,
            name: #display_name,
            width: #width,
            height: #height,
            theme: #theme,
            locale: #locale,
            scale_q8: #scale_q8,
            screen_radius: #screen_radius,
            screen_insets: [#si_t, #si_r, #si_b, #si_l],
            safe_insets: #safe_insets,
            format: #format,
        }
    }
}
