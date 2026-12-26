use miril::niche::{NicheInput, NicheParam};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use xrune::ds_node::DsTreeRef;
use xrune::ds_node::node_enum::DsNode;
use xrune::ds_rune::DsRune;
use xrune::ds_rune::decipher::decipher;

use crate::MiruiRune;

pub fn expand(input: TokenStream) -> TokenStream {
    match syn::parse2::<NicheInput>(input) {
        Ok(NicheInput::Expr(name)) => quote! { <#name>::__view() },
        Ok(NicheInput::Decl {
            name,
            params,
            children,
        }) => expand_decl(name, params, &children),
        Err(e) => e.to_compile_error(),
    }
}

fn expand_decl(name: syn::Ident, params: Vec<NicheParam>, children: &[DsTreeRef]) -> TokenStream {
    let world_expr = crate::scope_world_expr();
    let mut rune = MiruiRune::new_mold(world_expr.clone(), quote! { cx.parent() });
    let props: Vec<_> = params
        .iter()
        .filter(|param| param.prop)
        .map(|param| param.name.clone())
        .collect();
    rune.props = props.clone();
    for child in children {
        decipher(child, &mut rune);
    }
    let body_tokens = crate::capture_output(rune.seal(), props);

    let mut slot_names = Vec::new();
    for child in children {
        collect_decl_slots(child, &mut slot_names);
    }

    let slot_methods: Vec<TokenStream> = slot_names
        .iter()
        .map(|slot| {
            let m = format_ident!("__slot_{}", slot);
            quote! {
                #[doc(hidden)]
                #[allow(non_snake_case)]
                pub fn #m() {}
            }
        })
        .collect();

    let (struct_decl, param_binds, static_input_markers) = if params.is_empty() {
        (
            quote! {
                #[derive(Default)]
                pub struct #name;
            },
            quote! {},
            Vec::new(),
        )
    } else {
        for p in &params {
            if !p.prop
                && let Err(err) = miril::component::check_input_name(&p.name)
            {
                return err.to_compile_error();
            }
        }
        let field_defs = params.iter().map(|p| {
            let n = &p.name;
            let t = &p.ty;
            if p.prop {
                quote! { pub #n: ::mirui::ui::Prop<#t> }
            } else {
                quote! { pub #n: #t }
            }
        });
        let static_input_markers: Vec<TokenStream> = params
            .iter()
            .filter(|p| !p.prop && miril::component::forwarded_type(&p.ty).is_none())
            .map(|p| {
                let marker = format_ident!("__mirui_property_{}", p.name);
                quote! {
                    #[doc(hidden)]
                    pub fn #marker(&self) -> ::mirui::__macro_support::ForwardProp {
                        ::mirui::__macro_support::ForwardProp
                    }
                }
            })
            .collect();
        let bind_names: Vec<_> = params.iter().map(|p| &p.name).collect();
        (
            quote! {
                #[derive(Default)]
                pub struct #name {
                    #( #field_defs, )*
                }
            },
            quote! {
                let __mold_params = match (#world_expr).get::<#name>(__mirui_parent) {
                    Some(p) => (#( ::core::clone::Clone::clone(&p.#bind_names), )*),
                    None => return,
                };
                let ( #( #bind_names, )* ) = __mold_params;
            },
            static_input_markers,
        )
    };

    let existence_check = if params.is_empty() {
        quote! {
            if (#world_expr).get::<#name>(__mirui_parent).is_none() {
                return;
            }
        }
    } else {
        quote! {}
    };

    quote! {
        #[::mirui::component]
        #struct_decl

        impl #name {
            #( #slot_methods )*
            #( #static_input_markers )*

            #[doc(hidden)]
            pub fn __attach_scoped(cx: &mut ::mirui::ui::UiScope<'_>) {
                let __mirui_parent: ::mirui::ecs::Entity = cx.parent();
                #existence_check
                if (#world_expr).get::<::mirui::ui::NicheMap>(__mirui_parent).is_some() {
                    return;
                }
                #param_binds

                let mut __mold_niche_map = ::mirui::ui::NicheMap::new();
                let _ = #body_tokens;
                (#world_expr).insert(__mirui_parent, __mold_niche_map);
            }

            pub fn __view() -> ::mirui::ui::View {
                ::mirui::__macro_support::assemble_view::<Self>(
                    ::mirui::__macro_support::ViewDescriptor {
                        name: stringify!(#name),
                        paint: ::core::option::Option::None,
                        paint_phase: ::mirui::ui::view::PaintPhase::BeforeChildren,
                        attach: ::core::option::Option::Some(::mirui::__macro_support::AttachDefinition::Composition(Self::__attach_scoped)),
                        input: ::core::option::Option::None,
                        observation: ::core::option::Option::None,
                        query_dependencies: &[],
                        systems: &[],
                        invalidation: ::mirui::ui::view::ViewInvalidation::Visual,
                    },
                )
            }
        }
    }
}

fn collect_decl_slots(tree: &DsTreeRef, out: &mut Vec<String>) {
    let borrowed = tree.borrow();
    if let DsNode::Niche(n) = borrowed.get_node()
        && n.is_declaration()
    {
        let name = n.get_name().to_string();
        if !out.contains(&name) {
            out.push(name);
        }
    }
    for child in borrowed.get_children() {
        collect_decl_slots(child, out);
    }
}
