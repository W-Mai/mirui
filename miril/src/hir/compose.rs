//! Which `#[compose]` functions the typed pipeline owns: those whose
//! parameters are models declared in the same file, scalars and `prop!`
//! scalars, and whose body is one `ui!` tree of layout widgets the API
//! catalog describes, `if`s and `match`es, where every entry the shared
//! resolver gives a widget lowers to a described native call. The role
//! lowering keeps the others.

use std::collections::{BTreeMap, BTreeSet};

use syn::ItemFn;

use super::system::{Described, Handler, Locals};
use crate::compose::{ComposeParamKind, parse_role_type};
use crate::resolve::{Binding, Class, Kind, WidgetPlan};
use crate::ui::{EventHandlerIr, UiNodeIr, UiWidgetKind, WidgetNodeIr};
use mirui_schema::style::{StyleFieldId, StyleTarget};

/// A widget as typed `ui!` code sees it.
#[derive(Clone, Debug, Default)]
pub struct WidgetShape {
    /// The widget's own props and the common props of its namespace.
    pub props: BTreeSet<String>,
}

/// Whether `f` is a `#[compose]` typed code compiles (see the module docs).
pub fn typed(f: &ItemFn, locals: &Locals, described: &Described) -> bool {
    let scalar = |ty: &syn::Type| {
        matches!(ty, syn::Type::Path(p) if p.qself.is_none()
            && p.path.get_ident().is_some_and(|i| ["bool", "i32", "u32", "Fixed"].iter().any(|s| i == s)))
    };
    let local_model = |ty: &syn::Type| {
        matches!(ty, syn::Type::Path(p) if p.qself.is_none()
            && p.path.segments.len() == 1
            && locals.is_model(&p.path.segments[0].ident.to_string()))
    };
    let entity = |ty: &syn::Type| matches!(ty, syn::Type::Path(p) if p.qself.is_none() && p.path.is_ident("Entity"));
    super::has_attr(&f.attrs, "compose")
        && super::ROLE_ATTRS
            .iter()
            .filter(|r| **r != "compose")
            .all(|r| !super::has_attr(&f.attrs, r))
        && f.sig.generics.params.is_empty()
        && match &f.sig.output {
            syn::ReturnType::Default => true,
            syn::ReturnType::Type(_, ty) => entity(ty),
        }
        && f.sig.inputs.iter().all(|input| {
            let syn::FnArg::Typed(pt) = input else {
                return false;
            };
            matches!(pt.pat.as_ref(), syn::Pat::Ident(_))
                && match parse_role_type(&pt.ty) {
                    Ok(ComposeParamKind::ModelRead(ty)) => local_model(&ty),
                    Ok(ComposeParamKind::Plain(ty) | ComposeParamKind::Prop(ty)) => scalar(&ty),
                    _ => false,
                }
        })
        && ui_body(&f.block).is_some_and(|tokens| {
            let cx = Cx::new(f, locals, described);
            crate::ui::parse_ui(tokens)
                .is_ok_and(|tree| tree.root.is_none() && cx.nodes(&tree.nodes))
        })
}

/// What the tree of one compose may refer to.
struct Cx<'a> {
    locals: &'a Locals,
    widgets: &'a BTreeMap<String, WidgetShape>,
    handlers: &'a BTreeMap<String, Handler>,
    bindable: &'a BTreeSet<String>,
    /// The compose's parameters.
    params: BTreeSet<String>,
    /// Its `prop!` parameters.
    props: BTreeSet<String>,
    /// Its `model!` parameters and the model each names.
    models: BTreeMap<String, String>,
    /// Inside the pages a page widget builds.
    in_page: std::cell::Cell<bool>,
}

/// The tokens of the single `ui!` the block consists of.
pub fn ui_body(block: &syn::Block) -> Option<proc_macro2::TokenStream> {
    let [stmt] = block.stmts.as_slice() else {
        return None;
    };
    let mac = match stmt {
        syn::Stmt::Macro(m) => &m.mac,
        syn::Stmt::Expr(syn::Expr::Macro(m), _) => &m.mac,
        _ => return None,
    };
    mac.path.is_ident("ui").then(|| mac.tokens.clone())
}

