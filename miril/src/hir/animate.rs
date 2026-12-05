//! `#[animate(component = C)] fn f(..) { body }` as typed code compiles
//! it: the motion component `C` as a `#[component]` struct holding the
//! `Motion`, and an `Animation`-order system stepping each one in place,
//! running the body with the frame's value and removing `C` when the
//! motion is done, as the native expansion does. The body runs inline, its
//! bindings named as the function's parameters; a body that `return`s or
//! uses `?` keeps the role lowering.

use quote::{format_ident, quote};
use syn::visit::Visit;
use syn::{ItemFn, ItemStruct};

use crate::animate::{AnimateArgs, reject_motion_component_alias};
use crate::binding::{BindingAccess, BindingCapability, BindingSource, BindingSpec, ModelSource};

/// The items typed code compiles for one `#[animate]` function.
pub struct Desugared {
    pub component: ItemStruct,
    pub system: ItemFn,
}

/// The name of the system typed code compiles for the `#[animate]`
/// function `f`.
pub fn system_name(f: &str) -> String {
    format!("__mirui_animate_system_{f}")
}

/// [`Desugared`] for `f`, when it is an `#[animate]` function whose body
/// runs inline.
pub fn desugar(f: &ItemFn) -> Option<Desugared> {
    let attr = f.attrs.iter().find(|a| a.path().is_ident("animate"))?;
    let args = match &attr.meta {
        syn::Meta::List(list) => syn::parse2::<AnimateArgs>(list.tokens.clone()).ok()?,
        _ => return None,
    };
    let bindings = BindingSpec::parse_animate_parameters(&f.sig.inputs).ok()?;
    reject_motion_component_alias(&args.component, &bindings).ok()?;
    if !f.sig.generics.params.is_empty()
        || !matches!(f.sig.output, syn::ReturnType::Default)
        || leaves(&f.block)
    {
        return None;
    }
    let vis = &f.vis;
    let motion_component = &args.component;
    let component: ItemStruct = syn::parse_quote! {
        #[component]
        #vis struct #motion_component(#vis ::mirui::anim::Motion);
    };

    let mut models = Vec::new();
    let mut items = Vec::new();
    let mut names = Vec::new();
    let mut lets = Vec::new();
    let mut commands = format_ident!("__mirui_commands");
    for binding in &bindings {
        let name = &binding.name;
        match &binding.source {
            BindingSource::Model(ModelSource::Registered { ty }) => {
                models.push(quote!(#name: model!(#ty)));
            }
            BindingSource::Component(c) => {
                let ty = &c.ty;
                items.push(match binding.access {
                    BindingAccess::Write => quote!(mut #ty),
                    _ => quote!(#ty),
                });
                names.push(name.clone());
            }
            BindingSource::Capability(BindingCapability::Entity) => {
                lets.push(quote!(let #name = __mirui_entity;));
            }
            BindingSource::Capability(BindingCapability::Motion) => {
                lets.push(quote!(let #name = __mirui_frame.value;));
            }
            BindingSource::Capability(BindingCapability::Commands) => commands = name.clone(),
            _ => return None,
        }
    }
    let body = &f.block;
    let system = format_ident!("{}", system_name(&f.sig.ident.to_string()));
    let system: ItemFn = syn::parse_quote! {
        #[system]
        fn #system(
            #(#models,)*
            __mirui_delta: res!(optional ::mirui::ecs::DeltaTimeMs),
            __mirui_rows: query!(Entity, mut #motion_component, #(#items,)*),
            #commands: commands!(),
        ) {
            let __mirui_delta_ms = match __mirui_delta {
                Some(__mirui_value) => __mirui_value.0,
                None => 16,
            };
            for (__mirui_entity, __mirui_motion, #(#names,)*) in __mirui_rows {
                let mut __mirui_stepped = __mirui_motion.0;
                let __mirui_frame =
                    ::mirui::__macro_support::step_motion(&mut __mirui_stepped, __mirui_delta_ms);
                __mirui_motion.0 = __mirui_stepped;
                {
                    #(#lets)*
                    #body
                }
                if __mirui_frame.done {
                    #commands.remove::<#motion_component>(__mirui_entity);
                }
            }
        }
    };
    Some(Desugared { component, system })
}

/// Whether `body` leaves the function other than by its end: a `return` or
/// a `?` outside a closure.
fn leaves(body: &syn::Block) -> bool {
    struct Leaves(bool);
    impl<'ast> Visit<'ast> for Leaves {
        fn visit_expr_return(&mut self, _: &'ast syn::ExprReturn) {
            self.0 = true;
        }
        fn visit_expr_try(&mut self, _: &'ast syn::ExprTry) {
            self.0 = true;
        }
        fn visit_expr_closure(&mut self, _: &'ast syn::ExprClosure) {}
        fn visit_item(&mut self, _: &'ast syn::Item) {}
    }
    let mut v = Leaves(false);
    v.visit_block(body);
    v.0
}

/// Whether `f` names `ident` anywhere in its tokens.
pub fn mentions(f: &ItemFn, ident: &str) -> bool {
    fn go(tokens: proc_macro2::TokenStream, ident: &str) -> bool {
        tokens.into_iter().any(|t| match t {
            proc_macro2::TokenTree::Ident(i) => i == ident,
            proc_macro2::TokenTree::Group(g) => go(g.stream(), ident),
            _ => false,
        })
    }
    go(quote!(#f), ident)
}
