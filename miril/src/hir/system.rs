//! Checks which `#[system]` and `#[event]` functions have typed role
//! signatures: queries over local or described components, declared or host
//! models, described resources and events, commands on those components and,
//! for an event handler, its entity and scalar installation parameters.

use std::collections::BTreeSet;

use syn::{Item, ItemFn};

use crate::compose::{ComposeParamKind, QueryItemIr, parse_role_type};

/// The `#[component]` and `#[model]` structs of one file, by name.
#[derive(Clone, Default)]
pub struct Locals {
    components: BTreeSet<String>,
    models: BTreeSet<String>,
    events: BTreeSet<String>,
    /// The `#[event]` functions typed code compiles, by name.
    pub handlers: std::collections::BTreeMap<String, Handler>,
    /// The `#[compose]` functions, by name, with an optional defining-module
    /// `Locals` when imported from another module in the crate.
    pub composes: std::collections::BTreeMap<String, (syn::ItemFn, Option<Box<Locals>>)>,
}

/// An event handler as a `ui!` binding sees it.
#[derive(Clone, Debug)]
pub struct Handler {
    /// The installation parameters in order: the model a `model!` one
    /// names, `None` for a scalar.
    pub installs: Vec<Option<String>>,
    /// The event its `event!` parameter names.
    pub event: Option<String>,
}

/// The typed `#[event]` functions of `items` (see [`typed`]).
pub fn handlers(
    items: &[Item],
    locals: &Locals,
    described: &Described,
) -> std::collections::BTreeMap<String, Handler> {
    let last = |ty: &syn::Type| match ty {
        syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        _ => None,
    };
    items
        .iter()
        .filter_map(|item| match item {
            Item::Fn(f) if super::has_attr(&f.attrs, "event") && typed(f, locals, described) => {
                let mut handler = Handler {
                    installs: Vec::new(),
                    event: None,
                };
                for input in &f.sig.inputs {
                    let syn::FnArg::Typed(pt) = input else {
                        continue;
                    };
                    match parse_role_type(&pt.ty) {
                        Ok(ComposeParamKind::ModelRead(ty)) => handler.installs.push(last(&ty)),
                        Ok(ComposeParamKind::Plain(_)) => handler.installs.push(None),
                        Ok(ComposeParamKind::Event(ty)) => handler.event = last(&ty),
                        _ => {}
                    }
                }
                Some((f.sig.ident.to_string(), handler))
            }
            _ => None,
        })
        .collect()
}

impl Locals {
    /// Whether `name` is an event these items declare.
    pub fn is_event(&self, name: &str) -> bool {
        self.events.contains(name)
    }

    /// Whether `name` is a `#[component]` struct these items declare.
    pub fn is_component(&self, name: &str) -> bool {
        self.components.contains(name)
    }

    /// Count `name` among the `#[component]` structs, for one the items
    /// generate.
    pub(crate) fn insert_component(&mut self, name: String) {
        self.components.insert(name);
    }

    /// Count `name` among the `#[model]` structs imported from another module.
    pub(crate) fn insert_model(&mut self, name: String) {
        self.models.insert(name);
    }

    /// Count `name` among the `#[event]` structs imported from another module.
    pub(crate) fn insert_event(&mut self, name: String) {
        self.events.insert(name);
    }

    /// Record a `#[compose]` imported from another module alongside its own
    /// defining-module locals so cross-module widget/component references
    /// typecheck against their defining module.
    pub(crate) fn insert_compose(
        &mut self,
        name: String,
        f: syn::ItemFn,
        defining_locals: Option<Locals>,
    ) {
        self.composes
            .insert(name, (f, defining_locals.map(Box::new)));
    }

    /// Whether `name` is a model these items declare.
    pub fn is_model(&self, name: &str) -> bool {
        self.models.contains(name)
    }
}

/// The structs of `items` a typed `#[system]` may name.
pub fn locals(items: &[Item]) -> Locals {
    let mut locals = Locals::default();
    for item in items {
        // The native form of a module event: `impl Event for Name { .. }`.
        if let Item::Impl(i) = item
            && let Ok(Some(name)) = crate::module::event_impl_target(i)
        {
            locals.events.insert(name);
        }
        if let Item::Fn(f) = item
            && (super::has_attr(&f.attrs, "compose") || super::has_attr(&f.attrs, "preview"))
        {
            locals
                .composes
                .insert(f.sig.ident.to_string(), (f.clone(), None));
        }
        if let Item::Struct(s) = item {
            let name = s.ident.to_string();
            if super::has_attr(&s.attrs, "component") {
                locals.components.insert(name.clone());
            }
            if super::has_attr(&s.attrs, "model") {
                locals.models.insert(name.clone());
            }
            if super::has_attr(&s.attrs, "event") {
                locals.events.insert(name);
            }
        }
    }
    locals
}