impl<'a> Cx<'a> {
    fn new(f: &ItemFn, locals: &'a Locals, described: &'a Described) -> Self {
        let mut params = BTreeSet::new();
        let mut props = BTreeSet::new();
        let mut models = BTreeMap::new();
        for input in &f.sig.inputs {
            let syn::FnArg::Typed(pt) = input else {
                continue;
            };
            let syn::Pat::Ident(name) = pt.pat.as_ref() else {
                continue;
            };
            let name = name.ident.to_string();
            if let Ok(ComposeParamKind::ModelRead(syn::Type::Path(ty))) = parse_role_type(&pt.ty)
                && let Some(model) = ty.path.segments.last()
            {
                models.insert(name.clone(), model.ident.to_string());
            }
            if let Ok(ComposeParamKind::Prop(_)) = parse_role_type(&pt.ty) {
                props.insert(name.clone());
            }
            params.insert(name);
        }
        Cx {
            locals,
            widgets: &described.widgets,
            handlers: &locals.handlers,
            bindable: &described.bindable_events,
            params,
            props,
            models,
            in_page: std::cell::Cell::new(false),
        }
    }

    fn nodes(&self, nodes: &[UiNodeIr]) -> bool {
        nodes.iter().all(|node| match node {
            UiNodeIr::Widget(w) => {
                let Some(shape) = self.widgets.get(&w.name.to_string()) else {
                    return false;
                };
                let name = w.name.to_string();
                let page = page_widget(&name);
                (w.kind == UiWidgetKind::Layout || text_widget(&name) || page)
                    && w.events.iter().all(|e| match create_page(e) {
                        Some(c) => page && !self.in_page.get() && self.pages(c),
                        // A page has no event handlers yet: an inline one
                        // would not keep the route.
                        None => !self.in_page.get() && self.event(e),
                    })
                    && (!page || page_route(w).is_some())
                    && w.enchants.is_empty()
                    // A transition keyed by a component field goes with
                    // that field's `$` binding.
                    && w.transitions.iter().all(|t| !t.slots.is_empty())
                    && lowered(w, &w.resolve(), shape, self)
                    && self.nodes(&w.children)
            }
            // The native expansion reads a bare-path `$` condition as a
            // signal unless it names a `prop!` parameter. `$` control flow
            // directly inside a `$` arm is the front end's error, as native.
            UiNodeIr::If(i) => i.branches.iter().all(|b| {
                b.condition
                    .as_ref()
                    .is_none_or(|c| !i.reactive || self.reactive_read(c))
                    && self.nodes(&b.body)
            }),
            // As `if`. An arm whose pattern binds builds with the values it
            // introduces; an inline handler under it keeps them as captures.
            UiNodeIr::Match(m) => {
                (!m.reactive || self.reactive_read(&m.scrutinee))
                    && m.arms.iter().all(|a| self.nodes(&a.body))
            }
            _ => false,
        })
    }

    /// `on E(handler::callback(args))` or an inline closure: a described
    /// event whose binding callable installs the handler, or an event of
    /// the module, and a typed handler of that event given each
    /// installation argument, a model as the compose's own parameter.
    fn event(&self, e: &EventHandlerIr) -> bool {
        // `on Ping::EVENT`: an `#[event]` struct of the module, which takes
        // no options.
        let name = match &e.qualifier {
            None if self.bindable.contains(&e.name.to_string()) => e.name.to_string(),
            Some(q)
                if e.name == "EVENT"
                    && e.options.is_empty()
                    && self.locals.is_event(&q.to_string()) =>
            {
                q.to_string()
            }
            _ => return false,
        };
        if let Some(c) = inline_closure(&e.callback) {
            return self.inline(c);
        }
        let syn::Expr::Call(call) = &e.callback else {
            return false;
        };
        let syn::Expr::Path(func) = call.func.as_ref() else {
            return false;
        };
        let [handler, callback] = func.path.segments.iter().collect::<Vec<_>>()[..] else {
            return false;
        };
        let Some(handler) = self.handlers.get(&handler.ident.to_string()) else {
            return false;
        };
        callback.ident == "callback"
            && handler.event.as_ref().is_none_or(|event| *event == name)
            && call.args.len() == handler.installs.len()
            && call
                .args
                .iter()
                .zip(&handler.installs)
                .all(|(arg, model)| match model {
                    Some(model) => model_arg(arg).and_then(|m| self.models.get(&m)) == Some(model),
                    None => true,
                })
    }
}

