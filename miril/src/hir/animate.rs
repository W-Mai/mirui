//! `#[animate(component = C)] fn f(..) { body }` as typed code compiles
//! it: the motion component `C` as a `#[component]` struct holding the
//! `Motion`, and an `Animation`-order system stepping each one in place,
//! running the body with the frame's value and removing `C` when the
//! motion is done, as the native expansion does. The body runs inline, its
//! bindings named as the function's parameters; early `return` is rewritten
//! to break out of the stepped frame, while `?` is rejected.
//!
//! Animation eligibility is decided for the whole crate ([`scan`]).

use quote::{format_ident, quote};
use syn::visit_mut::VisitMut;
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
    if !f.sig.generics.params.is_empty() || !matches!(f.sig.output, syn::ReturnType::Default) {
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
    let (body, has_return) = rewrite_returns(&f.block)?;
    let body_step = if has_return {
        quote! {
            '__mirui_anim: loop {
                #(#lets)*
                #body
                break;
            }
        }
    } else {
        quote! {
            {
                #(#lets)*
                #body
            }
        }
    };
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
                #body_step
                if __mirui_frame.done {
                    #commands.remove::<#motion_component>(__mirui_entity);
                }
            }
        }
    };
    Some(Desugared { component, system })
}

/// Rewrite top-level `return;` statements in `body` to `break '__mirui_anim;`
/// so the animation body can run inline inside the stepping loop; returns
/// `None` if `?` appears outside a closure.
fn rewrite_returns(body: &syn::Block) -> Option<(syn::Block, bool)> {
    struct Rewriter {
        has_return: bool,
        has_try: bool,
    }
    impl VisitMut for Rewriter {
        fn visit_expr_mut(&mut self, expr: &mut syn::Expr) {
            match expr {
                syn::Expr::Return(ret) => {
                    self.has_return = true;
                    let value = &ret.expr;
                    *expr = syn::parse_quote!(break '__mirui_anim #value);
                    return;
                }
                syn::Expr::Try(_) => {
                    self.has_try = true;
                    return;
                }
                syn::Expr::Closure(_) => return,
                _ => {}
            }
            syn::visit_mut::visit_expr_mut(self, expr);
        }
        fn visit_item_mut(&mut self, _: &mut syn::Item) {}
    }
    let mut cloned = body.clone();
    let mut r = Rewriter {
        has_return: false,
        has_try: false,
    };
    r.visit_block_mut(&mut cloned);
    (!r.has_try).then_some((cloned, r.has_return))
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
    /// The `#[model]` structs of the crate.
    pub models: std::collections::BTreeSet<String>,
    /// The `#[event]` structs and `impl Event` targets of the crate.
    pub events: std::collections::BTreeSet<String>,
    /// The `#[compose]` and `#[preview]` functions of the crate with their
    /// defining module's `Locals`, so cross-module compose calls resolve
    /// components/models declared in the callee's own module.
    pub composes: std::collections::BTreeMap<String, (syn::ItemFn, super::system::Locals)>,
    /// The `#[animate]` components of the crate.
    pub animated: std::collections::BTreeSet<String>,
    /// The `#[animate]` components typed code compiles.
    pub typed: std::collections::BTreeSet<String>,
}

/// The components, models, events, and composes of the crate whose modules hold
/// `modules`, and the animations typed code compiles (see the module docs).
pub fn scan(modules: &[&[syn::Item]], described: &super::system::Described) -> Scan {
    let mut scan = Scan::default();
    for items in modules {
        for item in *items {
            match item {
                syn::Item::Struct(s) => {
                    let name = s.ident.to_string();
                    if super::has_attr(&s.attrs, "component") {
                        scan.components.insert(name.clone());
                    }
                    if super::has_attr(&s.attrs, "model") {
                        scan.models.insert(name.clone());
                    }
                    if super::has_attr(&s.attrs, "event") {
                        scan.events.insert(name);
                    }
                }
                syn::Item::Impl(i) => {
                    if let Ok(Some(name)) = crate::module::event_impl_target(i) {
                        scan.events.insert(name);
                    }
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
    // Pass 1: build each module's own locals (including imported models,
    // components, and events) so cross-module composes carry their defining
    // module's locals.
    let mut own_locals: Vec<super::system::Locals> = modules
        .iter()
        .map(|items| module_locals(items, &scan, described))
        .collect();
    for (items, own) in modules.iter().zip(&own_locals) {
        for item in *items {
            if let syn::Item::Fn(f) = item
                && (super::has_attr(&f.attrs, "compose") || super::has_attr(&f.attrs, "preview"))
            {
                scan.composes
                    .insert(f.sig.ident.to_string(), (f.clone(), own.clone()));
            }
        }
    }
    // Pass 2: refresh module locals now that crate-wide `composes` are known.
    own_locals = modules
        .iter()
        .map(|items| module_locals(items, &scan, described))
        .collect();
    for (items, own) in modules.iter().zip(&own_locals) {
        for item in *items {
            let syn::Item::Fn(f) = item else { continue };
            let Some(d) = desugar(f) else { continue };
            let name = d.component.ident.to_string();
            let users_typed = modules.iter().zip(&own_locals).all(|(items, locals)| {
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

/// What a typed `#[system]`, `#[install]`, or `#[compose]` of the module
/// holding `items` may name: its own structs/composes, and the crate's
/// components, models, events, and composes it imports.
pub fn module_locals(
    items: &[syn::Item],
    scan: &Scan,
    described: &super::system::Described,
) -> super::system::Locals {
    let mut locals = super::system::locals(items);
    for item in items {
        match item {
            syn::Item::Use(u) => {
                let mut out = Vec::new();
                super::flatten_use(&u.tree, &mut Vec::new(), &mut out);
                for (path, alias, is_glob) in out {
                    if is_glob {
                        for name in &scan.components {
                            locals.insert_component(name.clone());
                        }
                        for name in &scan.models {
                            locals.insert_model(name.clone());
                        }
                        for name in &scan.events {
                            locals.insert_event(name.clone());
                        }
                        for (name, (f, def_locals)) in &scan.composes {
                            if !locals.composes.contains_key(name) {
                                locals.insert_compose(
                                    name.clone(),
                                    f.clone(),
                                    Some(def_locals.clone()),
                                );
                            }
                        }
                    } else if let (Some(alias), Some(leaf)) = (alias, path.last()) {
                        if scan.components.contains(leaf) {
                            locals.insert_component(alias.clone());
                        }
                        if scan.models.contains(leaf) {
                            locals.insert_model(alias.clone());
                        }
                        if scan.events.contains(leaf) {
                            locals.insert_event(alias.clone());
                        }
                        if let Some((f, def_locals)) = scan.composes.get(leaf) {
                            locals.insert_compose(alias, f.clone(), Some(def_locals.clone()));
                        }
                    }
                }
            }
            syn::Item::Fn(f) => {
                if let Some(d) = desugar(f)
                    && scan.components.contains(&d.component.ident.to_string())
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