/// The resources, events and widgets the API catalog describes, by name.
#[derive(Default)]
pub struct Described {
    pub resources: BTreeSet<String>,
    pub events: BTreeSet<String>,
    /// The events whose binding callable installs a handler where a native
    /// `on E` does: notifications without options, and bubbling events
    /// (gestures) with or without options.
    pub bindable_events: BTreeSet<String>,
    pub components: BTreeSet<String>,
    pub models: BTreeSet<String>,
    pub commands: BTreeSet<String>,
    pub widgets: std::collections::BTreeMap<String, super::compose::WidgetShape>,
    pub traits: Vec<(&'static str, &'static mirui_schema::api::TraitDesc)>,
    pub type_paths: std::collections::BTreeMap<&'static str, String>,
}

/// Whether `f` is a `#[system]`, `#[timer]` or `#[event]` typed code
/// compiles: no
/// generics, no result (an event handler may return `bool`, which decides
/// a bubbling event as a native `bool` callback does), and every parameter a `query!` over local or
/// described components, a `model!` of a local model, a `res!`,
/// `res!(mut ..)` or `res!(optional ..)` the API catalog describes or a `commands!` used only for local or described components; an event
/// handler may also take its described `event!`, its `entity!()` and
/// scalar installation parameters; a timer takes only `model!`,
/// `entity!()` and `commands!`.
pub fn typed(f: &ItemFn, locals: &Locals, described: &Described) -> bool {
    let event = super::has_attr(&f.attrs, "event");
    let timer = super::has_attr(&f.attrs, "timer");
    let role = if event {
        "event"
    } else if timer {
        "timer"
    } else {
        "system"
    };
    let last = |ty: &syn::Type, set: &BTreeSet<String>| {
        matches!(ty, syn::Type::Path(p)
            if p.path.segments.last().is_some_and(|s| set.contains(&s.ident.to_string())))
    };
    let scalar = |ty: &syn::Type| {
        matches!(ty, syn::Type::Path(p) if p.qself.is_none()
            && p.path.get_ident().is_some_and(|i| ["bool", "i32", "u32", "Fixed"].iter().any(|s| i == s)))
    };
    fn plain_capture(ty: &syn::Type) -> bool {
        match ty {
            syn::Type::Path(p) => p.qself.is_none(),
            syn::Type::Tuple(t) => t.elems.iter().all(plain_capture),
            syn::Type::Array(a) => plain_capture(&a.elem),
            syn::Type::Paren(p) => plain_capture(&p.elem),
            _ => false,
        }
    }
    let named = |ty: &syn::Type, set: &BTreeSet<String>| {
        matches!(ty, syn::Type::Path(p) if p.qself.is_none()
            && p.path.segments.len() == 1
            && set.contains(&p.path.segments[0].ident.to_string()))
    };
    let local = |ty: &syn::Type| named(ty, &locals.components);
    let queried = |ty: &syn::Type| local(ty) || last(ty, &described.components);
    super::has_attr(&f.attrs, role)
        && super::ROLE_ATTRS
            .iter()
            .filter(|r| **r != role)
            .all(|r| !super::has_attr(&f.attrs, r))
        && f.sig.generics.params.is_empty()
        && (matches!(f.sig.output, syn::ReturnType::Default)
            || (event
                && matches!(&f.sig.output, syn::ReturnType::Type(_, ty) if scalar(ty)
                && matches!(ty.as_ref(), syn::Type::Path(p) if p.path.is_ident("bool")))))
        && f.sig.inputs.iter().all(|input| {
            let syn::FnArg::Typed(pt) = input else {
                return false;
            };
            match parse_role_type(&pt.ty) {
                Ok(ComposeParamKind::Query(_)) if timer => false,
                Ok(ComposeParamKind::Query(q)) => {
                    q.items.iter().all(|item| match item {
                        QueryItemIr::Entity(_) => true,
                        QueryItemIr::Component { ty, .. } => queried(ty),
                    }) && q.filters.iter().all(|f| queried(&f.ty))
                }
                Ok(ComposeParamKind::ModelRead(ty)) => {
                    named(&ty, &locals.models)
                        || last(&ty, &described.models)
                        || crate::model::parse_model_list_item_type(&ty)
                            .is_some_and(|item| named(&item, &locals.models))
                }
                Ok(
                    ComposeParamKind::ResourceRead(ty)
                    | ComposeParamKind::ResourceMut(ty)
                    | ComposeParamKind::ResourceOptional(ty),
                ) => !timer && last(&ty, &described.resources),
                // A widget's event is described under the widget's name
                // followed by its own (`ProgressBarValueChanged`).
                Ok(ComposeParamKind::Event(ty)) => {
                    let widget_event = matches!(&ty, syn::Type::Path(p)
                    if p.path.segments.last().is_some_and(|s| {
                        let name = s.ident.to_string();
                        described.events.iter().any(|e| e.len() > name.len() && e.ends_with(&name))
                    }));
                    event
                        && (named(&ty, &locals.events)
                            || last(&ty, &described.events)
                            || widget_event)
                }
                Ok(ComposeParamKind::Entity) => event || timer,
                Ok(ComposeParamKind::Plain(ty)) => {
                    event && plain_capture(&ty) && matches!(pt.pat.as_ref(), syn::Pat::Ident(_))
                }
                Ok(ComposeParamKind::Commands) => match pt.pat.as_ref() {
                    syn::Pat::Ident(name) => staged_commands(
                        &f.block,
                        &name.ident,
                        &queried,
                        &|ty| named(ty, &locals.events) || last(ty, &described.events),
                        &described.commands,
                    ),
                    _ => false,
                },
                _ => false,
            }
        })
}