impl Cx<'_> {
    /// `on CreatePage(|ev| ui!(..))`: a closure of at most one parameter
    /// whose body is one `ui!` tree typed code builds, reading the
    /// parameter only as `ev.route()`.
    fn pages(&self, c: &syn::ExprClosure) -> bool {
        let Some((param, tokens)) = page_closure(c) else {
            return false;
        };
        let Ok(tree) = crate::ui::parse_ui(tokens.clone()) else {
            return false;
        };
        if let Some((param, _)) = &param
            && !reads_only_route(&tokens, param)
        {
            return false;
        }
        self.in_page.set(true);
        let built = self.nodes(&tree.nodes);
        self.in_page.set(false);
        built
    }

    /// An inline event closure, `on E { .. }` or `on E(|event| ..)`: one
    /// plain parameter borrowing the payload, a body of typed code that
    /// stages no commands, mounts nothing and leaves the native callback's
    /// context alone. The compose's parameters and the bindings of the
    /// arms around are kept for it.
    fn inline(&self, c: &syn::ExprClosure) -> bool {
        let [input] = c.inputs.iter().collect::<Vec<_>>()[..] else {
            return false;
        };
        let plain = match input {
            syn::Pat::Ident(pi) => pi.by_ref.is_none() && pi.subpat.is_none(),
            syn::Pat::Wild(_) => true,
            _ => false,
        };
        let mut body = InlineBody::default();
        syn::visit::Visit::visit_expr(&mut body, &c.body);
        plain
            && c.asyncness.is_none()
            && c.constness.is_none()
            && c.movability.is_none()
            && c.lifetimes.is_none()
            && matches!(c.output, syn::ReturnType::Default)
            && !body.foreign
    }
}

/// What an inline event body uses that typed code does not lower: macros
/// (`commands!()`, `ui!`) and the native callback's `cx`.
#[derive(Default)]
struct InlineBody {
    foreign: bool,
}

impl<'ast> syn::visit::Visit<'ast> for InlineBody {
    fn visit_macro(&mut self, _: &'ast syn::Macro) {
        self.foreign = true;
    }

    fn visit_ident(&mut self, ident: &'ast proc_macro2::Ident) {
        self.foreign |= ident == "cx";
    }
}

/// The closure an `on` binding runs, as [`crate::ui::event_handler`] gives
/// it.
pub fn inline_closure(callback: &syn::Expr) -> Option<&syn::ExprClosure> {
    match callback {
        syn::Expr::Closure(c) => Some(c),
        syn::Expr::Paren(p) if p.attrs.is_empty() => inline_closure(&p.expr),
        syn::Expr::Group(g) if g.attrs.is_empty() => inline_closure(&g.expr),
        _ => None,
    }
}

/// Whether widget `name` shows pages it builds on `CreatePage`.
/// `NavigationStack`, whose route type the native expansion takes from
/// elsewhere, keeps its compose on the role lowering.
pub fn page_widget(name: &str) -> bool {
    name == "PageView"
}

/// The closure of `on CreatePage(..)`.
pub fn create_page(e: &EventHandlerIr) -> Option<&syn::ExprClosure> {
    if e.qualifier.is_some() || e.name != "CreatePage" || !e.options.is_empty() {
        return None;
    }
    inline_closure(&e.callback)
}

