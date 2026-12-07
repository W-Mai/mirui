//! `#[animate(component = C)] fn f(..) { body }` as typed code compiles
//! it: the motion component `C` as a `#[component]` struct holding the
//! `Motion`, and an `Animation`-order system stepping each one in place,
//! running the body with the frame's value and removing `C` when the
//! motion is done, as the native expansion does. The body runs inline, its
//! bindings named as the function's parameters; a body that `return`s or
//! uses `?` keeps the role lowering.
//!
//! Whether typed code compiles an animation is decided for the whole crate
//! ([`scan`]): role code cannot hold the plain `Motion`, so every role
//! function naming the component, in any module, must be typed code too.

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
    let attr = f.attrs.iter().find(|a| {
        a.path()
            .segments
            .last()
            .is_some_and(|s| s.ident == "animate")
    })?;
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

/// What [`scan`] finds in the crate.
#[derive(Default)]
pub struct Scan {
    /// The `#[component]` structs and `#[animate]` components of the crate.
    pub components: std::collections::BTreeSet<String>,
    /// The `#[animate]` components of the crate.
    pub animated: std::collections::BTreeSet<String>,
    /// The `#[animate]` components typed code compiles.
    pub typed: std::collections::BTreeSet<String>,
}

/// The components of the crate whose root file holds `items`, and the
/// animations typed code compiles (see the module docs).
pub fn scan(
    items: &[syn::Item],
    path: &str,
    loader: &mut dyn super::SourceLoader,
    described: &super::system::Described,
) -> Scan {
    let mut modules = Vec::new();
    modules_of(items.to_vec(), path, loader, &mut modules, 0);
    let mut scan = Scan::default();
    for items in &modules {
        for item in items {
            match item {
                syn::Item::Struct(s) if super::has_attr(&s.attrs, "component") => {
                    scan.components.insert(s.ident.to_string());
                }
                syn::Item::Fn(f) => {
                    if let Some(d) = desugar(f) {
                        scan.components.insert(d.component.ident.to_string());
                        scan.animated.insert(d.component.ident.to_string());
                    }
                }
                _ => {}
            }
        }
    }
    let locals: Vec<super::system::Locals> = modules
        .iter()
        .map(|items| module_locals(items, &scan.components, described))
        .collect();
    for (items, own) in modules.iter().zip(&locals) {
        for item in items {
            let syn::Item::Fn(f) = item else { continue };
            let Some(d) = desugar(f) else { continue };
            let name = d.component.ident.to_string();
            let users_typed = modules.iter().zip(&locals).all(|(items, locals)| {
                items.iter().all(|item| match item {
                    syn::Item::Fn(f)
                        if super::ROLE_ATTRS.iter().any(|r| {
                            *r != "install" && *r != "animate" && super::has_attr(&f.attrs, r)
                        }) && mentions(f, &name) =>
                    {
                        super::system::typed(f, locals, described)
                            || super::compose::typed(
                                f,
                                locals,
                                described,
                                &super::compose::Niches::default(),
                            )
                    }
                    _ => true,
                })
            });
            if users_typed && super::system::typed(&d.system, own, described) {
                scan.typed.insert(name);
            }
        }
    }
    scan
}

/// What a typed `#[system]` or `#[compose]` of the module holding `items`
/// may name: its own structs, and the crate's `components` it imports.
pub fn module_locals(
    items: &[syn::Item],
    components: &std::collections::BTreeSet<String>,
    described: &super::system::Described,
) -> super::system::Locals {
    let mut locals = super::system::locals(items);
    for item in items {
        match item {
            syn::Item::Use(u) => {
                let mut out = Vec::new();
                super::flatten_use(&u.tree, &mut Vec::new(), &mut out);
                for (path, alias, _) in out {
                    if let (Some(alias), Some(leaf)) = (alias, path.last())
                        && components.contains(leaf)
                    {
                        locals.insert_component(alias);
                    }
                }
            }
            syn::Item::Fn(f) => {
                if let Some(d) = desugar(f)
                    && components.contains(&d.component.ident.to_string())
                {
                    locals.insert_component(d.component.ident.to_string());
                }
            }
            _ => {}
        }
    }
    locals.handlers = super::system::handlers(items, &locals, described);
    locals
}

/// The item lists of the module holding `items` (at `path`) and of its
/// submodules, `#[cfg(test)]` items removed.
fn modules_of(
    mut items: Vec<syn::Item>,
    path: &str,
    loader: &mut dyn super::SourceLoader,
    out: &mut Vec<Vec<syn::Item>>,
    depth: u32,
) {
    if depth > 32 {
        return;
    }
    let mut file = syn::File {
        shebang: None,
        attrs: Vec::new(),
        items: std::mem::take(&mut items),
    };
    super::cfg::strip(&mut file);
    for item in &file.items {
        let syn::Item::Mod(m) = item else { continue };
        match &m.content {
            Some((_, inner)) => modules_of(inner.clone(), path, loader, out, depth + 1),
            None => {
                if let Some((sub, text)) = loader.load_submodule(path, &m.ident.to_string())
                    && let Ok(mut parsed) = syn::parse_file(&text)
                {
                    super::cfg::strip(&mut parsed);
                    modules_of(parsed.items, &sub, loader, out, depth + 1);
                }
            }
        }
    }
    out.push(file.items);
}