/// Whether every use of the `commands!` parameter `name` in `body` is a
/// command typed code stages: `despawn(e)`, `insert(e, C ..)` and
/// `remove::<C>(e)` of a local or described component `C`,
/// `emit(e, E { .. })` of an event `E` the module declares, or a described
/// command (`commands.set_theme(..)`, `commands.clipboard().copy(..)`).
pub(crate) fn staged_commands(
    body: &syn::Block,
    name: &syn::Ident,
    component: &dyn Fn(&syn::Type) -> bool,
    event: &dyn Fn(&syn::Type) -> bool,
    commands: &BTreeSet<String>,
) -> bool {
    use syn::visit::Visit;
    struct Uses<'a> {
        name: &'a syn::Ident,
        component: &'a dyn Fn(&syn::Type) -> bool,
        event: &'a dyn Fn(&syn::Type) -> bool,
        commands: &'a BTreeSet<String>,
        uses: usize,
        staged: usize,
    }
    fn constructor(e: &syn::Expr) -> Option<&syn::Path> {
        match e {
            syn::Expr::Path(p) => Some(&p.path),
            syn::Expr::Call(c) => match c.func.as_ref() {
                syn::Expr::Path(p) => Some(&p.path),
                _ => None,
            },
            syn::Expr::Struct(s) => Some(&s.path),
            syn::Expr::Paren(p) => constructor(&p.expr),
            _ => None,
        }
    }
    fn peel(mut e: &syn::Expr) -> &syn::Expr {
        loop {
            e = match e {
                syn::Expr::Paren(p) if p.attrs.is_empty() => &p.expr,
                syn::Expr::Group(g) if g.attrs.is_empty() => &g.expr,
                _ => return e,
            };
        }
    }
    impl<'ast> Visit<'ast> for Uses<'_> {
        fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
            if p.path.is_ident(self.name) {
                self.uses += 1;
            }
        }
        fn visit_expr_method_call(&mut self, m: &'ast syn::ExprMethodCall) {
            let recv = peel(m.receiver.as_ref());
            if let syn::Expr::MethodCall(inner) = recv
                && inner.args.is_empty()
                && inner.turbofish.is_none()
                && m.turbofish.is_none()
                && let syn::Expr::Path(p) = peel(inner.receiver.as_ref())
                && p.path.is_ident(self.name)
            {
                let key = format!("{}.{}", inner.method, m.method);
                if self.commands.contains(&key) {
                    self.uses += 1;
                    self.staged += 1;
                    for arg in &m.args {
                        self.visit_expr(arg);
                    }
                    return;
                }
            }
            if let syn::Expr::Path(p) = recv
                && p.path.is_ident(self.name)
            {
                let types: Vec<&syn::Type> = m
                    .turbofish
                    .iter()
                    .flat_map(|t| &t.args)
                    .filter_map(|a| match a {
                        syn::GenericArgument::Type(t) => Some(t),
                        _ => None,
                    })
                    .collect();
                let method = m.method.to_string();
                let staged = match (method.as_str(), m.args.len(), types.as_slice()) {
                    ("despawn", 1, []) => true,
                    ("remove", 1, [ty]) => (self.component)(ty),
                    ("insert", 2, []) => constructor(&m.args[1]).is_some_and(|path| {
                        (self.component)(&syn::Type::Path(syn::TypePath {
                            qself: None,
                            path: path.clone(),
                        }))
                    }),
                    ("emit", 2, []) => constructor(&m.args[1]).is_some_and(|path| {
                        (self.event)(&syn::Type::Path(syn::TypePath {
                            qself: None,
                            path: path.clone(),
                        }))
                    }),
                    ("set", 2, [syn::Type::Path(p)]) => p
                        .path
                        .segments
                        .last()
                        .is_some_and(|s| self.commands.contains(&format!("prop.{}", s.ident))),
                    (_, _, []) => self.commands.contains(&method),
                    _ => false,
                };
                if staged {
                    self.staged += 1;
                }
            }
            syn::visit::visit_expr_method_call(self, m);
        }
    }
    let mut uses = Uses {
        name,
        component,
        event,
        commands,
        uses: 0,
        staged: 0,
    };
    uses.visit_block(body);
    uses.uses == uses.staged
}

/// Whether a parameter of a typed `#[system]` or `#[event]` is a
/// `query!`, `res!`, `commands!` or `event!`, which are no parameters of
/// the compiled function.
pub fn is_scheduled(input: &syn::FnArg) -> bool {
    matches!(input, syn::FnArg::Typed(pt)
    if matches!(
        parse_role_type(&pt.ty),
        Ok(ComposeParamKind::Query(_)
            | ComposeParamKind::ResourceRead(_)
            | ComposeParamKind::ResourceMut(_)
            | ComposeParamKind::Commands
            | ComposeParamKind::Event(_))
    ))
}