/// The parameter of a `CreatePage` closure, with the route type its
/// `event!(CreatePage<R>)` annotation names, and the tokens of the one
/// `ui!` its body is.
pub fn page_closure(c: &syn::ExprClosure) -> Option<(Option<PageParam>, proc_macro2::TokenStream)> {
    if c.asyncness.is_some()
        || c.constness.is_some()
        || c.movability.is_some()
        || c.lifetimes.is_some()
        || !matches!(c.output, syn::ReturnType::Default)
    {
        return None;
    }
    let param = match c.inputs.iter().collect::<Vec<_>>()[..] {
        [] | [syn::Pat::Wild(_)] => None,
        [syn::Pat::Ident(pi)] if pi.by_ref.is_none() && pi.subpat.is_none() => {
            Some((pi.ident.clone(), None))
        }
        [syn::Pat::Type(pt)] => {
            let syn::Pat::Ident(pi) = pt.pat.as_ref() else {
                return None;
            };
            Some((pi.ident.clone(), Some(page_route_type(&pt.ty)?)))
        }
        _ => return None,
    };
    let body = match c.body.as_ref() {
        syn::Expr::Block(b) if b.attrs.is_empty() => match b.block.stmts.as_slice() {
            [syn::Stmt::Expr(e, None)] => e,
            [syn::Stmt::Macro(m)] if m.mac.path.is_ident("ui") => {
                return Some((param, m.mac.tokens.clone()));
            }
            _ => return None,
        },
        other => other,
    };
    match body {
        syn::Expr::Macro(m) if m.mac.path.is_ident("ui") => Some((param, m.mac.tokens.clone())),
        _ => None,
    }
}

/// The parameter of a `CreatePage` closure and the route type its
/// annotation names.
pub type PageParam = (syn::Ident, Option<syn::Type>);

/// `R` of an `event!(CreatePage<R>)` annotation.
fn page_route_type(ty: &syn::Type) -> Option<syn::Type> {
    let syn::Type::Macro(m) = ty else {
        return None;
    };
    if !m.mac.path.is_ident("event") {
        return None;
    }
    let syn::Type::Path(p) = syn::parse2::<syn::Type>(m.mac.tokens.clone()).ok()? else {
        return None;
    };
    let last = p.path.segments.last()?;
    if last.ident != "CreatePage" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    match args.args.iter().collect::<Vec<_>>()[..] {
        [syn::GenericArgument::Type(t)] => Some(t.clone()),
        _ => None,
    }
}

/// What gives the pages of page widget `w` their route type: its `page:`
/// value, or the annotation of its `CreatePage` closure.
pub fn page_route(w: &WidgetNodeIr) -> Option<PageRoute<'_>> {
    let annotated = w
        .events
        .iter()
        .filter_map(create_page)
        .find_map(|c| page_closure(c).and_then(|(param, _)| param?.1));
    if let Some(ty) = annotated {
        return Some(PageRoute::Annotated(Box::new(ty)));
    }
    w.attrs
        .iter()
        .find(|a| a.name.as_ref().is_some_and(|n| n == "page"))
        .map(|a| PageRoute::Page(&a.value))
}

/// See [`page_route`].
pub enum PageRoute<'a> {
    Annotated(Box<syn::Type>),
    /// The `page:` value, a route or an `Option` of one.
    Page(&'a syn::Expr),
}

/// Whether `tokens` read closure parameter `param` only as
/// `param.route()`.
pub fn reads_only_route(tokens: &proc_macro2::TokenStream, param: &syn::Ident) -> bool {
    use proc_macro2::TokenTree;
    let tokens: Vec<TokenTree> = tokens.clone().into_iter().collect();
    tokens.iter().enumerate().all(|(i, t)| match t {
        TokenTree::Ident(id) if id == param => route_call(&tokens[i + 1..]),
        TokenTree::Group(g) => reads_only_route(&g.stream(), param),
        _ => true,
    })
}

/// Whether `rest` starts with `.route()`.
pub fn route_call(rest: &[proc_macro2::TokenTree]) -> bool {
    use proc_macro2::{Delimiter, TokenTree};
    matches!(rest, [TokenTree::Punct(dot), TokenTree::Ident(route), TokenTree::Group(args), ..]
        if dot.as_char() == '.' && route == "route"
            && args.delimiter() == Delimiter::Parenthesis && args.stream().is_empty())
}

/// The parameter a `model!` installation argument passes, as `m` or
/// `m.clone()`.
pub fn model_arg(arg: &syn::Expr) -> Option<String> {
    let arg = match arg {
        syn::Expr::MethodCall(c) if c.method == "clone" && c.args.is_empty() => &c.receiver,
        other => other,
    };
    match arg {
        syn::Expr::Path(p) => p.path.get_ident().map(ToString::to_string),
        _ => None,
    }
}

/// Whether `pat` introduces a binding, as the native expansion decides it:
/// unknown forms count as binding.
pub(crate) fn pattern_binds(pat: &syn::Pat) -> bool {
    match pat {
        syn::Pat::Const(_)
        | syn::Pat::Lit(_)
        | syn::Pat::Path(_)
        | syn::Pat::Range(_)
        | syn::Pat::Rest(_)
        | syn::Pat::Wild(_) => false,
        syn::Pat::Or(p) => p.cases.iter().any(pattern_binds),
        syn::Pat::Paren(p) => pattern_binds(&p.pat),
        syn::Pat::Reference(p) => pattern_binds(&p.pat),
        syn::Pat::Slice(p) => p.elems.iter().any(pattern_binds),
        syn::Pat::Struct(p) => p.fields.iter().any(|f| pattern_binds(&f.pat)),
        syn::Pat::Tuple(p) => p.elems.iter().any(pattern_binds),
        syn::Pat::TupleStruct(p) => p.elems.iter().any(pattern_binds),
        syn::Pat::Type(p) => pattern_binds(&p.pat),
        // syn reads the prelude's bare `None` as an identifier.
        syn::Pat::Ident(p) => {
            p.ident != "None" || p.by_ref.is_some() || p.mutability.is_some() || p.subpat.is_some()
        }
        _ => true,
    }
}

/// Whether `nodes` hold `$` control flow outside any widget.
pub(crate) fn reactive_control(nodes: &[UiNodeIr]) -> bool {
    nodes.iter().any(|node| match node {
        UiNodeIr::If(i) => i.reactive || i.branches.iter().any(|b| reactive_control(&b.body)),
        UiNodeIr::Match(m) => m.reactive || m.arms.iter().any(|a| reactive_control(&a.body)),
        UiNodeIr::Walk(w) => w.reactive || reactive_control(&w.body),
        UiNodeIr::Niche(n) => reactive_control(&n.body),
        _ => false,
    })
}

/// Whether every entry of `plan` has a native lowering the catalog
/// describes: the widget's defaults, what the attributes imply and static
/// layout and common style values go through the described construction
/// steps, a static property value goes through the prop's apply callable,
/// and a `$` value of a reactive property through the same callable in an
/// effect.
fn lowered(w: &WidgetNodeIr, plan: &WidgetPlan<'_>, shape: &WidgetShape, cx: &Cx<'_>) -> bool {
    plan.errors.is_empty()
        && crate::ui::parse_container(&w.attrs).is_ok()
        && plan.entries.iter().all(|entry| match &entry.kind {
            Kind::Default(_) | Kind::Inferred(_) => true,
            Kind::Authored(a) => match (&a.binding, &a.class) {
                (Binding::Static, Class::Style(spec)) => match spec.target {
                    StyleTarget::Layout => {
                        spec.id != StyleFieldId::Padding
                            || crate::style_expand::padding(a.value).is_ok()
                    }
                    StyleTarget::Common => true,
                    // A `Button` field, written over its default.
                    StyleTarget::Button => has_label(w),
                    StyleTarget::Text => false,
                },
                (Binding::Static, Class::Field) => {
                    has_label(w)
                        || (page_widget(&w.name.to_string())
                            && (a.name == "page" || a.name == "transition"))
                }
                (Binding::Static, Class::Frame { .. } | Class::Gap | Class::Border { .. }) => true,
                // A widget's `style:` preset and `class:` list.
                (Binding::Static, Class::Preset) => true,
                (Binding::Reactive, Class::Preset) => cx.reactive_read(a.value),
                (Binding::Static, Class::Classes) => true,
                (Binding::Reactive, Class::Classes) => cx.reactive_read(a.value),
                // A text widget's static text, its capacity and paragraph,
                // and its `$` text.
                (Binding::Static, Class::PrimaryText) => {
                    matches!(
                        a.value,
                        syn::Expr::Lit(syn::ExprLit {
                            lit: syn::Lit::Str(_),
                            ..
                        })
                    )
                }
                (Binding::Static, Class::Capacity { preedit: false } | Class::Paragraph) => true,
                (Binding::Reactive, Class::Bound(prop)) if prop.rust_name == "TextContent" => {
                    cx.reactive_read(a.value)
                }
                (Binding::Static, Class::Property(_)) => shape.props.contains(&a.name),
                // A transform channel applies through its property.
                (Binding::Static, Class::Transform(t)) => shape.props.contains(t.prop_name()),
                (Binding::Reactive, Class::Transform(t)) => {
                    shape.props.contains(t.prop_name()) && cx.reactive_read(a.value)
                }
                (Binding::Reactive, Class::Bound(prop))
                    if ["Page", "PageTransition"].contains(&prop.rust_name) =>
                {
                    page_widget(&w.name.to_string()) && cx.reactive_read(a.value)
                }
                (Binding::Reactive, Class::Bound(prop)) => {
                    shape.props.contains(&a.name) && bound(prop.rust_name, a.value, cx)
                }
                _ => false,
            },
        })
}

/// A `$` value the native expansion applies with `Into::into` in a plain
/// widget effect. Text and page bindings have their own lowerings.
/// Whether widget `name` shows text (`Text`, `Button`), in a `Text` of its
/// own or a label beside its component.
fn text_widget(name: &str) -> bool {
    mirui_schema::widget::widget_by_name(name)
        .is_some_and(|desc| desc.default_paragraph().is_some())
}

/// Whether widget `w` keeps a component of its own beside its label
/// (`Button`), whose fields its attributes write.
fn has_label(w: &WidgetNodeIr) -> bool {
    mirui_schema::widget::widget_by_name(&w.name.to_string())
        .is_some_and(mirui_schema::widget::WidgetDescriptor::has_label)
}

fn bound(property: &str, value: &syn::Expr, cx: &Cx<'_>) -> bool {
    !["TextContent", "Page", "PageTransition"].contains(&property) && cx.reactive_read(value)
}

impl Cx<'_> {
    /// Whether typed code reads `$ value` as the native expansion does. A
    /// `prop!` parameter on its own reads its value; a plain parameter on
    /// its own is no reactive source, and another bare path reads a
    /// signal.
    fn reactive_read(&self, value: &syn::Expr) -> bool {
        direct_param(value, &self.props)
            || (!matches!(value, syn::Expr::Path(_)) && !direct_param(value, &self.params))
    }
}

/// Whether `value` is one of the compose's parameters, possibly in
/// parentheses or a block of its own.
fn direct_param(value: &syn::Expr, params: &BTreeSet<String>) -> bool {
    match value {
        syn::Expr::Path(p) => p
            .path
            .get_ident()
            .is_some_and(|i| params.contains(&i.to_string())),
        syn::Expr::Paren(p) => direct_param(&p.expr, params),
        syn::Expr::Group(g) => direct_param(&g.expr, params),
        syn::Expr::Block(b) => match b.block.stmts.as_slice() {
            [syn::Stmt::Expr(e, None)] => direct_param(e, params),
            _ => false,
        },
        _ => false,
    }
}
